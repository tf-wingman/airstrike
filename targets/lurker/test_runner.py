"""Offline checks for the Lurker adapter. No SSH sessions or builds."""

import json
import tempfile
import unittest
from pathlib import Path
from subprocess import CompletedProcess
from unittest.mock import patch

import runner


class RunnerTests(unittest.TestCase):
    def test_only_registered_probes(self):
        catalog = json.loads(
            Path(runner.__file__).with_name("target.json").read_bytes()
        )
        remote = {c["key"] for c in catalog["cases"] if "local" not in c["hosts"]}
        self.assertEqual(remote, set(runner.PROBES))
        with patch.object(runner, "run") as spawn:
            for key, host in (
                ("unknown", "local"),
                ("age-roundtrip", "local"),
                ("key-slot", "fedora"),
            ):
                self.assertEqual(runner.execute(key, host)["status"], "blocked")
            spawn.assert_not_called()

    def test_missing_site_is_a_blocker(self):
        with (
            tempfile.TemporaryDirectory() as root,
            patch.object(runner, "run") as spawn,
        ):
            result = runner.ssh(Path(root), "passphrase-length", "fedora")
            self.assertEqual(result["status"], "blocked")
            spawn.assert_not_called()

    def test_rust_requires_exact_success(self):
        for output, code, status in [
            ("running 0 tests", 0, "blocked"),
            ("running 1 test\ntest other ... ok", 0, "blocked"),
            ("running 1 test\ntest fixture ... ignored", 0, "blocked"),
            ("running 1 test\ntest fixture ... FAILED", 101, "failed"),
            ("running 1 test\ntest fixture ... ok", 0, "passed"),
            ("", 101, "blocked"),
        ]:
            with self.subTest(output=output):
                process = CompletedProcess(["cargo"], code, output, "")
                result = runner.evaluate_rust(process, "fixture", "As expected.", "rev")
                self.assertEqual(result["status"], status)

    def test_character_sets_including_trailing_space(self):
        alphabet = {
            "--uppercase": b"A",
            "--lowercase": b"a",
            "--numbers": b"1",
            "--special-characters": b"+",
            "--space": b" ",
        }

        def generate(*args):
            value = b"".join(alphabet[a] for a in args[3:])
            return CompletedProcess(args, 0, value.rjust(16, value[:1]) + b"\n")

        evidence = []
        with patch.object(runner, "cli", generate):
            runner.character_sets(evidence)
        self.assertEqual(len(set(evidence)), 30)

    def test_bad_generator_does_not_leak_passphrase(self):
        value = b"0123456789secret"
        evidence = []
        with (
            patch.object(runner, "cli", return_value=CompletedProcess([], 0, value)),
            self.assertRaises(runner.Mismatch) as failure,
        ):
            runner.character_sets(evidence)
        self.assertNotIn(value.decode(), str(failure.exception) + str(evidence))

    def test_identically_empty_help_responses_fail(self):
        with (
            patch.object(runner, "cli", return_value=CompletedProcess([], 0, b"")),
            self.assertRaises(runner.Mismatch),
        ):
            runner.command_help([])


if __name__ == "__main__":
    unittest.main()
