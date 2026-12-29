#!/usr/bin/python3 -I
"""Single-request SSH endpoint for trusted, operator-owned commands on POSIX."""

import argparse
import hashlib
import json
import os
import re
import signal
import stat
import sys
import tempfile
from pathlib import Path
from uuid import UUID

MAX_REQUEST = 1024 * 1024
MAX_TEXT = 64 * 1024
DAY_MS = 86_400_000
KEY = re.compile(r"[a-zA-Z0-9][a-zA-Z0-9_.-]{0,63}")


def require(condition):
    if not condition:
        raise ValueError("Invalid worker data")


def fields(obj, required, optional=()):
    require(isinstance(obj, dict))
    require(set(required) <= obj.keys() <= set(required).union(optional))


def unique(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result)
        result[key] = value
    return result


def decode(payload):
    return json.loads(payload.decode(), object_pairs_hook=unique, parse_constant=reject)


def reject(_):
    raise ValueError("Invalid constant")


def encode(record):
    return json.dumps(record, sort_keys=True, ensure_ascii=False, separators=(",", ":")).encode()


def read_private(path, limit):
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as file:
        mode = os.fstat(file.fileno())
        require(stat.S_ISREG(mode.st_mode))
        require(mode.st_uid == os.geteuid() and mode.st_mode & 0o077 == 0)
        payload = file.read(limit + 1)
        require(len(payload) <= limit)
        return payload


def identifier(value):
    require(isinstance(value, str))
    parsed = UUID(value)
    require(parsed.int and str(parsed) == value)


def strings(items):
    require(isinstance(items, list))
    require(all(isinstance(s, str) and "\0" not in s for s in items))


def load(path):
    require(path.is_absolute())
    config = decode(read_private(path, MAX_REQUEST))
    fields(config, ["target_id", "data_dir", "profile"])
    identifier(config["target_id"])
    require(Path(config["data_dir"]).is_absolute())
    profile = config["profile"]
    fields(
        profile,
        ["identity"],
        ["label", "platform", "architecture", "commands", "max_timeout_ms", "redact"],
    )
    host = profile["identity"]
    require(isinstance(host, str) and host and host == host.strip())
    require(host.isprintable() and len(host.encode()) <= 256)
    maximum = profile.setdefault("max_timeout_ms", 120_000)
    require(type(maximum) is int and 1 <= maximum <= DAY_MS)
    strings(profile.setdefault("redact", []))
    require(isinstance(profile.setdefault("commands", {}), dict))
    for name, spec in profile["commands"].items():
        require(KEY.fullmatch(name))
        fields(spec, ["executable", "trusted"], ["args", "env"])
        require(spec["trusted"] is True and Path(spec["executable"]).is_absolute())
        strings(spec.setdefault("args", []))
        env = spec.setdefault("env", {})
        require(isinstance(env, dict))
        require(all(key and "=" not in key and "\0" not in key for key in env))
        strings(list(env.values()))
    return config


def read_request():
    # EOF excludes concatenated commands before the worker grants any effect.
    signal.alarm(15)
    try:
        payload = sys.stdin.buffer.read(MAX_REQUEST + 2)
    finally:
        signal.alarm(0)
    require(len(payload) <= MAX_REQUEST + 1 and payload.endswith(b"\n"))
    require(b"\n" not in payload[:-1])
    request = decode(payload)
    if request == {"kind": "probe"}:
        return request
    fields(request, ["kind", "identity", "invocation"])
    require(request["kind"] in ("invoke", "receipt"))
    item = request["invocation"]
    fields(item, ["target_id", "attempt_id", "step_id", "task", "timeout_ms"], ["inputs"])
    identifier(item["target_id"])
    identifier(item["attempt_id"])
    step = item["step_id"]
    require(step in ("_build", "_fixture") or KEY.fullmatch(step))
    timeout = item["timeout_ms"]
    require(type(timeout) is int and 0 <= timeout <= DAY_MS)
    item["timeout_ms"] = timeout or 30_000
    require(item.pop("inputs", []) == [])
    require(isinstance(item["task"], dict) and isinstance(item["task"].get("kind"), str))
    if item["task"]["kind"] == "command":
        fields(item["task"], ["kind", "command"])
        require(KEY.fullmatch(item["task"]["command"]))
    return request


def probe(profile):
    host = os.uname()
    machine = host.machine.lower()
    arch = {"amd64": "x86_64", "arm64": "aarch64"}.get(machine, machine)
    platform = "macos" if host.sysname == "Darwin" else host.sysname.lower()
    require(profile.get("platform", platform) in ("", platform))
    require(profile.get("architecture", arch) in ("", arch))
    available = [
        name
        for name, spec in profile["commands"].items()
        if os.path.isfile(spec["executable"]) and os.access(spec["executable"], os.X_OK)
    ]
    return {
        "identity": profile["identity"],
        "os": platform,
        "arch": arch,
        "cpu_count": os.cpu_count() or 1,
        "commands": sorted(available),
        "browser": False,
    }


