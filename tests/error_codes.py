"""Verify additive protocol fields across a real engine session."""
from pathlib import Path
from tempfile import TemporaryDirectory

from engine_test_client import engine_requests


with TemporaryDirectory() as directory:
    archive = Path(directory) / "invalid.zip"
    archive.write_bytes(b"invalid")
    unsupported, invalid, success = engine_requests(
        {"command": "does_not_exist"},
        {"command": "inspect_scenario_import", "path": str(archive)},
        {"command": "list", "directory": directory},
    )
    assert unsupported == dict(version=1, error="unknown command",
                               error_code="engine.unknown_command", error_args={}), unsupported
    assert invalid["error_code"] == "scenario.invalid_archive", invalid
    assert invalid["error"].endswith("input is not a supported ZIP or WSN archive"), invalid
    assert invalid["error_args"] == {}, invalid
    assert set(success) == {"version", "result"}, success
