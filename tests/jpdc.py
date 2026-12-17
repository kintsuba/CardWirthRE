"""Exercise JPDC stage capture over JSONL without desktop pixels or file output."""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import struct
import tempfile

from effect_booster import png_pixels
from script_wait import Client


def fixture(folder, old_mode):
    folder.mkdir(parents=True)
    (folder / "Area").mkdir()
    (folder / "material").mkdir()
    if old_mode:
        (folder / "mode.ini").write_text("[Compatibility]\nengine=1.28\n", encoding="ascii")
    (folder / "Summary.xml").write_text("""<Summary dataVersion="4"><Property>
    <Name>JPDC stage test</Name><Author>Verifier</Author><StartAreaId>1</StartAreaId>
    </Property></Summary>""", encoding="utf8")
    colors = """<BgImages><ColorCell><BlendMode>Normal</BlendMode>
    <Color r="0" g="0" b="255" a="255"/><Location left="0" top="0"/>
    <Size width="632" height="420"/></ColorCell></BgImages>"""
    def background(paths):
        return "<BgImages>" + "".join(f'''<BgImage mask="False"><ImagePath>{path}</ImagePath>
        <Location left="0" top="0"/><Size width="4" height="4"/></BgImage>'''
        for path in paths) + "</BgImages>"
    contents = f"""
    <Change type="BgImage">{colors}</Change>
    <Talk type="Message"><Text>Before capture</Text></Talk>
    <Change type="BgImage">{background(["material/screen.jpdc", "material/origin.jpdc"])}</Change>
    <Get type="Money" value="7"/>
    <Talk type="Message"><Text>After capture</Text></Talk>
    <Change type="BgImage">{background(["material/white.jpdc"])}</Change>
    <Talk type="Message"><Text>After white</Text></Talk>"""
    (folder / "Area/Area1.xml").write_text(f"""<Area><Property><Id>1</Id><Name>Stage</Name></Property><Events><Event>
    <Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>{contents}</ContentsLine></Contents>
    </Event></Events></Area>""", encoding="utf8")
    material = folder / "material"
    recipes = {
        "screen.jpdc": "[jpdc:init]\nclip=630,418,4,4\ncopymode=1\nsavefilename=PC1.bmp\n",
        "origin.jpdc": "[jpdc:init]\nclip=-100,-300,2,1\ncopymode=1\nsavefilename=origin.bmp\n",
        "white.jpdc": "[jpdc:init]\nclip=900,900,2,1\ncopymode=3\n",
        "reuse.jpy1": "[init]\nfilename=PC1.bmp\n",
    }
    for name, recipe in recipes.items():
        (material / name).write_text(recipe, encoding="ascii")
    # Packaged placeholder is deliberately different from the captured colors.
    bmp = struct.pack("<2sIHHI", b"BM", 58, 0, 0, 54)
    bmp += struct.pack("<IiiHHIIiiII", 40, 1, 1, 1, 24, 0, 4, 0, 0, 0, 0)
    (material / "PC1.bmp").write_bytes(bmp + b"\0\0\xff\0")
    return folder / "Summary.xml", material


def snapshot(folder):
    return {f.relative_to(folder).as_posix(): hashlib.sha256(f.read_bytes()).hexdigest()
            for f in folder.rglob("*") if f.is_file()}


def frame():
    rgba = bytearray(bytes([0, 0, 255, 255]) * (632 * 420))
    rgba[:4] = bytes([251, 80, 17, 255])
    rgba[-4:] = bytes([0, 247, 0, 255])
    return base64.b64encode(rgba).decode("ascii")


def run_fixture(folder, old):
    summary, _ = fixture(folder, old)
    inn = folder / "Inn.json"
    inn.write_text(json.dumps({"format":"reiwa-cardwirth-inn","version":7,"name":"Capture Inn",
        "party":{"members":[{"name":"Verifier","coupons":{},"level":2}],"money":0,"backpack":[]},
        "adventurers":[],"gossips":[],"completion_stamps":[],"last_adventurer_id":0}), encoding="utf8")
    before = snapshot(folder)
    payload = frame()
    with Client() as client:
        request = dict(path=str(summary), inn_path=str(inn), capture_stage=True, member_levels=[2])
        initial = client.result("start", **request)
        assert initial["message"] == "Before capture" and initial.get("can_save") is True, initial
        capture = client.result("choose", id=0)
        assert capture["phase"] == "capture_stage" and capture["can_save"] is False, capture
        assert capture["capture_paths"] == ["material/screen.jpdc", "material/origin.jpdc"]
        assert capture["capture_mode"] == (1 if old else 2)
        assert capture["background_layers"][-1]["rgba"] == [0, 0, 255, 255]
        id = capture["capture_id"]
        ack = dict(width=632, height=420, rgba_b64=payload)
        for kwargs in [dict(ack, capture_id=id+1), dict(ack, capture_id=id, width=1920),
                       dict(ack, capture_id=id, rgba_b64="file:///not-a-stage.png")]:
            assert "error" in client.send("ack_capture", **kwargs)
        assert "error" in client.send("choose", id=0)
        assert "error" in client.send("effect_booster_image", path="material/screen.jpdc")
        assert "error" in client.send("suspend")
        after = client.result("ack_capture", capture_id=id, **ack)
        assert after["message"] == "After capture" and after["money"] == 7
        assert after["effect_booster_aliases"] == ["material/origin.bmp", "material/pc1.bmp"]
        assert after["effect_booster_epoch"] == 1 and after.get("can_save", False) is False
        assert "error" in client.send("suspend") and "error" in client.send("save_adventure")
        assert "error" in client.send("ack_capture", capture_id=id, **ack)
        blue, green, white = (0, 0, 255, 255), (0, 247, 0, 255), (255, 255, 255, 255)
        expected = [[blue, blue, white, white], [blue, green, white, white], [white] * 4, [white] * 4]
        for path in ["material/screen.jpdc", "material/PC1.bmp", "material/reuse.jpy1"]:
            image = client.send("effect_booster_image", path=path)
            assert png_pixels(image) == expected
        assert png_pixels(client.send("effect_booster_image", path="material/origin.jpdc")) == [
            [(251, 80, 17, 255), blue]]
        white_done = client.result("choose", id=0)
        assert white_done["message"] == "After white" and white_done["effect_booster_epoch"] == 2
        assert png_pixels(client.send("effect_booster_image", path="material/white.jpdc")) == [[white, white]]
        assert snapshot(folder) == before, "capture wrote or altered a scenario file"
        client.result("start", **request)
        assert "error" in client.send("effect_booster_image", path="material/PC1.bmp")
        client.result("start", path=str(summary), member_levels=[2])
        assert client.result("choose", id=0)["message"] == "After capture", "legacy client paused for capture"
    assert snapshot(folder) == before


