#!/usr/bin/python3 -I
"""Single-request SSH endpoint for trusted, operator-owned commands on POSIX."""

import argparse
import json
import os
import re
import signal
import stat
import sys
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
    fields(item["task"], ["kind", "command"])
    require(item["task"]["kind"] == "command" and KEY.fullmatch(item["task"]["command"]))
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


def serve(path):
    config = load(path)
    request = read_request()
    require(request["kind"] == "probe")
    return {"kind": "probe", "probe": probe(config["profile"])}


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
