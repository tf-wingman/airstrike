"""Lurker adapter. Run one named Rust test or stream this file to a test host."""

import hashlib
import json
import os
import platform
import re
import shutil
import string
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path


def result(status, summary, evidence="", revision=""):
    return {
        "status": status,
        "summary": summary,
        "evidence": evidence,
        "revision": revision,
    }


def run(*args, **kwargs):
    return subprocess.run(args, capture_output=True, check=False, **kwargs)


def local(root, case):
    workspace = root / "lurker"
    if not (workspace / "Cargo.lock").is_file():
        return result("blocked", "Set AIRSTRIKE_SOURCE to the Lurker checkout.")
    crate, selector = case["source"].split("::", 1)
    binary = {
        "lurker-core": ["--lib"],
        "lurker-desktop": ["--bin", "lurker-desktop"],
    }[crate]
    revision = ""
    if shutil.which("git"):
        head = run("git", "rev-parse", "--verify", "HEAD", cwd=root, text=True)
        if head.returncode == 0:
            revision = head.stdout.strip()
            state = run(
                "git",
                "--no-optional-locks",
                "status",
                "--porcelain",
                "--",
                "lurker",
                cwd=root,
            )
            if state.returncode or state.stdout:
                revision += " + local changes"

    # Isolate build products from the developer's checkout. Use the existing
    # dependency cache, without fetching code or updating the lockfile.
    build = Path(__file__).resolve().parents[2] / "target" / "lurker"
    process = run(
        "cargo",
        "test",
        "--frozen",
        "-p",
        crate,
        *binary,
        "--",
        selector,
        "--exact",
        "--format=pretty",
        cwd=workspace,
        text=True,
        errors="replace",
        env={
            **os.environ,
            "CARGO_TARGET_DIR": str(build),
            "CARGO_PROFILE_TEST_DEBUG": "0",
            "CARGO_BUILD_JOBS": "10",
        },
    )
    return evaluate_rust(process, selector, case["expected"], revision)


def evaluate_rust(process, selector, expected, revision):
    lines = process.stdout.splitlines()
    # Rust's test harness exits successfully for filters matching zero tests.
    label = f"test {selector} ... "
    evidence = [line for line in lines if line.startswith((label, "test result:"))]
    if process.returncode == 0 and "running 1 test" in lines and label + "ok" in lines:
        return result("passed", expected, "\n".join(evidence), revision)
    if label + "FAILED" in lines:
        # Keep failure locations without assertion operands or fixture contents.
        evidence.extend(line[:300] for line in lines if " panicked at " in line)
        return result("failed", "The Rust test failed.", "\n".join(evidence), revision)

    if process.returncode:
        errors = [s[:300] for s in process.stderr.splitlines() if s.startswith("error")]
        evidence.extend(errors[:2])
        summary = "Cargo could not complete the test."
    else:
        summary = "The selected Rust test was absent or skipped."
    return result("blocked", summary, "\n".join(evidence), revision)


# Invoke the sibling project's standalone, reviewed file-only test on the guest.
# No runner arguments, paths or executable source are taken from a chat message.
VAULT_SHA = "7656d17124a5a9f0d87f0ee6b0ca56bcd24faa1bec497ac78d6db1e12a022718"
STAGES = [
    "create",
    "open",
    "write",
    "read",
    "close",
    "reopen",
    "persistence",
    "release",
    "cleanup",
]
PROFILES = {
    "luks-btrfs": ("Linux", "method='luks2', filesystem='btrfs'"),
    "luks-ext4": ("Linux", "method='luks2', filesystem='ext4'"),
    "cgd": ("NetBSD", ""),
}


def vault_source(root, resource, host):
    path = root.parent / "lurker-test-suites/runner/vault_smoke.py"
    code = path.read_bytes()
    if hashlib.sha256(code).hexdigest() != VAULT_SHA:
        raise ValueError
    system, options = PROFILES[resource]
    platform_id = {"fedora": "fedora", "opensuse": "opensuse-leap", "netbsd": "netbsd"}[
        host
    ]
    # The upstream script's run() owns all setup, signal handling and cleanup.
    return (
        code.split(b'if __name__ == "__main__":')[0]
        + f"""
import platform
if os.uname().sysname != {system!r} or (os.uname().sysname == "Linux" and platform.freedesktop_os_release()["ID"] != {platform_id!r}):
    sys.exit("Wrong host")
if any(name.startswith("as-vault-") for name in os.listdir("/var/tmp")):
    marker("FAIL", "preflight", "existing-fixture")
    sys.exit(1)
version = subprocess.run([program(PROFILES[os.uname().sysname][1]), "--version"], capture_output=True, timeout=8)
if version.returncode or not re.fullmatch(rb"lurker [0-9A-Za-z.+-]+\\n?", version.stdout):
    sys.exit("Unknown version")
marker("BUILD", version.stdout.decode().strip())
sys.exit(run(argparse.Namespace(lurker=None, scratch=None), {options}))
""".encode()
    )