def nested_mode(folder, init):
    summary, material = fixture(folder, False)
    area = folder / "Area/Area1.xml"
    data = area.read_text(encoding="utf8").replace("material/screen.jpdc", "material/nested.jpy1").replace(
        "material/origin.jpdc", "material/nested.jpy1")
    area.write_text(data, encoding="utf8")
    (material / "nested.jpy1").write_text(
        "[init]\nfilename=nested.jpdc\n" if init else
        "[init]\nbackwidth=1\nbackheight=1\n[tile]\nfilename=nested.jpdc\ntransparent=0\n",
        encoding="ascii")
    (material / "nested.jpdc").write_text("[jpdc:init]\nclip=0,0,1,1\ncopymode=0\n", encoding="ascii")
    with Client() as client:
        client.result("start", path=str(summary), capture_stage=True)
        capture = client.result("choose", id=0)
        assert capture["capture_mode"] == (2 if init else 1), capture
        assert capture["capture_paths"] == ["material/nested.jpdc"], capture
        client.result("ack_capture", capture_id=capture["capture_id"], width=632, height=420, rgba_b64=frame())
        assert png_pixels(client.send("effect_booster_image", path="material/nested.jpy1")) == [[(251,80,17,255)]]


def binary_capture(folder, is_next):
    from coupon_roundtrip import compact, field, next_message, next_node, next_text, node, number
    from coupon_roundtrip import message, write_classic_area, write_next_area, write_summary
    write_summary(folder, 70000 if is_next else 40000, "JPDC capture")
    (folder / "capture.jpdc").write_text("[jpdc:init]\nclip=0,0,1,1\n", encoding="ascii")
    coords = number(0) * 2 + number(70001 if is_next else 40001) + number(1)
    if is_next:
        payload = compact(1) + coords + bytes(4) + next_text("capture.jpdc") + bytes(3)
        switch = next_node(8, children=[next_message("After")], payload=payload)
        write_next_area(folder, next_message("Before", switch))
    else:
        payload = number(1) + coords + field("capture.jpdc") + b"\0" + field("") + b"\0"
        switch = node(8, "", [message("", "After")], payload)
        write_classic_area(folder, message("", "Before", [switch]))
    with Client() as client:
        client.result("start", path=str(folder / "Summary.wsm"), capture_stage=True, member_levels=[2], party_size=1)
        capture = client.result("choose", id=0)
        assert capture["phase"] == "capture_stage" and capture["capture_mode"] == 2, capture
        assert capture["capture_paths"] == ["capture.jpdc"]
        result = client.result("ack_capture", capture_id=capture["capture_id"], width=632, height=420, rgba_b64=frame())
        assert result["message"] == "After" and result["effect_booster_epoch"] == 1
        assert png_pixels(client.send("effect_booster_image", path="capture.jpdc")) == [[(251,80,17,255)]]


def real_fixture(summary):
    before = snapshot(summary.parent)
    with Client() as client:
        intro = client.result("start", path=str(summary), capture_stage=True, member_levels=[2,2,2,2,2,2])
        assert intro["phase"] == "message", intro
        capture = client.result("choose", id=0)
        assert capture["phase"] == "capture_stage" and len(capture["capture_paths"]) == 6, capture
        ack = client.result("ack_capture", capture_id=capture["capture_id"], width=632, height=420, rgba_b64=frame())
        assert ack["effect_booster_epoch"] == 1, ack
        for slot in range(1,7):
            response = client.send("effect_booster_image", path=f"Material/Material/PC{slot}.bmp")
            pixels = png_pixels(response)
            assert len(pixels) == 94 and len(pixels[0]) == 74
            assert pixels[0][0] == ((251, 80, 17, 255) if slot == 1 else (0, 0, 255, 255))
        downstream = client.send("effect_booster_image", path="Material/Material/1-2\u968e\u8abf\u5316\u3057\u3066\u8868\u793a.jpy1")
        assert "unsupported static EffectBooster option: animation" in downstream.get("error", ""), downstream
    assert snapshot(summary.parent) == before, "real scenario files were altered"
    print("Real scenario: six 74x94 stage crops in the opening, all virtual aliases, original archive intact.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--real-summary", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        for old in [False, True]:
            run_fixture(Path(tmp) / str(old), old)
            nested_mode(Path(tmp) / f"nested-{old}", old)
            binary_capture(Path(tmp) / f"binary-{old}", old)
    if args.real_summary:
        real_fixture(args.real_summary)
    print("JPDC capture ordering, copy modes, clipping, memory aliases, and non-writing verified.")
