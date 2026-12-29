#!/usr/bin/python3 -IS
"""Single-request SSH endpoint for trusted, operator-owned commands on POSIX."""

import argparse
import hashlib
import json
import os
import re
import select
import signal
import stat
import subprocess
import sys
import tempfile
import time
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
        fields(spec, ["executable", "trusted"], ["args", "env", "cancel_grace_ms"])
        require(spec["trusted"] is True and Path(spec["executable"]).is_absolute())
        grace = spec.setdefault("cancel_grace_ms", 1200)
        require(type(grace) is int and 0 <= grace <= 300_000)
        strings(spec.setdefault("args", []))
        env = spec.setdefault("env", {})
        require(isinstance(env, dict))
        require(all(key and "=" not in key and "\0" not in key for key in env))
        strings(list(env.values()))
        secrets(profile, spec)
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


class Channel:
    """Never let a stalled log receiver block process supervision."""

    def __init__(self):
        self.pending = bytearray()
        self.remaining = 4 * 1024 * 1024
        self.dropped = False
        self.cancelled = False
        self.child_exited = False
        self.monitor = select.poll()
        # Darwin ignores poll entries with a zero interest mask.
        self.monitor.register(1, select.POLLHUP | select.POLLERR)
        os.set_blocking(1, False)
        for signum in (signal.SIGHUP, signal.SIGTERM, signal.SIGINT, signal.SIGCHLD):
            signal.signal(signum, self.interrupt)

    def interrupt(self, signum, _frame):
        if signum == signal.SIGCHLD:
            self.child_exited = True
        else:
            self.cancelled = True

    def update(self):
        if self.monitor.poll(0):
            self.cancelled = True
            return
        if self.pending:
            try:
                del self.pending[: os.write(1, self.pending)]
            except BlockingIOError:
                pass
            except OSError:
                self.cancelled = True

    def log(self, stream, text):
        if self.dropped or self.cancelled:
            return
        # Each Unicode character needs at most four bytes in a 4096-byte frame.
        for start in range(0, len(text), 1024):
            body = {"stream": stream, "text": text[start : start + 1024]}
            line = encode({"kind": "log", "log": body}) + b"\n"
            if len(line) > self.remaining:
                self.dropped = True
                return
            self.remaining -= len(line)
            self.pending.extend(line)

    def finish(self, reply):
        # The final receipt is already durable if the peer stops reading here.
        signal.alarm(15)
        os.set_blocking(1, True)
        sys.stdout.buffer.write(self.pending)
        sys.stdout.buffer.write(encode(reply) + b"\n")
        sys.stdout.buffer.flush()


def secrets(profile, spec):
    literals = [*profile["redact"], *spec["env"].values()]
    pieces = {line for text in literals for line in text.splitlines() if line}
    require(len(pieces) <= 1024 and sum(len(s.encode()) for s in pieces) <= MAX_TEXT)
    return sorted(pieces, key=len, reverse=True)


SENSITIVE = re.compile(
    r"(?:authorization|cookie|password|passwd|secret|token|signature|api[-_]?key|"
    r"""access[-_]?key|private[-_]?key|credentials?|\bsig)["']?\s*[:=]"""
    r"|\b(?:basic|bearer)\s+\S|://[^/\s@]+@|\b(?:sk-|gh[pousr]_|github_pat_)[a-z0-9_-]{12,}",
    re.IGNORECASE,
)
MASK = "[redacted]"
JSON_ESCAPES = re.compile(r'(?:\\(?:["\\/bfnrt]|u[0-9a-fA-F]{4}))+')


def decode_escapes(match):
    # Decode a complete run so the JSON decoder can join UTF-16 surrogate pairs.
    return json.loads('"' + match[0] + '"')


class Capture:
    def __init__(self, stream, literals, channel):
        self.stream = stream
        self.literals = literals
        self.channel = channel
        self.in_key = False
        self.withhold = False
        self.pending = bytearray()
        self.size = 0
        self.released = 0
        self.lines = []

    def scrub(self, line):
        # The portable command protocol supports line-oriented text evidence.
        # Withhold a whole credential line, including incomplete PEM blocks.
        clean = "".join(c for c in line if c.isprintable() or c in "\n\r\t")
        masked = MASK + ("\n" if clean.endswith("\n") else "")
        if self.withhold:
            return masked
        # Inspect both forms, including JSON keys and strings in prefixed logs.
        # Safe records retain the exact escape spelling used by the fixture.
        decoded = JSON_ESCAPES.sub(decode_escapes, clean)
        upper = decoded.upper()
        if self.in_key or ("-----BEGIN " in upper and "PRIVATE KEY-----" in upper):
            self.in_key = not ("-----END " in upper and "PRIVATE KEY-----" in upper)
            return masked
        if SENSITIVE.search(decoded) or (decoded != clean and SENSITIVE.search(clean)):
            # A credential split across records has no reliable end marker.
            self.withhold = decoded.rstrip().endswith((":", "=", "{", "[", "\\"))
            return masked
        # Matching the original line once avoids expanding nested mask strings.
        if any(item in clean or item in decoded for item in self.literals):
            return masked
        return clean

    def feed(self, data):
        self.size += len(data)
        if self.size > MAX_TEXT:
            raise ValueError("Output exceeded 64 KiB")
        self.pending.extend(data)
        end = self.pending.rfind(b"\n") + 1 if data else len(self.pending)
        if not end:
            return
        text = self.pending[:end].decode()
        del self.pending[:end]
        cleaned = "".join(self.scrub(line) for line in text.splitlines(keepends=True))
        self.released += len(cleaned.encode())
        if self.released > MAX_TEXT:
            raise ValueError("Redacted output exceeded 64 KiB")
        self.lines.append(cleaned)
        self.channel.log(self.stream, cleaned)


