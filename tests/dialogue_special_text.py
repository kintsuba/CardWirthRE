"""Expansion and glyph presentation across engine formats, without scenario assets."""
import os
import struct
import tempfile
import zlib
from pathlib import Path
from xml.sax.saxutils import escape

from coupon_roundtrip import write_summary, write_next_area, write_classic_area, next_message
from dialogue import message
from engine_test_client import engine_requests


def bmp():
    return struct.pack("<2sIHHI", b"BM", 70, 0, 0, 54) + struct.pack(
        "<IiiHHIIiiII", 40, 2, 2, 1, 24, 0, 16, 0, 0, 0, 0
    ) + bytes.fromhex("ff00ff0000ff000000ff00ff00ff0000")


def start(path, **kwargs):
    [reply] = engine_requests(dict(command="start", path=str(path), inn_name="A&R宿", **kwargs))
    assert "error" not in reply, reply
    view = reply["result"]
    assert "_dialogue_source" not in view, view
    return view


def joined(view):
    return "".join(s["text"] for s in view["spans"])


def check_classic(folder):
    write_summary(folder, 40000, "会話")
    write_classic_area(folder, message("", "&L灰色&D暗灰&W通常#2",
        [message("#Yへ行く &B", "OK"), message("別案", "No")]))
    (folder / "FONT_2.BMP").write_bytes(bmp())
    summary = folder / "Summary.wsm"
    view = start(summary)
    assert [s["color"] for s in view["spans"]][:3] == ["light_gray", "dark_gray", "white"], view
    assert view["choices"][0]["label"] == "A&R宿へ行く &B", view
    assert view["spans"][-1] == dict(color="white", text="#2", glyph_image=list(bmp())), view
    (folder / "mode.ini").write_text("[Compatibility]\nengine=1.28\n")
    old = start(summary)
    assert old["spans"][0] == dict(color="white", text="灰色暗灰通常"), old
    assert old["choices"][0]["label"] == "#Yへ行く &B", old


def check_next(folder):
    write_summary(folder, 70000, "会話")
    (folder / "font_2.bmp").write_bytes(bmp())
    write_next_area(folder, next_message("#Fおしまい#F #2 #R #T",
        next_message("OK", name="宿：#Y"), next_message("No", name="別案")))
    view = start(folder / "Summary.wsm", party_size=1, member_names=["甲"])
    assert "#F" not in joined(view) and joined(view).endswith("甲一行"), view
    assert any(s.get("glyph_image") == list(bmp()) for s in view["spans"]), view
    assert view["choices"][0]["label"] == "宿：A&R宿", view
    write_next_area(folder, next_message("#2" * 80))
    limited = start(folder / "Summary.wsm", party_size=1)
    assert sum("glyph_image" in s for s in limited["spans"]) == 32, limited
    assert joined(limited) == "#2" * 80


def check_wsn(folder):
    (folder / "Area").mkdir(parents=True)
    summary = folder / "Summary.xml"
    summary.write_text('''<Summary dataVersion="4"><Property><Name>Py</Name><Author>Verifier</Author><StartAreaId>1</StartAreaId></Property>
    <Steps><Step default="0" spchars="False"><Name>値</Name><Value>A&amp;B</Value></Step>
    <Step default="0" spchars="True"><Name>色</Name><Value>&amp;R赤</Value></Step>
    <Step default="0" spchars="True"><Name>一段</Name><Value>$値$</Value></Step>
    <Step default="0" spchars="True"><Name>二段</Name><Value>$一段$</Value></Step></Steps>
    <Flags><Flag default="True" spchars="False"><Name>旗</Name><True>&amp;R文字</True><False>未設定</False></Flag></Flags></Summary>''', encoding="utf8")
    line = "固定:$値$|旗:%旗%|一段:$一段$|二段:$二段$|有効:$色$|&W宿:#Y|絵:#2"
    (folder / "font_2.bmp").write_bytes(bmp())
    (folder / "Area/Area1.xml").write_text(f'''<Area><Property><Id>1</Id><Name>Start</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
    <Talk type="Message"><Text>{escape(line)}</Text><Contents><Talk type="Message" name="宿：#Y／$値$"><Text>Done</Text></Talk><Talk type="Message" name="other"><Text>Other</Text></Talk></Contents></Talk>
    </Contents></Event></Events></Area>''', encoding="utf8")
    view = start(summary)
    assert view["spans"] == [
        dict(color="white", text="固定:A&B|旗:&R文字|一段:A&B|二段:$値$|有効:"),
        dict(color="red", text="赤|"),
        dict(color="white", text="宿:A&R宿|絵:"),
        dict(color="white", text="#2", glyph_image=list(bmp())),
    ], view
    assert view["choices"][0]["label"] == "宿：A&R宿／A&B", view


