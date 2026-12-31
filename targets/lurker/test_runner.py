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
        remote = {c["key"] for c in catalog["cases"] if "cli" in c["resources"]}
        self.assertEqual(remote, set(runner.PROBES))
        with patch.object(runner, "run") as spawn:
            for key, host in (
                ("unknown", "local"),
                ("age-roundtrip", "local"),
                ("key-slot", "fedora"),
            ):
                self.assertEqual(runner.execute(key, host)["status"], "blocked")
            spawn.assert_not_called()

    def test_vault_requires_persistence_and_cleanup_and_two_profiles(self):
        data = ["BUILD lurker 1.0"] + ["PROFILE luks2 ext4 privileged"] * 2
        data.extend("PASS " + stage for stage in runner.STAGES)

        def check(lines):
            return runner.vault_verdict(
                CompletedProcess([], 0, "\n".join(lines).encode()), "luks-ext4"
            )["status"]

        self.assertEqual(check(data), "passed")
        self.assertEqual(check(data[:-1]), "blocked")
        self.assertEqual(check(data[:1] + data[2:]), "failed")
        self.assertEqual(check([s for s in data if s != "PASS persistence"]), "failed")
        self.assertNotEqual(check(data + ["RETAINED as-vault-123"]), "passed")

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

    def test_observations_exclude_secrets_and_reject_commands(self):
        with patch.object(
            runner, "cli", return_value=CompletedProcess([], 0, b"secret\n", b"")
        ) as call:
            self.assertEqual(
                runner.observe("passphrase", "6"),
                {"length": "6", "exit": "0", "rangeError": "false"},
            )
            with self.assertRaises(ValueError):
                runner.observe("help", "other")
            call.assert_called_once()
        with patch.object(runner, "ssh") as ssh:
            for key in [
                "observe@cli@file@1;id",
                "observe@cli@help@delete",
                "observe@cli@file@99999",
                "observe@core@file@1",
            ]:
                self.assertEqual(runner.execute(key, "fedora")["status"], "blocked")
            ssh.assert_not_called()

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
