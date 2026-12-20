"""Exercise direct and nested JPTX without bundling anyone's scenario assets."""
import argparse
import os
from pathlib import Path
import struct
import tempfile
import zlib

from engine_test_client import engine_requests


JPTX = """[jptx:init]
backwidth=80
backheight=22
backcolor=$000000
fontpixels=16
fontface=ＭＳ ゴシック
fontcolor=$FFFFFF
[jptx:begin]
<b>地図の入口</b>
[jptx:end]
"""

SUMMARY = """<Summary dataVersion="2"><Property>
<Name>JPTX smoke</Name><Author>Tests</Author><Level min="1" max="3"/>
<StartAreaId>1</StartAreaId></Property></Summary>"""

AREA = """<Area><Property><Id>1</Id><Name>JPTX smoke</Name></Property>
<BgImages>
<BgImage mask="True"><ImagePath>back/label.jptx</ImagePath>
<Location left="5" top="6"/><Size width="80" height="22"/></BgImage>
<BgImage mask="False"><ImagePath>back/frame.jpy1</ImagePath>
<Location left="90" top="25"/><Size width="88" height="29"/></BgImage>
</BgImages><Events><Event><Ignitions><Number>1</Number></Ignitions>
<Contents><Talk type="Message"><Text>JPTX smoke</Text></Talk></Contents>
</Event></Events></Area>"""

JPY1 = """[init]
backwidth=88
backheight=29
backcolor=$276513
[label]
filename=label.jptx
position=4,3
transparent=1
"""


def decode_png(reply):
    result = reply["result"]
    png = bytes(result["png"])
    assert png.startswith(b"\x89PNG\r\n\x1a\n"), reply
    pos = 8
    idat = bytearray()
    while pos < len(png):
        length, chunk_type = struct.unpack_from(">I4s", png, pos)
        pos += 8
        if chunk_type == b"IHDR":
            width, height, depth, mode, *_ = struct.unpack_from(">IIBBBBB", png, pos)
            assert (depth, mode) == (8, 6), (depth, mode)
        elif chunk_type == b"IDAT":
            idat.extend(png[pos:pos + length])
        pos += length + 4
    assert (width, height) == (result["width"], result["height"])
    rows = zlib.decompress(idat)
    stride = width * 4 + 1
    assert len(rows) == height * stride and all(rows[i] == 0 for i in range(0, len(rows), stride))
    pixels = b"".join(rows[i + 1:i + stride] for i in range(0, len(rows), stride))
    return width, height, [tuple(pixels[i:i + 4]) for i in range(0, len(pixels), 4)]


def check_fixture(folder):
    (folder / "Area").mkdir()
    (folder / "back").mkdir()
    (folder / "Summary.xml").write_text(SUMMARY, encoding="utf-8")
    (folder / "Area" / "01.xml").write_text(AREA, encoding="utf-8")
    (folder / "back" / "label.jptx").write_bytes(JPTX.encode("cp932"))
    (folder / "back" / "frame.jpy1").write_text(JPY1, encoding="ascii")
    start, direct, nested = engine_requests(
        dict(command="start", path=str(folder / "Summary.xml")),
        dict(command="effect_booster_image", path="back/label.jptx", mask=True),
        dict(command="effect_booster_image", path="back/frame.jpy1", mask=False),
    )
    layer_paths = str(start["result"]["background_layers"])
    assert "back/label.jptx" in layer_paths and "back/frame.jpy1" in layer_paths, start
    width, height, text = decode_png(direct)
    assert (width, height) == (80, 22)
    assert text[-1][3] == 0 and (255, 255, 255, 255) in text
    width, height, composed = decode_png(nested)
    assert (width, height) == (88, 29)
    assert composed[0] == (39, 101, 19, 255)
    for y in range(22):
        for x in range(80):
            original = text[y * 80 + x]
            expected = original if original[3] == 255 else (39, 101, 19, 255)
            assert composed[(y + 3) * 88 + x + 4] == expected, (x, y, original)


def check_real_map(summary):
    start, *_, area, map_label = engine_requests(
        dict(command="start", path=str(summary)),
        *([dict(command="choose", id=0)] * 14),
        dict(command="click", id=3),  # 練習用の館
        dict(command="choose", id=0),  # 挑戦する
        dict(command="effect_booster_image", path="back/j_迷宮名_0.jptx", mask=True),
    )
    assert start["result"]["scenario_format"] == "Classic", start
    assert area["result"]["phase"] == "area", area
    assert any(layer.get("image_path", "").replace("\\", "/") == "back/j_迷宮名_0.jptx"
               for layer in area["result"]["background_layers"]), area
    width, height, pixels = decode_png(map_label)
    assert (width, height) == (80, 16)
    glyphs = [
        tuple(pixels[y * width + x][3] for y in range(height) for x in range(cell * 16, cell * 16 + 16))
        for cell in range(5)
    ]
    assert all(any(cell) for cell in glyphs) and len(set(glyphs)) == 5


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--real-map-summary", type=Path, help="Optional local Classic Summary.wsm")
    args = parser.parse_args()
    if os.name != "nt":
        print("SKIP: the JPTX rasterizer is Windows-specific")
    else:
        with tempfile.TemporaryDirectory(prefix="reiwa-jptx-") as root:
            check_fixture(Path(root))
        if args.real_map_summary:
            check_real_map(args.real_map_summary)
        print("PASS: EffectBooster direct and nested JPTX")