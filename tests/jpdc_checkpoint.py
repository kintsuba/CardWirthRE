"""Suspend after captures and JPY playback, checking fresh-process virtual pixels."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile

from coupon_roundtrip import compact, field, next_message, next_node, next_text, node, number
from coupon_roundtrip import message, write_classic_area, write_next_area, write_summary
from effect_booster import png_pixels
from engine_test_client import encode_request
from jpdc import fixture, frame, snapshot
from script_wait import Client


def make_inn(path):
    path.write_text(json.dumps({"format":"reiwa-cardwirth-inn","version":7,
        "party":{"members":[{"name":"Verifier","coupons":{},"level":2}],
                 "money":0,"backpack":[]},"adventurers":[]}), encoding="utf8")


def make_fixture(folder, format):
    if format == "WSN":
        summary, material = fixture(folder, False)
        area = folder / "Area" / "Area1.xml"
        source = area.read_text(encoding="utf8")
        test_frame = """
        <Change type="BgImage"><BgImages><BgImage mask="False">
        <ImagePath>material/reuse.jpy1</ImagePath>
        <Location left="0" top="0"/><Size width="4" height="4"/>
        </BgImage></BgImages></Change>
        """
        area.write_text(source.replace("<Get type=\"Money\"", test_frame + "<Get type=\"Money\""), encoding="utf8")
        (material / "reuse.jpy1").write_text(
            "[init]\nfilename=PC1.bmp\nanimation=1\nwait=-1\n", encoding="ascii")
        return summary, "material/screen.jpdc", "material/PC1.bmp", "material/reuse.jpy1"

    is_next = format == "NEXT"
    write_summary(folder, 70000 if is_next else 40000, "JPDC checkpoint")
    (folder / "capture.jpdc").write_text(
        "[jpdc:init]\nclip=0,0,1,1\ncopymode=2\nsavefilename=pc.bmp\n", encoding="ascii")
    (folder / "reuse.jpy1").write_text(
        "[init]\nfilename=pc.bmp\nanimation=1\nwait=-1\n", encoding="ascii")
    coords = number(0) * 2 + number(70001 if is_next else 40001) + number(1)
    def bg(path, continuation):
        if is_next:
            payload = compact(1) + coords + bytes(4) + next_text(path) + bytes(3)
            return next_node(8, children=[continuation], payload=payload)
        payload = number(1) + coords + field(path) + b"\0" + field("") + b"\0"
        return node(8, "", [continuation], payload)
    if is_next:
        change = bg("capture.jpdc", bg("reuse.jpy1", next_message("After capture")))
        write_next_area(folder, next_message("Before capture", change))
    else:
        change = bg("capture.jpdc", bg("reuse.jpy1", message("", "After capture")))
        write_classic_area(folder, message("", "Before capture", [change]))
    return folder / "Summary.wsm", "capture.jpdc", "pc.bmp", "reuse.jpy1"


def read_checkpoint(inn):
    return json.loads(inn.read_bytes())["next_checkpoint"]


def verify(folder, inn, format, old_engine):
    summary, path, alias, reuse = make_fixture(folder, format)
    make_inn(inn)
    unchanged = snapshot(folder)
    config = {"inn_path":str(inn), "capture_stage":True, "effect_booster_playback":True}
    with Client() as client:
        initial = client.result("start", path=str(summary), member_levels=[2], party_size=1, **config)
        assert initial["message"] == "Before capture", initial
        client.result("suspend")
    legacy = inn.read_bytes()
    assert read_checkpoint(inn)["version"] == 2
    assert "captures" not in read_checkpoint(inn)
    with Client() as client:
        assert client.result("resume", **config)["message"] == "Before capture"
        stage = client.result("choose", id=0)
        assert stage["phase"] == "capture_stage" and stage["can_save"] is False, stage
        assert "error" in client.send("save_adventure")
        assert "error" in client.send("suspend")
        assert inn.read_bytes() == legacy
        play = client.result("ack_capture", capture_id=stage["capture_id"],
                width=632, height=420, rgba_b64=frame())
        assert play["phase"] == "effect_booster_playback" and play["can_save"] is False, play
        assert play["effect_booster_wait_requires_click"] is True
        assert "error" in client.send("save_adventure")
        assert "error" in client.send("suspend")
        assert inn.read_bytes() == legacy
        stable = client.result("ack_effect_booster_frame",
                effect_booster_frame_id=play["effect_booster_frame_id"], effect_booster_clicked=True)
        assert stable["message"] == "After capture" and stable["can_save"] is True, stable
        expected = png_pixels(client.send("effect_booster_image", path=path))
        assert png_pixels(client.send("effect_booster_image", path=reuse)) == expected
        client.result("suspend")
    saved = inn.read_bytes()
    checkpoint = read_checkpoint(inn)
    assert checkpoint["version"] == 3 and checkpoint["captures"]["epoch"] == 1
    linked = [image for image in checkpoint["captures"]["images"]
              if alias.lower() in image["paths"]]
    assert len(linked) == 1 and path in linked[0]["paths"]
    assert isinstance(linked[0]["pixels"], str)
    if old_engine:
        reply = subprocess.run([old_engine], input=encode_request(dict(command="resume", **config)),
                encoding="utf8", capture_output=True, timeout=12, check=True)
        assert "unsupported" in json.loads(reply.stdout)["error"], reply.stdout
        assert inn.read_bytes() == saved
    with Client() as client:
        assert "capture_stage capability" in client.send("resume", inn_path=str(inn))["error"]
        error = client.send("resume", inn_path=str(inn), capture_stage=True)["error"]
        assert "effect_booster_playback capability" in error
        assert inn.read_bytes() == saved
        restored = client.result("resume", **config)
        assert restored["message"] == "After capture" and restored["effect_booster_epoch"] == 1, restored
        assert alias.lower() in restored["effect_booster_aliases"]
        assert "effect_booster_frame_id" not in restored and "capture_id" not in restored
        for name in (path, alias, reuse):
            assert png_pixels(client.send("effect_booster_image", path=name)) == expected
        if format == "WSN":
            assert client.result("choose", id=0)["message"] == "After white"
    assert snapshot(folder) == unchanged and inn.read_bytes() == saved

    # A changed recipe or bad virtual name must fail before any inn write.
    recipe = folder / path
    original_recipe = recipe.read_bytes()
    recipe.write_bytes(original_recipe + b"\n; changed source\n")
    with Client() as client:
        assert "sources changed" in client.send("resume", **config)["error"]
    assert inn.read_bytes() == saved
    recipe.write_bytes(original_recipe)
    corrupted = json.loads(saved)
    corrupted["next_checkpoint"]["captures"]["images"][0]["paths"][0] = "../outside.bmp"
    inn.write_text(json.dumps(corrupted), encoding="utf8")
    invalid = inn.read_bytes()
    with Client() as client:
        assert "invalid JPDC checkpoint virtual path" in client.send("resume", **config)["error"]
    assert inn.read_bytes() == invalid and snapshot(folder) == unchanged
    print(f"{format}: live capture → JPY → decision → fresh-process pixel restore")



def verify_wsn_battle(folder, inn):
    from suspend_area import wsn_battle_fixture

    resources = folder.parent / "battle-resources"
    wsn_battle_fixture(resources)
    summary, path, alias, reuse = make_fixture(folder, "WSN")
    import shutil
    for kind in ("Battle", "CastCard"):
        shutil.copytree(resources / kind, folder / kind)
    area = folder / "Area" / "Area1.xml"
    data = area.read_text(encoding="utf8").replace(
        "<Text>After capture</Text></Talk>",
        "<Text>After capture</Text></Talk><Start type=\"Battle\" id=\"1\"/>")
    area.write_text(data, encoding="utf8")
    make_inn(inn)
    config = dict(inn_path=str(inn), capture_stage=True, effect_booster_playback=True)
    with Client() as client:
        client.result("start", path=str(summary), **config)
        stage = client.result("choose", id=0)
        play = client.result("ack_capture", capture_id=stage["capture_id"],
                             width=632, height=420, rgba_b64=frame())
        normal = client.result("ack_effect_booster_frame",
                               effect_booster_frame_id=play["effect_booster_frame_id"],
                               effect_booster_clicked=True)
        assert normal["message"] == "After capture"
        opening = client.result("choose", id=0)
        assert opening["message"] == "Battle opening" and opening["can_save"]
        ready = client.result("choose", id=0)
        assert ready["phase"] == "battle" and ready["can_save"]
        order = client.result("set_battle_action", member_slot=0, hand_index=0)
        assert order["can_save"]
        expected = png_pixels(client.send("effect_booster_image", path=path))
        client.result("suspend")
    with Client() as client:
        restored = client.result("resume", **config)
        assert restored["phase"] == "battle" and restored["can_save"]
        for name in ("battle", "battle_hands", "battle_round", "battle_orders"):
            assert restored[name] == order[name]
        for name in (alias, reuse):
            assert png_pixels(client.send("effect_booster_image", path=name)) == expected
    print("WSN: battle round / queued hand + virtual pixels survive fresh resume")

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--old-engine", type=Path, help="Optional pre-v3 engine used to test safe rejection")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="reiwa-jpdc-save-") as temp:
        root = Path(temp)
        for format in ("WSN", "Classic", "NEXT"):
            verify(root / format, root / f"{format}.json", format, args.old_engine)
        verify_wsn_battle(root / "WSN-Battle", root / "WSN-Battle.json")
