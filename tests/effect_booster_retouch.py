"""Verify an authored JPY1 spread-and-tone recipe through JSONL."""
import os
from pathlib import Path
import struct
import tempfile

from coupon_roundtrip import write_classic_area, write_summary
from dialogue import message
from effect_booster import png_pixels
from engine_test_client import engine_requests


def main():
    if os.name != "nt":
        print("SKIP: BMP decoding for EffectBooster currently requires Windows")
        return
    with tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp) / "Retouch"
        write_summary(directory, 40000, "EffectBooster retouch.")
        write_classic_area(directory, message("", "Ready."), [])
        width, height = 8, 1
        rgb = [(i * 31, i * 10, i * 7) for i in range(width)]
        rows = bytes(c for r, g, b in rgb for c in (b, g, r))
        bmp = struct.pack("<2sIHHI", b"BM", 54 + len(rows), 0, 0, 54)
        bmp += struct.pack("<IiiHHIIiiII", 40, width, height, 1, 24, 0, len(rows), 0, 0, 0, 0)
        (directory / "Input.bmp").write_bytes(bmp + rows)
        (directory / "spread.jpy1").write_text(
            "[init]\nfilename=Input.bmp\ncolormap=1\nfilter=8\n", encoding="ascii")
        (directory / "solid.jpy1").write_text(
            "[init]\nbackwidth=2\nbackheight=1\nbackcolor=blue\n"
            "[layer]\nfilename=Input.bmp\nwidth=2\nheight=1\n"
            "transparent=1\nfilter=9\n", encoding="ascii")
        def load(path):
            return dict(command="effect_booster_image", path=path, mask=False)
        _, first, second, solid = engine_requests(
            dict(command="start", path=str(directory / "Summary.wsm"), member_levels=[2],
                 effect_booster_playback=True),
            load("spread.jpy1"), load("spread.jpy1"), load("solid.jpy1"))
        assert all("result" in response for response in (first, second, solid)), [response.get("error") for response in (first, second, solid)]
        first_pixels = png_pixels(first)
        assert first_pixels == png_pixels(second), "requesting the same retouch twice must not change it"
        grays = [(306 * r + 601 * g + 117 * b) // 1024 for r, g, b in rgb]
        assert len(first_pixels) == height and len(first_pixels[0]) == width
        for x, (r, g, b, a) in enumerate(first_pixels[0]):
            assert r == g == b and a == 255
            assert r in grays[max(0, x - 6):max(0, x - 2) + 1], (x, r)
        # RGB inversion disables the authored transparent color key except in
        # paintmode=3. Thus the first (black) source pixel must appear white.
        assert png_pixels(solid)[0][0] == (255, 255, 255, 255)
    print("PASS: EffectBooster spread, grayscale, color-key rule and repeated rendering")


if __name__ == "__main__":
    main()