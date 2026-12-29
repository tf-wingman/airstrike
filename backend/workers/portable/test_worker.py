"""Exercise the forced command through stdin/stdout without an SSH account."""

import json
import os
import runpy
import select
import signal
import subprocess
import sys
import tempfile
import unittest
import uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from unittest.mock import Mock, call, patch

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

    def fixture(self, code):
        self.command["args"] = ["-IS", "-c", code]
        self.save()

    def test_live_frames_private_workspace_and_receipt(self):
        self.command["env"] = {"TEST_VALUE": "private-value"}
        self.profile["redact"] = ["hidden"]
        self.fixture(
            "import os, sys\n"
            "assert sys.stdin.read() == ''\n"
            "assert 'SSH_CONNECTION' not in os.environ\n"
            "assert os.path.samefile('.', os.getenv('HOME'))\n"
            "assert os.path.samefile('.', os.getenv('TMPDIR'))\n"
            "print('PASS fixtürè', flush=True)\n"
            "print(os.getenv('TEST_VALUE'), file=sys.stderr)\n"
            "print('hid', end='', flush=True)\n"
            "print('den')\n"
            "print('TOKEN=private-key')\n"
            "print('-----BEGIN PRIVATE KEY-----\\nsecret content\\n-----END PRIVATE KEY-----')\n"
            "sys.exit(7)"
        )
        request = self.request()
        logs = self.run_worker(request)
        result = logs.pop()["outcome"]
        self.assertEqual(result["state"], "completed")
        self.assertEqual(result["exit_code"], 7)
        for stream in ("stdout", "stderr"):
            observed = "".join(r["log"]["text"] for r in logs if r["log"]["stream"] == stream)
            self.assertEqual(observed, result[stream])
            self.assertIn("[redacted]", observed)
        self.assertIn("PASS fixtürè", result["stdout"])
        for text in ("private-value", "hidden", "private-key", "secret content"):
            self.assertNotIn(text, json.dumps([logs, result]))
        request["kind"] = "receipt"
        self.assertEqual(self.result(request), result)

    def test_multiline_and_escaped_fields_never_enter_evidence(self):
        self.fixture(
            "print('safe')\n"
            r"""print(r'{"\u0074oken":"private-value"}')"""
            "\n"
            "print('\"credentials\":', flush=True)\n"
            'print(\'{"field":"private-value"}\')\n'
        )
        request = self.request()
        frames = self.run_worker(request)
        self.assertNotIn("private-value", json.dumps(frames))
        self.assertIn("safe", frames[-1]["outcome"]["stdout"])
        request["kind"] = "receipt"
        self.assertNotIn("private-value", self.result(request)["stdout"])

    def test_json_escaped_literals_in_keys_and_values_stay_private(self):
        values = ['quoted"detail', r"path\detail", "tab\tdetail", "pair🌐detail", r'\u0041"🌐']
        self.profile["redact"] = ["mask:" + value for value in values]
        self.command["env"] = {f"ITEM_{i}": "env:" + value for i, value in enumerate(values)}
        self.fixture(
            "import json, os, sys\n"
            f"for i in range({len(values)}):\n"
            "    value = os.environ[f'ITEM_{i}']\n"
            "    for text in (value, 'mask:' + value[4:]):\n"
            "        print(json.dumps({'details': [{'detail': 'prefix:' + text}]}))\n"
            "        print(json.dumps({text: 'value'}), file=sys.stderr)\n"
            r"""print(r'{"ok":"ordinary\ttext \ud83c\udf10"}')"""
            "\n"
        )
        request = self.request()
        frames = self.run_worker(request)
        result = frames.pop()["outcome"]
        self.assertEqual(result["state"], "completed")
        for stream in ("stdout", "stderr"):
            expected = "[redacted]\n" * (2 * len(values))
            if stream == "stdout":
                expected += r'{"ok":"ordinary\ttext \ud83c\udf10"}' + "\n"
            live = "".join(f["log"]["text"] for f in frames if f["log"]["stream"] == stream)
            self.assertEqual(live, expected)
            self.assertEqual(result[stream], expected)
        request["kind"] = "receipt"
        self.assertEqual(self.result(request), result)

    def test_registered_commands_only(self):
        for task in (
            {"kind": "script", "script": "echo forbidden"},
            {"kind": "command", "command": "unregistered"},
            {"kind": "echo", "text": "no"},
        ):
            request = self.request()
            request["invocation"]["task"] = task
            self.assertEqual(self.result(request)["state"], "blocked")
        request = self.request()
        request["invocation"]["timeout_ms"] = 121_000
        self.assertEqual(self.result(request)["state"], "blocked")
        request = self.request()
        request["invocation"]["task"]["args"] = ["forbidden"]
        self.run_worker(request, valid=False)
        request = self.request()
        request["invocation"]["inputs"] = [{}]
        self.run_worker(request, valid=False)

    def test_racing_dispatches_only_run_once(self):
        counter = self.root / "counter"
        self.fixture(f"open({str(counter)!r}, 'a').write('1')")
        request = self.request()
        with ThreadPoolExecutor(max_workers=6) as pool:
            replies = list(pool.map(self.result, [request] * 6))
        self.assertIn("completed", {r["state"] for r in replies})
        self.assertEqual(self.result(request)["exit_code"], 0)
        request["invocation"]["timeout_ms"] += 1
        self.assertEqual(self.result(request)["state"], "blocked")
        self.assertEqual(counter.read_text(), "1")

    def test_timeout_and_bounded_output(self):
        self.fixture("import time; time.sleep(8)")
        request = self.request()
        request["invocation"]["timeout_ms"] = 100
        self.assertEqual(self.result(request)["state"], "uncertain")
        self.fixture("print('x' * 65537)")
        self.assertEqual(self.result(self.request())["state"], "uncertain")
        self.fixture("import sys; sys.stderr.buffer.write(b'\\xff')")
        self.assertEqual(self.result(self.request())["state"], "uncertain")

    def test_bad_output_allows_cleanup_and_discards_further_output(self):
        for fd, data in ((1, "b'\\xff\\n'"), (2, "b'x' * 65537")):
            with self.subTest(fd=fd):
                marker = self.root / f"cleanup-{fd}"
                self.command["cancel_grace_ms"] = 2000
                self.fixture(
                    "import os, signal, sys, time\n"
                    "def clean(*_):\n"
                    # Both writes exceed a typical pipe buffer. Cleanup must still finish.
                    "    for pipe in (1, 2):\n"
                    "        os.write(pipe, b'cleanup-output\\n' * 32768)\n"
                    f"    open({str(marker)!r}, 'w').write('cleaned')\n"
                    "    sys.exit(0)\n"
                    "signal.signal(signal.SIGTERM, clean)\n"
                    f"os.write({fd}, {data})\n"
                    "time.sleep(10)"
                )
                request = self.request()
                frames = self.run_worker(request)
                result = frames.pop()["outcome"]
                self.assertEqual(result["state"], "uncertain")
                self.assertIn("Invalid UTF-8", result["message"])
                self.assertEqual(marker.read_text(), "cleaned")
                self.assertEqual(frames, [])
                self.assertEqual((result["stdout"], result["stderr"]), ("", ""))
                request["kind"] = "receipt"
                self.assertEqual(self.result(request), result)

    def test_flood_after_bad_output_cannot_extend_grace(self):
        self.command["cancel_grace_ms"] = 100
        self.fixture(
            "import os, signal\n"
            "signal.signal(signal.SIGTERM, signal.SIG_IGN)\n"
            "while True:\n"
            "    os.write(1, b'\\xff\\n' * 2048)\n"
        )
        result = self.result(self.request())
        self.assertEqual(result["state"], "uncertain")
        self.assertGreaterEqual(result["duration_ms"], 100)
        self.assertLess(result["duration_ms"], 4000)

    def test_permission_error_needs_proof_the_group_is_gone(self):
        signal_group = runpy.run_path(str(WORKER))["signal_group"]
        for probe in [ProcessLookupError(), PermissionError(), None]:
            child = Mock(pid=12345, returncode=None)
            child.wait.side_effect = lambda timeout, process=child: setattr(
                process, "returncode", 0
            )
            with patch.object(os, "killpg", side_effect=[PermissionError(), probe]) as kill:
                if isinstance(probe, ProcessLookupError):
                    signal_group(child, signal.SIGKILL)
                else:
                    with self.assertRaises(PermissionError):
                        signal_group(child, signal.SIGKILL)
                # A cleanup retry must never signal a PID released by wait().
                signal_group(child, signal.SIGKILL)
                child.wait.assert_called_once_with(timeout=2)
                self.assertEqual(
                    kill.call_args_list, [call(child.pid, signal.SIGKILL), call(child.pid, 0)]
                )

    def test_descendant_cannot_keep_output_open_after_command_exit(self):
        self.fixture(
            "import os, time\n"
            "if not os.fork():\n"
            "    time.sleep(3)\n"
            "    print('descendant still running')\n"
            "else:\n"
            "    print('finished')\n"
        )
        result = self.result(self.request())
        self.assertEqual(result["state"], "completed")
        self.assertEqual(result["stdout"], "finished\n")

    def test_unicode_log_frames_remain_bounded(self):
        self.fixture("print('🌐' * 15000)")
        frames = self.run_worker(self.request())
        result = frames.pop()["outcome"]
        self.assertEqual(result["state"], "completed")
        chunks = [r["log"]["text"] for r in frames if r["log"]["stream"] == "stdout"]
        self.assertTrue(all(len(s.encode()) <= 4096 for s in chunks))
        self.assertEqual("".join(chunks), "🌐" * 15000 + "\n")

    def test_nonprivate_journal_rejects_before_effect(self):
        marker = self.root / "called"
        self.fixture(f"open({str(marker)!r}, 'w').close()")
        self.data.mkdir()
        self.data.chmod(0o755)
        self.assertEqual(self.result(self.request())["state"], "uncertain")
        self.assertFalse(marker.exists())

    def test_disconnect_does_not_skip_operator_cleanup(self):
        signal_file = self.root / "cancel"
        self.fixture(
            "import signal, sys, time\n"
            "def stop(*_):\n"
            f"    open({str(signal_file)!r}, 'w').write('stopped')\n"
            "    sys.exit(1)\n"
            "signal.signal(signal.SIGTERM, stop)\n"
            "print('ready', flush=True)\n"
            "time.sleep(15)"
        )
        request = self.request()
        with subprocess.Popen(
            self.cli(), stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE
        ) as worker:
            worker.stdin.write(json.dumps(request).encode() + b"\n")
            worker.stdin.close()
            self.assertTrue(select.select([worker.stdout], [], [], 3)[0])
            self.assertEqual(json.loads(worker.stdout.readline())["log"]["text"], "ready\n")
            worker.stdout.close()
            worker.wait(timeout=4)
        self.assertEqual(signal_file.read_text(), "stopped")
        request["kind"] = "receipt"
        result = self.result(request)
        self.assertEqual(result["state"], "uncertain")
        self.assertEqual(result["stdout"], "ready\n")
        if os.getenv("AIRSTRIKE_RUST_WORKER"):
            self.assertEqual(self.native_result(request), result)

    def native_result(self, command):
        result = subprocess.run(
            [os.environ["AIRSTRIKE_RUST_WORKER"], "--config", str(self.config), "serve"],
            input=json.dumps(command).encode() + b"\n",
            capture_output=True,
            timeout=6,
            check=True,
        )
        return json.loads(result.stdout.splitlines()[-1])["outcome"]

    @unittest.skipUnless(
        os.getenv("AIRSTRIKE_RUST_WORKER"), "Set AIRSTRIKE_RUST_WORKER to compare journals"
    )
    def test_interoperate_with_rust_worker(self):
        self.fixture("print('Héllo!')")
        for first, second in [(self.result, self.native_result), (self.native_result, self.result)]:
            request = self.request()
            result = first(request)
            self.assertEqual(result["state"], "completed")
            request["kind"] = "receipt"
            self.assertEqual(second(request), result)
            request["kind"] = "invoke"
            self.assertEqual(second(request), result)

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
