"""Exercise static EffectBooster recipe loading through the engine JSONL API."""
from pathlib import Path
import os
import struct
import tempfile
import zlib

from coupon_roundtrip import write_classic_area, write_summary
from dialogue import message
from engine_test_client import engine_requests


def png_pixels(response):
    result = response["result"]
    data = bytes(result["png"])
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    pos, chunks = 8, []
    while pos < len(data):
        length = struct.unpack_from(">I", data, pos)[0]
        tag, payload = data[pos + 4:pos + 8], data[pos + 8:pos + 8 + length]
        assert zlib.crc32(tag + payload) == struct.unpack_from(">I", data, pos + 8 + length)[0]
        if tag == b"IDAT":
            chunks.append(payload)
        pos += 12 + length
    w, h = result["width"], result["height"]
    raw = zlib.decompress(b"".join(chunks))
    stride = 1 + w * 4
    assert len(raw) == h * stride
    assert all(raw[y * stride] == 0 for y in range(h))
    return [[tuple(raw[offset:offset + 4])
             for offset in range(y * stride + 1, (y + 1) * stride, 4)]
            for y in range(h)]


def main():
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp) / "Visual"
        write_summary(folder, 40000, "EffectBooster test scenario.")
        write_classic_area(folder, message("", "Ready."), [])
        start = dict(command="start", path=str(folder / "Summary.wsm"), member_levels=[2])
        (folder / "material").mkdir()
        (folder / "material" / "scene.jpy1").write_text("""
[init]
backwidth=3
backheight=2
backcolor=$112233
[Fill]
width=2
height=1
position=1,0
color=$AABBCC
transparent=0
savecache=1
[Hidden]
color=lime
width=1
height=1
visible=0
[Load]
loadcache=1
position=-1,1
transparent=0
""", encoding="ascii")
        (folder / "material" / "animated.jpy1").write_text(
            "[init]\nbackwidth=3\nbackheight=2\n[Frame]\nanimation=1\nwait=50\n", encoding="ascii")
        (folder / "material" / "cycle.jpy1").write_text(
            "[init]\nfilename=cycle.jpy1\n", encoding="ascii")
        (folder / "material" / "oversize.jpy1").write_text(
            "[init]\nbackwidth=90000\nbackheight=90000\n", encoding="ascii")
        (folder.parent / "external.jpy1").write_text("[init]\nbackcolor=red\n", encoding="ascii")
        (folder / "material" / "escape.jpy1").write_text(
            "[init]\nfilename=../../external.jpy1\n", encoding="ascii")

        def get(path, mask=False):
            return dict(command="effect_booster_image", path=path, mask=mask)

        before, opened, plain, masked, dynamic, cyclic, oversized, escape, outside = engine_requests(
            get("material/scene.jpy1"), start,
            get("material\\scene.jpy1"), get("material/scene.jpy1", True),
            get("material/animated.jpy1"), get("material/cycle.jpy1"), get("material/oversize.jpy1"),
            get("material/escape.jpy1"), get("../external.jpy1"),
        )
        assert "no active adventure" in before["error"]
        assert opened["result"]["message"] == "Ready."
        a, b = (0x11, 0x22, 0x33, 255), (0xAA, 0xBB, 0xCC, 255)
        assert png_pixels(plain) == [[a, b, b], [b, a, a]]
        assert png_pixels(masked) == [[(*a[:3], 0), b, b], [b, (*a[:3], 0), (*a[:3], 0)]]
        assert "static EffectBooster option: animation" in dynamic["error"]
        assert "cyclic" in cyclic["error"]
        assert "dimensions exceed limit" in oversized["error"]
        assert "escapes scenario" in escape["error"] and "escapes scenario" in outside["error"]
        if os.name == "nt":
            # A 2x1 RGB source with red, green. Upper-left colorkey must reveal the background.
            data = struct.pack("<2sIHHI", b"BM", 62, 0, 0, 54)
            data += struct.pack("<IiiHHIIiiII", 40, 2, 1, 1, 24, 0, 8, 0, 0, 0, 0)
            data += bytes([0, 0, 255, 0, 255, 0, 0, 0])
            (folder / "pixel.bmp").write_bytes(data)
            (folder / "material" / "raster.jpy1").write_text(
                "[init]\nbackwidth=2\nbackheight=1\nbackcolor=blue\n"
                "[Source]\nfilename=../pixel.bmp\ntransparent=1\n", encoding="ascii")
            _, raster = engine_requests(start, get("material/raster.jpy1"))
            assert png_pixels(raster) == [[(0, 0, 255, 255), (0, 255, 0, 255)]]
    print("EffectBooster static composition, key transparency, and resource limits passed.")


if __name__ == "__main__":
    main()