def check_name_collisions(folder):
    write_summary(folder, 70000, "同じ記号の画像と名前")
    write_next_area(folder, next_message("本文：#Y", next_message("次：#y", name="選択肢：#Y")))
    (folder / "FoNt_Y.BMP").write_bytes(bmp())
    summary = folder / "Summary.wsm"
    view = start(summary, party_size=1)
    assert view["spans"] == [
        dict(color="white", text="本文："),
        dict(color="white", text="#Y", glyph_image=list(bmp())),
    ], view
    assert view["choices"][0]["label"] == "選択肢：A&R宿", view
    # Index invalidation at a new start in the same engine, with identical path.
    from engine_test_client import ENGINE, encode_request
    import json, subprocess
    with subprocess.Popen([ENGINE], stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8") as engine:
        request = dict(command="start", path=str(summary), party_size=1, inn_name="宿名")
        def begin():
            engine.stdin.write(encode_request(request))
            engine.stdin.flush()
            return json.loads(engine.stdout.readline())["result"]
        assert begin()["spans"][-1]["glyph_image"] == list(bmp())
        (folder / "FoNt_Y.BMP").unlink()
        assert joined(begin()) == "本文：宿名"
        engine.stdin.close()


def png():
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return bytes.fromhex("89504e470d0a1a0a") + chunk(
        b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 6, 0, 0, 0)
    ) + chunk(b"IDAT", zlib.compress(bytes([0, 19, 216, 28, 255]))) + chunk(b"IEND", b"")


def check_local_stock(folder):
    write_summary(folder, 70000, "共有画像文字")
    write_next_area(folder, next_message("#Fおしまい#f"))
    summary = folder / "Summary.wsm"
    local = folder.parent / "ClassicFont"
    local.mkdir()
    glyph = local / "FLY.bmp"
    glyph.write_bytes(bmp())
    # Supplying a shared image never overrides a scenario-authored custom glyph.
    scenario_bmp = bmp()[:-1] + bytes([17])
    override = folder / "font_f.bmp"
    os.environ["CARDWIRTH_CLASSIC_FONT"] = str(local)
    try:
        view = start(summary, party_size=1)
        assert [s["glyph_image"] for s in view["spans"] if "glyph_image" in s] == [list(bmp())]*2
        override.write_bytes(scenario_bmp)
        view = start(summary, party_size=1)
        assert [s["glyph_image"] for s in view["spans"] if "glyph_image" in s] == [list(scenario_bmp)]*2
        override.write_bytes(b"invalid")
        assert start(summary, party_size=1)["spans"][0]["glyph_image"] == list(bmp())
        (local / "FLY.png").write_bytes(png())
        assert start(summary, party_size=1)["spans"][0]["glyph_image"] == list(png())
        (local / "FLY.png").write_bytes(b"invalid")
        glyph.write_bytes(b"invalid")
        view = start(summary, party_size=1)
        assert joined(view) == "🪽おしまい🪽" and not any("glyph_image" in s for s in view["spans"]), view
    finally:
        os.environ.pop("CARDWIRTH_CLASSIC_FONT", None)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        check_classic(root / "Classic")
        check_next(root / "NEXT")
        check_wsn(root / "WSN")
        check_local_stock(root / "Shared")
        check_name_collisions(root / "Collision")
    print("Special text checks passed (Classic, NEXT and WSN).")
