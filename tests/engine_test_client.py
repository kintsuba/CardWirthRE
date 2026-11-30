import json
import os
from pathlib import Path
import subprocess


ROOT = Path(__file__).resolve().parents[1]
ENGINE = ROOT / "target" / "debug" / (
    "cardwirth-engine.exe" if os.name == "nt" else "cardwirth-engine"
)


def encode_request(request):
    return json.dumps(dict(version=1, **request)) + "\n"


def engine_requests(*requests):
    result = subprocess.run(
        [ENGINE], input="".join(map(encode_request, requests)),
        encoding="utf-8", capture_output=True, check=True, timeout=15,
    )
    replies = list(map(json.loads, result.stdout.splitlines()))
    assert len(replies) == len(requests), replies
    return replies
