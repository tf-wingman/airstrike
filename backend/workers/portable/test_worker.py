"""Exercise the forced command through stdin/stdout without an SSH account."""

import json
import runpy
import subprocess
import sys
import tempfile
import unittest
import uuid
from pathlib import Path

WORKER = Path(__file__).resolve().with_name("airstrike-worker.py")


class WorkerTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.config = self.root / "worker.json"
        self.data = self.root / "journal"
        self.command = {
            "trusted": True,
            "executable": sys.executable,
            "args": ["-I", "-c", "print('done')"],
        }
        self.profile = {
            "identity": "worker-1",
            "commands": {"check": self.command},
        }
        self.target = str(uuid.uuid4())
        self.settings = {
            "target_id": self.target,
            "data_dir": str(self.data),
            "profile": self.profile,
        }
        self.save()

    def save(self):
        self.config.write_text(json.dumps(self.settings))
        self.config.chmod(0o600)

    def cli(self):
        return [sys.executable, "-I", "-S", str(WORKER), "--config", str(self.config), "serve"]

    def run_worker(self, request, valid=True):
        if isinstance(request, dict):
            request = json.dumps(request).encode() + b"\n"
        result = subprocess.run(
            self.cli(), check=False, input=request, capture_output=True, timeout=8
        )
        if valid:
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stderr, b"")
            self.assertTrue(result.stdout.endswith(b"\n"))
            return [json.loads(line) for line in result.stdout.splitlines()]
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, b"")
        self.assertNotIn(b"private-value", result.stderr)

    def request(self):
        return {
            "kind": "invoke",
            "identity": self.profile["identity"],
            "invocation": {
                "target_id": self.target,
                "attempt_id": str(uuid.uuid4()),
                "step_id": "case",
                "task": {"kind": "command", "command": "check"},
                "timeout_ms": 5000,
            },
        }

    def result(self, request):
        frame = self.run_worker(request)[-1]
        self.assertEqual(frame["kind"], "outcome")
        return frame["outcome"]

    def test_target_and_host_must_match(self):
        wrong = self.request()
        wrong["identity"] = "another-host"
        self.assertEqual(self.result(wrong)["state"], "blocked")
        wrong = self.request()
        wrong["invocation"]["target_id"] = str(uuid.uuid4())
        self.assertEqual(self.result(wrong)["state"], "blocked")
        wrong["kind"] = "receipt"
        self.assertEqual(self.result(wrong)["state"], "uncertain")
        self.assertFalse(self.data.exists())

    def test_durable_receipts_and_conflicts(self):
        module = runpy.run_path(str(WORKER))
        request = self.request()
        item = request["invocation"]
        journal = module["Journal"](self.data, request["identity"], item)
        request["kind"] = "receipt"
        self.assertEqual(self.result(request)["state"], "uncertain")
        self.assertFalse(journal.intent.exists())
        original = module["outcome"]("completed")
        original.update(exit_code=0, stdout="sample\n")
        self.assertEqual(journal.deliver(lambda: original), original)
        self.assertEqual(self.result(request), original)
        self.assertEqual(journal.deliver(self.fail), original)
        item["timeout_ms"] += 1
        self.assertEqual(self.result(request)["state"], "uncertain")
        changed = module["Journal"](self.data, request["identity"], item)
        self.assertEqual(changed.deliver(self.fail)["state"], "blocked")
        item["timeout_ms"] -= 1
        receipt = json.loads(journal.receipt.read_bytes())
        receipt["outcome"]["exit_code"] = 1
        journal.receipt.write_text(json.dumps(receipt))
        self.assertEqual(self.result(request)["state"], "uncertain")
        journal.intent.unlink()
        self.assertEqual(self.result(request)["state"], "uncertain")
        self.assertFalse(journal.intent.exists())

    def test_interrupted_invocation_cannot_be_repeated(self):
        module = runpy.run_path(str(WORKER))
        request = self.request()
        journal = module["Journal"](self.data, request["identity"], request["invocation"])
        with self.assertRaises(AssertionError):
            journal.deliver(self.fail)
        self.assertEqual(journal.deliver(self.fail)["state"], "uncertain")
        request["kind"] = "receipt"
        self.assertEqual(self.result(request)["state"], "uncertain")
        self.assertFalse(journal.receipt.exists())

    def test_probe(self):
        self.profile["commands"]["missing"] = {
            "executable": str(self.root / "missing"),
            "trusted": True,
        }
        self.save()
        (frame,) = self.run_worker({"kind": "probe"})
        self.assertEqual(frame["kind"], "probe")
        self.assertEqual(frame["probe"]["identity"], "worker-1")
        self.assertEqual(frame["probe"]["commands"], ["check"])
        self.assertGreater(frame["probe"]["cpu_count"], 0)
        self.assertNotIn(sys.executable, json.dumps(frame))

    def test_only_private_command_grants(self):
        probe = {"kind": "probe"}
        self.config.chmod(0o644)
        self.run_worker(probe, valid=False)
        self.command["trusted"] = False
        self.save()
        self.run_worker(probe, valid=False)
        self.command["trusted"] = True
        self.profile["allow_scripts"] = True
        self.save()
        self.run_worker(probe, valid=False)
        del self.profile["allow_scripts"]
        self.save()
        moved = self.config.rename(self.root / "real")
        self.config.symlink_to(moved)
        self.run_worker(probe, valid=False)

    def test_single_bounded_strict_record(self):
        line = b'{"kind":"probe"}'
        for sample in (
            line,
            line + b"\n" + line + b"\n",
            line + b" " * 1048576 + b"\n",
            b'{"kind":"probe","k\\u0069nd":"probe"}\n',
            b'{"kind":"probe","extra":"private-value"}\n',
            b'["probe"]\n',
        ):
            self.run_worker(sample, valid=False)


if __name__ == "__main__":
    unittest.main()
