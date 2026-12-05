"""Exercise the notice board protocol with minimal Classic and NEXT summaries."""

from pathlib import Path
import struct
import tempfile

from engine_test_client import engine_requests


def summary(folder, title, area_version, tail, image=b""):
    folder.mkdir(parents=True)
    fields = [image, *(text.encode("cp932") + b"\0" for text in
                       (title, "依頼です。\\n来たれ冒険者。", "作者①", ""))]
    data = b"".join(struct.pack("<i", len(value)) + value for value in fields)
    path = folder / "Summary.wsm"
    path.write_bytes(data + struct.pack("<ii", 0, area_version) + tail)
    return path


def check(root):
    classic = summary(root / "Ask" / "classic", "洞窟", 40001,
                      struct.pack("<iiiii", 0, 0, 0, 1, 3), b"BM\xff")
    next_scenario = summary(root / "Next", "旅", 70002, bytes(22) + b"\x05\x09")
    older = summary(root / "Older", "古い依頼", 1, b"")
    corrupt = root / "Summary.wsm"
    corrupt.write_bytes(struct.pack("<i", 2**31 - 1))

    listing, image, empty, error = engine_requests(
        dict(command="list", directory=str(root)),
        dict(command="scenario_image", path=str(classic)),
        dict(command="scenario_image", path=str(next_scenario)),
        dict(command="scenario_image", path=str(corrupt)),
    )
    works = {Path(work["path"]): work for work in listing["result"]["scenarios"]}
    assert works[classic] == dict(path=str(classic), title="洞窟", start_area=1,
                                 format="Classic", description="依頼です。\n来たれ冒険者。",
                                 author="作者①", level_min=1, level_max=3, has_image=True)
    assert works[next_scenario]["format"] == "NEXT"
    assert (works[next_scenario]["level_min"], works[next_scenario]["level_max"]) == (5, 9)
    assert works[older]["level_min"] is None and works[older]["level_max"] is None
    assert "error" in works[corrupt]
    assert image["result"]["image"] == list(b"BM\xff")
    assert empty["result"]["image"] == []
    assert "error" in error


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(directory))