def signal_group(child, signum):
    # Hold the waitable leader until the last signal so its PID cannot be reused.
    if child.returncode is not None:
        return
    try:
        os.killpg(child.pid, signum)
    except ProcessLookupError:
        return
    except PermissionError:
        if signum != signal.SIGKILL:
            raise
        # Darwin returns EPERM for a group containing just an exited leader.
        # Reap it and check for surviving members without sending a signal.
        child.wait(timeout=2)
        try:
            os.killpg(child.pid, 0)
        except ProcessLookupError:
            return
        raise


def supervise(child, channel, spec, captures, deadline):
    pipes = select.poll()
    sources = {child.stdout.fileno(): "stdout", child.stderr.fileno(): "stderr"}
    for fd in sources:
        pipes.register(fd, select.POLLIN)
    result = outcome("completed")
    stopped = False
    discard_output = False

    def cancel(reason):
        nonlocal result, deadline
        # Multiple failures must never restart the cleanup grace period.
        if result["state"] != "completed":
            return
        result = outcome("uncertain", reason + ". Verify external effects")
        if not stopped:
            signal_group(child, signal.SIGTERM)
            deadline = time.monotonic() + spec["cancel_grace_ms"] / 1000

    try:
        while sources or not stopped:
            channel.update()
            now = time.monotonic()
            if not stopped and channel.child_exited:
                signal_group(child, signal.SIGKILL)
                stopped = True
                deadline = now + 1
            if not stopped and (channel.cancelled or now >= deadline):
                cancel("Command interrupted" if channel.cancelled else "Command timed out")
            if now >= deadline:
                if stopped and sources:
                    result = outcome("uncertain", "Descendant still holds output pipes")
                break
            for fd, _events in pipes.poll(25):
                data = os.read(fd, 4096)
                if not data:
                    pipes.unregister(fd)
                stream = sources[fd] if data else sources.pop(fd)
                if discard_output:
                    # Drain both pipes so a cleanup handler can write without blocking.
                    continue
                try:
                    captures[stream].feed(data)
                except ValueError:
                    discard_output = True
                    cancel("Invalid UTF-8 or output exceeded 64 KiB")
    finally:
        if not stopped:
            signal_group(child, signal.SIGKILL)
        child.wait(timeout=2)
        child.stdout.close()
        child.stderr.close()
    if result["state"] == "completed":
        if child.returncode < 0:
            return outcome("uncertain", "Command terminated by a signal")
        result["exit_code"] = child.returncode
        channel.log("status", f"Exit code {child.returncode}\n")
    return result


def run(spec, profile, item, work, channel):
    env = {"HOME": work, "TMPDIR": work, "LANG": "C.UTF-8", "PATH": "/usr/bin:/bin"}
    env.update(spec["env"])
    literals = secrets(profile, spec)
    captures = {name: Capture(name, literals, channel) for name in ("stdout", "stderr")}
    channel.update()
    if channel.cancelled:
        return outcome("aborted", "Cancelled before launch")
    deadline = time.monotonic() + item["timeout_ms"] / 1000
    try:
        child = subprocess.Popen(
            [spec["executable"], *spec["args"]],
            env=env,
            cwd=work,
            start_new_session=True,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
    except OSError:
        return outcome("blocked", "Could not start the registered executable")
    result = supervise(child, channel, spec, captures, deadline)
    for name, capture in captures.items():
        result[name] = "".join(capture.lines)
    if channel.dropped:
        result["message"] += " Live log incomplete. Inspect the saved observation."
    return result


def execute(profile, item, channel):
    spec = profile["commands"].get(item["task"]["command"])
    if not spec:
        return outcome("blocked", "Command is not enrolled on this Host")
    if item["timeout_ms"] > profile["max_timeout_ms"]:
        return outcome("blocked", "Step timeout exceeds the Host grant")
    start = time.monotonic()
    try:
        with tempfile.TemporaryDirectory(prefix="as-") as work:
            result = run(spec, profile, item, work, channel)
    except (OSError, subprocess.SubprocessError):
        return outcome("uncertain", "Could not verify command cleanup")
    result["duration_ms"] = round((time.monotonic() - start) * 1000)
    return result


def respond(config, request, channel):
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
        return journal.deliver(lambda: execute(profile, item, channel))
    except (OSError, ValueError, TypeError, RecursionError):
        return outcome("uncertain", "Could not verify the worker journal")


def serve(path, channel):
    config = load(path)
    request = read_request()
    capabilities = probe(config["profile"])
    if request["kind"] == "probe":
        return {"kind": "probe", "probe": capabilities}
    return {"kind": "outcome", "outcome": respond(config, request, channel)}


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--config", type=Path, default=Path("/etc/airstrike/worker.json"))
    parser.add_argument("operation", choices=["serve"])
    try:
        channel = Channel()
        channel.finish(serve(parser.parse_args().config, channel))
    except Exception:  # noqa: BLE001 - report failures without disclosing private data
        # Diagnostics may contain private configuration or command output.
        sys.exit("Worker rejected the request, configuration or connection")
