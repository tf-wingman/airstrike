"""Record named observations before native assertions can interrupt a test."""

import json
import os
from pathlib import Path
import pytest


class Probe:
    def __init__(self, native_id, row, tmp):
        self.variant = row["variant"]
        self.inputs = row["inputs"]
        self.source = Path(os.environ.get("AIRSTRIKE_SOURCE", "/source"))
        self.product = Path(os.environ.get("AIRSTRIKE_PRODUCT", "/product"))
        self.fixtures = Path(row["fixtures"])
        self.tmp = tmp
        self._id = native_id
        self._checks = row["checks"]
        self._outputs = {}
        self._event(started=True)

    def _event(self, **data):
        path = os.environ.get("AIRSTRIKE_EVENTS")
        if path:
            with open(path, "a", encoding="utf-8") as f:
                f.write(json.dumps(dict(data, native_id=self._id), allow_nan=False) + "\n")

    def capture(self, step, name, actual):
        self._outputs[f"{step}.{name}"] = actual
        self._event(step_id=step, capture=name, actual=actual)

    def expected(self, check_id):
        check = self._checks[check_id]
        if check.get("output"):
            return self._outputs[check["output"]]
        return check["expected"]

    def blocked(self, check_id, reason):
        self._event(step_id=self._checks[check_id]["step"], check_id=check_id,
                    actual=None, outcome="blocked", reason=reason)
        pytest.skip(reason)

    def check(self, check_id, actual, passed=None, trials=0):
        check = self._checks[check_id]
        if passed is None:
            if check["comparison"] != "eq" or check["tolerance"] is not None:
                raise ValueError(f"{check_id} requires an explicit comparison")
            passed = actual == self.expected(check_id)
        if type(passed) is not bool:
            raise TypeError("The comparison must yield a boolean")
        self._event(step_id=check["step"], check_id=check_id, actual=actual,
                    outcome="passed" if passed else "failed", trials=trials)
        assert passed, f"Observation {check_id} did not match"