def outcome(state, message=""):
    return {
        "state": state,
        "exit_code": None,
        "stdout": "",
        "stderr": "",
        "http_status": None,
        "data": None,
        "message": message,
        "duration_ms": 0,
        "files": [],
    }


def digest(item):
    return hashlib.sha256(encode(item)).hexdigest()


def sync_dir(path):
    fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def publish(path, payload):
    # Link a complete durable record to a never-replaced final name.
    with tempfile.NamedTemporaryFile(dir=path.parent) as temp:
        temp.write(payload)
        temp.flush()
        os.fsync(temp.fileno())
        try:
            os.link(temp.name, path)
        except FileExistsError:
            return False
    sync_dir(path.parent)
    return True


class Journal:
    """Same Host, delivery identity, payload and checksum format as the Rust worker."""

    def __init__(self, root, host, item):
        directory = root / "receipts" / digest(host)
        for path in [root, directory.parent, directory]:
            path.mkdir(mode=0o700, parents=True, exist_ok=True)
            info = path.lstat()
            require(stat.S_ISDIR(info.st_mode))
            require(info.st_uid == os.geteuid() and not info.st_mode & 0o077)
            sync_dir(path.parent)
        key = digest([item["target_id"], item["attempt_id"], item["step_id"]])
        self.intent = directory / (key + ".intent")
        self.receipt = directory / (key + ".receipt")
        self.payload = digest(item)

    def previous(self, lookup):
        try:
            claimed = read_private(self.intent, 64).decode("ascii")
        except FileNotFoundError:
            # Reject an orphaned or dangling receipt even if its target is missing.
            try:
                self.receipt.lstat()
            except FileNotFoundError:
                return None
            raise ValueError("Orphaned receipt") from None
        require(re.fullmatch("[a-f0-9]{64}", claimed))
        if claimed != self.payload:
            if lookup:
                return outcome("uncertain", "No matching receipt")
            return outcome("blocked", "Step ID already claimed by a different payload")
        try:
            saved = decode(read_private(self.receipt, 2 * MAX_REQUEST))
        except FileNotFoundError:
            return outcome("uncertain", "Dispatch recorded without a final receipt")
        fields(saved, ["payload", "checksum", "outcome"])
        result = saved["outcome"]
        fields(result, outcome("completed").keys())
        require(saved["payload"] == self.payload and saved["checksum"] == digest(result))
        return result

    def deliver(self, execute):
        prior = self.previous(False)
        if prior:
            return prior
        if not publish(self.intent, self.payload.encode()):
            return self.previous(False) or outcome("uncertain", "Concurrent delivery")
        result = execute()
        receipt = {"payload": self.payload, "checksum": digest(result), "outcome": result}
        require(publish(self.receipt, encode(receipt)))
        return result


def respond(config, request):
    profile = config["profile"]
    item = request["invocation"]
    lookup = request["kind"] == "receipt"
    if request["identity"] != profile["identity"] or item["target_id"] != config["target_id"]:
        return outcome("uncertain" if lookup else "blocked", "Worker identity or Target mismatch")
    if item["task"]["kind"] != "command":
        return outcome(
            "uncertain" if lookup else "blocked", "Only registered commands are supported"
        )
    try:
        journal = Journal(Path(config["data_dir"]), profile["identity"], item)
        if lookup:
            return journal.previous(True) or outcome("uncertain", "No verified worker receipt")
        return outcome("blocked", "Command unavailable")
    except (OSError, ValueError, TypeError, RecursionError):
        return outcome("uncertain", "Could not verify the worker journal")


def serve(path):
    config = load(path)
    request = read_request()
    capabilities = probe(config["profile"])
    if request["kind"] == "probe":
        return {"kind": "probe", "probe": capabilities}
    return {"kind": "outcome", "outcome": respond(config, request)}


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--config", type=Path, default=Path("/etc/airstrike/worker.json"))
    parser.add_argument("operation", choices=["serve"])
    try:
        reply = serve(parser.parse_args().config)
        signal.alarm(15)
        sys.stdout.buffer.write(encode(reply) + b"\n")
        sys.stdout.buffer.flush()
    except Exception:  # noqa: BLE001 - report failures without disclosing private data
        # Diagnostics may contain private configuration or command output.
        sys.exit("Worker rejected the request, configuration or connection")
