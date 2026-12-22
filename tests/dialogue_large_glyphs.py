"""CLI checks for authored-size glyph bytes, retina metadata, and safe fallback."""
from pathlib import Path
import struct
import sys
import tempfile
from xml.sax.saxutils import escape

from engine_test_client import engine_requests


def bmp(width, height, color=(5, 21, 120)):
    row = bytes(color) * width + bytes((-width * 3) % 4)
    data = row * height
    return (
        struct.pack("<2sIHHI", b"BM", len(data) + 54, 0, 0, 54)
        + struct.pack("<IiiHHIIiiII", 40, width, height, 1, 24, 0, len(data), 0, 0, 0, 0)
        + data
    )


def glyphs(root, text):
    root.mkdir(parents=True, exist_ok=True)
    (root / "Area").mkdir(exist_ok=True)
    summary = root / "Summary.xml"
    summary.write_text(
        '<Summary dataVersion="4"><Property><Name>Images</Name><Author>QA</Author>'
        '<StartAreaId>1</StartAreaId></Property></Summary>',
        encoding="utf8",
    )
    (root / "Area/Area1.xml").write_text(
        '<Area><Property><Id>1</Id><Name>Opening</Name></Property><Events><Event>'
        '<Ignitions><Number>1</Number></Ignitions><Contents><Talk type="Message"><Text>'
        + escape(text)
        + '</Text></Talk></Contents></Event></Events></Area>', encoding="utf8",
    )
    [reply] = engine_requests(dict(command="start", path=str(summary)))
    assert "error" not in reply, reply
    return [
        (s["text"], s.get("glyph_scale"), bytes(s["glyph_image"]))
        for s in reply["result"]["spans"] if "glyph_image" in s
    ]


def main(root, actual):
    (root / "Material").mkdir(parents=True)
    one = bmp(460, 165)
    two = bmp(920, 330)
    (root / "FONT_3.BMP").write_bytes(one)
    (root / "FONT_2.BMP").write_bytes(one)
    (root / "FONT_2.x2.BMP").write_bytes(two)
    (root / "FONT_4@2x.BMP").write_bytes(two)
    # A sidecar in another folder must not shadow a shallower authored base.
    (root / "Material/FONT_3.x2.BMP").write_bytes(two)
    (root / "FONT_5.BMP").write_bytes(one)
    (root / "FONT_5.x2.BMP").write_bytes(bmp(1024, 520))
    assert glyphs(root, "#3 #2 #4 #5") == [
        ("#3", None, one), ("#2", 2, two), ("#4", 2, two),
    ], "2 MiB response cap"
    assert glyphs(root, "#5") == [("#5", None, one)], "invalid scale variant falls back"

    # Large menu art is also used for edge-aligned or layered custom cards. Coordinates
    # must survive WSN decoding, including negatives and the percent-suffixed scale.
    area = root / "Area/Area1.xml"
    for spread in ("Custom", "Auto"):
        area.write_text(f"""<Area><Property><Id>1</Id><Name>Menu</Name></Property>
<MenuCards spreadtype="{spread}"><MenuCard><Property><Name>Edge</Name><Layer>201</Layer>
<Location left="-9" top="28"/><Size scale="128%"/></Property></MenuCard></MenuCards></Area>""",
            encoding="utf8")
        [reply] = engine_requests(dict(command="start", path=str(root / "Summary.xml")))
        [card] = reply["result"]["cards"]
        assert card["layer"] == 201
        if spread == "Custom":
            assert (card["x"], card["y"], card["scale"]) == (-9, 28, 128)
        else:
            assert not ({"x", "y", "scale"} & card.keys())

    # Optional verification using unchanged real assets copied into disposable
    # adapters. The stock test suite does not depend on third-party scenarios.
    for case in actual:
        source = Path(case)
        glyph = source.name.split("_")[1][0]
        scale = 2 if ".x2." in source.name.casefold() or "@2x." in source.name.casefold() else None
        dest = root.parent / ("author-" + glyph)
        dest.mkdir()
        image = source.read_bytes()
        (dest / source.name).write_bytes(image)
        assert glyphs(dest, "#" + glyph) == [("#" + glyph, scale, image)]


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        main(Path(temp) / "fixture", sys.argv[1:])
    print("dialogue large glyphs: ok")