def vault_verdict(process, resource):
    revision = ""
    markers = []
    for line in process.stdout.decode(errors="replace").splitlines():
        if re.fullmatch(r"BUILD lurker [0-9A-Za-z.+-]+", line):
            revision = line[6:]
        elif re.fullmatch(
            r"(?:PASS|FAIL|RETAINED|PROFILE) [A-Za-z0-9_ -]{1,120}", line
        ):
            markers.append(line)
    evidence = "\n".join(markers)
    passed = [line[5:] for line in markers if line.startswith("PASS ")]
    failure = next((line for line in markers if line.startswith("FAIL ")), None)
    profile = [line for line in markers if line.startswith("PROFILE ")]
    if resource != "cgd":
        fs = resource.split("-")[1]
        if len(profile) != 2 or not all(
            row.startswith(f"PROFILE luks2 {fs} ") for row in profile
        ):
            failure = failure or "Missing filesystem verification"
    if (
        process.returncode == 0
        and passed == STAGES
        and not failure
        and revision
        and not any(line.startswith("RETAINED ") for line in markers)
    ):
        return result(
            "passed",
            "All 8,192 bytes survived close and reopen. The vault was released and removed.",
            evidence,
            revision,
        )
    if failure and failure.startswith("FAIL preflight "):
        return result("blocked", failure, evidence, revision)
    if "cleanup" not in passed:
        return result(
            "blocked",
            "Cleanup unconfirmed. Inspect the host before using it again.",
            evidence,
            revision,
        )
    if failure and failure.split()[-1] in {
        "permission-denied",
        "authorization-required",
        "authorization-denied",
        "missing-dependency",
        "space-exhausted",
        "cli-timeout",
        "device-mapper-unavailable",
    }:
        return result("blocked", failure, evidence, revision)
    return result(
        "failed",
        failure or "The vault did not complete all operations.",
        evidence,
        revision,
    )


def ssh(root, key, host, resource=None):
    vault = key == "vault-cycle"
    try:
        source = (
            vault_source(root, resource, host) if vault else Path(__file__).read_bytes()
        )
    except (KeyError, OSError, ValueError):
        return result(
            "blocked",
            "Install the reviewed vault_smoke.py from lurker-test-suites beside the Lurker checkout.",
        )
    site = root / "tools/lurker-test-suites/conf/site.toml"
    try:
        with site.open("rb") as f:
            destination = tomllib.load(f)["hosts"][host]["ssh"]
        if not re.fullmatch(r"[\w.\-]+(?:@[\w.\-]+)?", destination, re.ASCII):
            raise ValueError
    except (OSError, KeyError, TypeError, ValueError):
        return result(
            "blocked", f"Configure hosts.{host}.ssh in the Lurker test site.toml."
        )
    process = run(
        "ssh",
        "-T",
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=5",
        "-o",
        "StrictHostKeyChecking=yes",
        "-o",
        "ClearAllForwardings=yes",
        "-o",
        "ForwardAgent=no",
        "--",
        destination,
        "python3",
        "-I",
        "-B",
        "-S",
        "-",
        key,
        host,
        input=source,
        timeout=1100 if vault else 95 if key.startswith("observe-file-") else 37,
    )
    if vault:
        return vault_verdict(process, resource)
    if process.returncode == 255:
        return result(
            "blocked", "SSH failed. Check host availability, host key and login."
        )
    if process.returncode:
        return result("blocked", "The remote runner requires Python 3.11 or later.")
    try:
        return json.loads(process.stdout)
    except ValueError:
        return result("blocked", "The host did not return a test result.")


# Only these operations are exposed to the SSH transport. No product output
# (especially passphrases or key material) is copied to the evidence log.
class Mismatch(Exception):
    pass


def require(condition, message):
    if not condition:
        raise Mismatch(message)


def cli(*args, cwd=None):
    return run("lurker", *args, cwd=cwd, stdin=subprocess.DEVNULL, timeout=6)


def age_roundtrip(evidence, size=4096):
    with tempfile.TemporaryDirectory(prefix="airstrike-", dir="/tmp") as directory:
        work = Path(directory)
        data = (bytes(range(256)) * (size // 256 + 1))[:size]
        (work / "input").write_bytes(data)
        for action, args in [
            ("generateKeyPair", ["--output", "identity"]),
            ("recipientExport", ["--private-key", "identity", "--output", "recipient"]),
            ("encrypt", ["--recipient", "recipient", "input", "encrypted"]),
            ("decrypt", ["--private-key", "identity", "encrypted", "recovered"]),
        ]:
            process = cli(action, "--method", "age", *args, cwd=work)
            require(
                process.returncode == 0, f"{action} exited with {process.returncode}."
            )
            evidence.append(f"{action} succeeded")
        encrypted, recovered = work / "encrypted", work / "recovered"
        require(
            encrypted.is_file()
            and encrypted.read_bytes().startswith(b"age-encryption.org/v1\n"),
            "The output did not have an age header.",
        )
        require(
            recovered.is_file() and recovered.read_bytes() == data,
            "The recovered file did not match the original.",
        )
    evidence.append("Temporary directory removed")
    return f"Decryption restored all {len(data):,} bytes."


def length_limits(evidence):
    for length in (0, 1, 4096, 4097):
        process = cli("generatePassphrase", "--length", str(length))
        if 1 <= length <= 4096:
            require(
                process.returncode == 0
                and len(process.stdout.removesuffix(b"\n")) == length,
                f"The CLI did not produce {length} characters.",
            )
            evidence.append(f"Accepted length {length}")
        else:
            require(
                process.returncode == 1
                and not process.stdout
                and b"1 to 4096 characters" in process.stderr,
                f"Expected a range error for length {length}.",
            )
            evidence.append(f"Rejected length {length} with a range error")
    return "Accepted 1 and 4,096 characters. Rejected 0 and 4,097."


def character_sets(evidence):
    classes = {
        "uppercase": set(string.ascii_uppercase.encode()),
        "lowercase": set(string.ascii_lowercase.encode()),
        "numbers": set(string.digits.encode()),
        "special-characters": set(string.punctuation.encode()),
        "space": {32},
    }
    for mask in range(1, 1 << len(classes)):
        flags = [name for i, name in enumerate(classes) if mask & (1 << i)]
        if flags == ["space"]:
            continue
        policy = ", ".join(flags)
        args = ["--" + name for name in flags]
        process = cli("generatePassphrase", "--length", "16", *args)
        value = process.stdout.removesuffix(b"\n")
        require(
            process.returncode == 0 and len(value) == 16,
            f"Expected 16 characters for {policy}.",
        )
        allowed = set().union(*(classes[name] for name in flags))
        require(
            set(value) <= allowed
            and all(classes[name].intersection(value) for name in flags),
            f"Character policy mismatch for {policy}.",
        )
        evidence.append(f"Verified {policy}")
    return "All 30 character policies held."


def command_help(evidence):
    for action in ("create", "open", "close", "encrypt", "decrypt"):
        variants = [cli(action, "--help"), cli(action, "-h"), cli("help", action)]
        usage = variants[0].stdout
        require(
            usage.startswith(f"lurker {action} ".encode())
            and all(p.returncode == 0 and p.stdout == usage for p in variants),
            f"The three help commands did not all show the same usage for {action}.",
        )
        evidence.append(f"{action} · three matching help responses")
    return "All five actions returned identical help across three spellings."


PROBES = {
    "age-roundtrip": age_roundtrip,
    "character-sets": character_sets,
    "passphrase-length": length_limits,
    "command-help": command_help,
}


def observe(tool, value):
    # These are data sources for declarative checks. Never forward credentials
    # or unreviewed arguments from the web application to the installed CLI.
    if tool == "passphrase" and value.isdecimal() and int(value) <= 4097:
        proc = cli("generatePassphrase", "--length", value)
        return {
            "exit": str(proc.returncode),
            "length": str(len(proc.stdout.removesuffix(b"\n"))),
            "rangeError": str(b"1 to 4096 characters" in proc.stderr).lower(),
        }
    if tool == "help" and value in ("create", "open", "close", "encrypt", "decrypt"):
        responses = [cli(value, "--help"), cli(value, "-h"), cli("help", value)]
        require(
            all(p.stdout.startswith(f"lurker {value} ".encode()) for p in responses),
            "Missing usage output.",
        )
        facts = {
            name: hashlib.sha256(p.stdout).hexdigest()
            for name, p in zip(("long", "short", "subcommand"), responses, strict=True)
        }
        facts["exit"] = str(next((p.returncode for p in responses if p.returncode), 0))
        facts["usage"] = (
            responses[0].stdout.splitlines()[0].decode(errors="replace")[:256]
        )
        return facts
    if tool == "file" and value.isdecimal() and int(value) <= 65536:
        age_roundtrip([], int(value))
        return {"recovered": value, "matches": "true", "format": "age"}
    raise ValueError("Unsupported observation")


def probe(key, host):
    system = platform.system()
    platform_id = (
        platform.freedesktop_os_release()["ID"] if system == "Linux" else system.lower()
    )
    expected = {"fedora": "fedora", "netbsd": "netbsd", "opensuse": "opensuse-leap"}
    if platform_id != expected[host]:
        return result(
            "blocked", "The SSH host does not match its configured operating system."
        )
    if not shutil.which("lurker"):
        return result("blocked", "The Lurker CLI is missing from the host’s PATH.")
    version = cli("--version")
    if version.returncode or not re.fullmatch(
        rb"lurker [0-9A-Za-z.+-]+\n?", version.stdout
    ):
        return result("blocked", "Could not identify the installed Lurker version.")
    revision = version.stdout.decode().strip()
    evidence = [f"{platform_id} · {platform.machine()}"]
    try:
        if key.startswith("observe-"):
            _, tool, inputs = key.split("-", 2)
            facts = {v: observe(tool, v) for v in inputs.split(",")}
            return dict(
                result("passed", "Collected observations.", evidence[0], revision),
                facts=facts,
            )
        summary = PROBES[key](evidence)
    except Mismatch as error:
        return result("failed", str(error), "\n".join(evidence), revision)
    return result("passed", summary, "\n".join(evidence), revision)


def execute(key, host):
    if sys.argv[0] == "-":  # Streamed over SSH.
        return probe(key, host)
    here = Path(__file__).resolve().parent
    root = Path(os.getenv("AIRSTRIKE_SOURCE", here.parents[2] / "lurker")).resolve()
    catalog = json.loads((here / "target.json").read_bytes())
    key, _, resource = key.partition("@")
    case = next((c for c in catalog["cases"] if c["key"] == key), None)
    allowed = next((h["resources"] for h in catalog["hosts"] if h["key"] == host), [])
    if key == "observe":
        resource, tool, raw = resource.split("@")
        inputs = raw.split(",")
        spec = next((t for t in catalog["tools"] if t["key"] == tool), None)
        if (
            not spec
            or resource not in allowed
            or resource not in spec["resources"]
            or not 1 <= len(inputs) <= 12
            or not re.fullmatch(r"[a-z0-9,]+", raw)
            or not all(
                v in spec["choices"]
                or (
                    spec["maximum"] is not None
                    and v.isdecimal()
                    and int(v) <= spec["maximum"]
                )
                for v in inputs
            )
        ):
            return result("blocked", "Unsupported operation, resource or input.")
        if tool == "vault":
            out = ssh(root, "vault-cycle", host, resource)
            if out["status"] == "passed":
                method, fs = (
                    ("cgd", "native")
                    if resource == "cgd"
                    else ("luks2", resource.split("-")[1])
                )
                out["facts"] = {
                    v: {
                        "completed": "true",
                        "bytes": "8192",
                        "method": method,
                        "filesystem": fs,
                    }
                    for v in inputs
                }
            return out
        return ssh(root, "observe-" + tool + "-" + raw, host)
    if (
        not case
        or not set(allowed).intersection(case["resources"])
        or (resource and (resource not in allowed or resource not in case["resources"]))
    ):
        return result("blocked", "This case and host are not in the target inventory.")
    if key == "vault-cycle":
        if resource not in allowed or resource not in PROFILES:
            return result("blocked", "Unknown vault profile.")
        return ssh(root, key, host, resource)
    if host == "local":
        return local(root, case)
    if key not in PROBES or not re.fullmatch(r"[a-z0-9-]+", host):
        return result("blocked", "No SSH probe is registered for this case.")
    return ssh(root, key, host)


if __name__ == "__main__":
    try:
        observation = execute(*sys.argv[1:])
    except subprocess.TimeoutExpired:
        observation = result("blocked", "The host or command exceeded its time limit.")
    except OSError as error:
        observation = result(
            "blocked", f"Test setup or cleanup failed. {error.strerror}."
        )
    print(json.dumps(observation))
