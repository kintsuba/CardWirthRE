"""Exercise current-stage JPY1 raster blending and ordered sound over JSONL."""
import argparse
import base64
from pathlib import Path
import shutil
import tempfile

from eb_motion import data_cue, setup, waveform
from eb_timeline import ack, overlay_pixels
from jpdc import snapshot
from script_wait import Client

W, H = 632, 420


def stage(pixel):
    return base64.b64encode(bytes(pixel) * W * H).decode()


def capture_request(view, pixels, **overrides):
    data = dict(capture_id=view["capture_id"], width=W, height=H, rgba_b64=pixels)
    return dict(data, **overrides)


def verify(folder):
    source = setup(folder)
    (folder / "sound.wav").write_bytes(waveform())
    (folder / "effect.jpy1").write_text("""[init]
backwidth=10
backheight=10
[base]
width=1
height=1
color=#c03050
transparent=0
animation=1
animeposition=5,8
wait=10
[darken]
width=2
height=1
color=#80a020
transparent=0
visible=0
paintmode=1
animation=3
animeposition=5,8
wait=20
[sound]
fileName=sound.wav
[add]
width=3
height=1
color=#906030
transparent=0
visible=0
paintmode=2
animation=2
animeposition=5,8
animeclip=5,8,2,1
wait=30
[restore]
width=1
height=1
color=#010203
transparent=0
animation=3
animeposition=12,10
wait=40
""", encoding="ascii")
    before = snapshot(folder)
    config = dict(path=str(source), member_levels=[2], effect_booster_playback=True)
    with Client() as c:
        c.result("start", **config)
        assert "unsupported EffectBooster timeline" in c.send("choose", id=0)["error"]
    with Client() as c:
        c.result("start", **dict(config, effect_booster_playback=False), effect_booster_blend_capture=True)
        assert c.result("choose", id=0)["message"] == "After"
    with Client() as c:
        c.result("start", **config, effect_booster_blend_capture=True)
        capture = c.result("choose", id=0)
        assert capture["phase"] == "capture_stage" and capture["capture_mode"] == 1
        assert capture["capture_kind"] == "effect_booster_backdrop" and capture["capture_paths"] == []
        assert not capture["can_save"] and capture["effect_booster_clear_overlay"]
        assert capture["money"] == 5
        assert "error" in c.send("save_adventure")
        pixels = stage((160, 96, 112, 255))
        for bad in (capture_request(capture, pixels, capture_id=capture["capture_id"] + 1),
                    capture_request(capture, pixels, width=631),
                    capture_request(capture, stage((160, 96, 112, 128)))):
            assert "error" in c.send("ack_capture", **bad)
        frame = c.result("ack_capture", **capture_request(capture, pixels))
        assert "error" in c.send("ack_capture", **capture_request(capture, pixels))
        assert "capture_kind" not in frame and "effect_booster_epoch" not in frame
        assert frame["effect_booster_wait_ms"] == 10
        assert frame["effect_booster_backdrop"] is True
        assert overlay_pixels(frame) == [[(192, 48, 80, 255)]]
        dark = ack(c, frame)
        assert dark["effect_booster_backdrop"] is True
        assert dark["effect_booster_wait_ms"] == 20
        assert overlay_pixels(dark) == [[(128, 48, 32, 255), (128, 96, 32, 255)]]
        wav = ack(c, dark)
        assert wav["effect_booster_backdrop"] is True
        assert data_cue(wav) == waveform() and "effect_booster_overlay" not in wav
        assert "error" in c.send("ack_effect_booster_frame", effect_booster_frame_id=dark["effect_booster_frame_id"])
        add = ack(c, wav)
        assert add["effect_booster_backdrop"] is True
        assert add["effect_booster_wait_ms"] == 30
        assert overlay_pixels(add) == [[(255, 144, 128, 255), (255, 192, 160, 255)]]
        restore = ack(c, add)
        assert restore["effect_booster_backdrop"] is True
        pixels = overlay_pixels(restore)
        assert pixels[0][0] == (192, 48, 80, 255) and pixels[0][1] == (0, 0, 0, 0)
        assert pixels[-1][-1] == (1, 2, 3, 255)
        final = ack(c, restore)
        assert final["message"] == "After" and final["money"] == 12
        assert final["effect_booster_clear_overlay"]
        assert "effect_booster_backdrop" not in final
        assert "error" in c.send("ack_effect_booster_frame", effect_booster_frame_id=wav["effect_booster_frame_id"])
    assert snapshot(folder) == before


def authored_thunder(root, thunder):
    before = snapshot(thunder)
    summary = setup(root, "thunder.jpy1")
    for file in thunder.iterdir():
        if file.suffix.lower() in {".jpy1", ".jpg", ".wav"}:
            shutil.copyfile(file, root / file.name)
    sound = (root / "thunder.wav").read_bytes()
    with Client() as c:
        c.result("start", path=str(summary), member_levels=[2], effect_booster_playback=True,
                 effect_booster_blend_capture=True)
        capture = c.result("choose", id=0)
        frame = c.result("ack_capture", **capture_request(capture, stage((160, 96, 112, 255))))
        images = 0
        cues = []
        while frame.get("phase") == "effect_booster_playback":
            assert frame["effect_booster_backdrop"] is True
            if "effect_booster_sound" in frame:
                assert data_cue(frame) == sound and frame["effect_booster_wait_ms"] == 0
                cues.append(images)
            else:
                assert frame["effect_booster_wait_ms"] == 33
                assert frame.get("effect_booster_overlay", {}).get("width", 0) > 0
                images += 1
            frame = ack(c, frame)
        assert images == 15 and cues == [2, 6, 9, 11, 13] and frame["message"] == "After"
    assert snapshot(thunder) == before
    print("Authored Thunder asset: 15 MIN frames and original WAV after frames 2, 6, 9, 11, 13.")


def verify_binary(folder, is_next):
    from coupon_roundtrip import compact, field, message, next_message, next_node, next_text
    from coupon_roundtrip import node, number, write_classic_area, write_next_area, write_summary

    write_summary(folder, 70000 if is_next else 40000, "Captured stage blend")
    (folder / "blend.jpy1").write_text("""[init]
backwidth=1
backheight=1
[darken]
width=1
height=1
color=#308020
transparent=0
visible=0
paintmode=1
animation=3
animeposition=5,8
wait=10
""", encoding="ascii")
    coords = number(0) * 2 + number(70001 if is_next else 40001) + number(1)
    if is_next:
        payload = compact(1) + coords + bytes(4) + next_text("blend.jpy1") + bytes(3)
        switch = next_node(8, children=[next_message("After")], payload=payload)
        write_next_area(folder, next_message("Before", switch))
    else:
        payload = number(1) + coords + field("blend.jpy1") + bytes(1) + field("") + bytes(1)
        switch = node(8, "", [message("", "After")], payload)
        write_classic_area(folder, message("", "Before", [switch]))
    with Client() as c:
        opened = c.result("start", path=str(folder / "Summary.wsm"), member_levels=[2], party_size=1,
                          effect_booster_playback=True, effect_booster_blend_capture=True)
        assert opened["message"] == "Before"
        capture = c.result("choose", id=0)
        assert capture["capture_kind"] == "effect_booster_backdrop"
        frame = c.result("ack_capture", **capture_request(capture, stage((128, 64, 96, 255))))
        assert frame["effect_booster_wait_ms"] == 10
        assert overlay_pixels(frame) == [[(48, 64, 32, 255)]]
        assert "capture_kind" not in frame and "capture_id" not in frame
        assert "error" in c.send("ack_capture", **capture_request(capture, stage((1, 1, 1, 255))))
        assert ack(c, frame)["message"] == "After"


def authored_boss(root, source):
    from effect_booster import png_pixels

    boss = "大ボス撃破演出.jpy1"
    before = snapshot(source)
    summary = setup(root, boss)
    for name in (boss, "default.jpdc"):
        shutil.copyfile(source / name, root / name)
    shutil.copytree(source / "thunder", root / "thunder")
    area = root / "Area/Area1.xml"
    scene = area.read_text(encoding="utf8")
    scene = scene.replace("</BgImages>", '<BgImage mask="False"><ImagePath>thunder/thunder.jpy1'
                          '</ImagePath><Location left="0" top="0"/><Size width="632" height="420"/>'
                          '</BgImage></BgImages>')
    area.write_text(scene, encoding="utf8")
    with Client() as c:
        c.result("start", path=str(summary), member_levels=[2], capture_stage=True,
                 effect_booster_playback=True, effect_booster_blend_capture=True)
        capture = c.result("choose", id=0)
        assert capture["capture_kind"] == "effect_booster_backdrop"
        frame = c.result("ack_capture", **capture_request(capture, stage((160,96,112,255))))
        assert "error" in c.send("ack_capture", **capture_request(capture, stage((1,1,1,255))))
        image = png_pixels(c.send("effect_booster_image", path="default.jpdc"))
        assert image[0][0] == (160,96,112,255)
        visuals = 0
        sounds = []
        while frame.get("phase") == "effect_booster_playback":
            assert frame["effect_booster_epoch"] == 1 and frame["effect_booster_backdrop"]
            if "effect_booster_sound" in frame:
                assert data_cue(frame) == (source / "thunder/thunder.wav").read_bytes()
                sounds.append(visuals)
            else:
                assert frame["effect_booster_wait_ms"] == 33
                assert frame.get("effect_booster_overlay", {}).get("width", 0) > 0, visuals
                visuals += 1
            frame = ack(c, frame)
        assert visuals == 19 and sounds == [6,10,13,15,17] and frame["message"] == "After"
        assert "result" in c.send("effect_booster_image", path=boss)
    assert snapshot(source) == before
    print("Authored boss + thunder: initial JPDC snapshot, 19 frames, 5 ordered original WAV cues, final background rerenders.")

    # A wait before capture must not change the canvas or reuse an earlier run.
    bad = (root / boss).read_bytes().replace(b"[1]\r\n", b"[earlier]\r\nanimation=4\r\nwait=1\r\n\r\n[1]\r\n")
    if bad == (root / boss).read_bytes():
        bad = (root / boss).read_bytes().replace(b"[1]\n", b"[earlier]\nanimation=4\nwait=1\n\n[1]\n")
    (root / boss).write_bytes(bad)
    with Client() as c:
        c.result("start", path=str(summary), member_levels=[2], capture_stage=True,
                 effect_booster_playback=True, effect_booster_blend_capture=True)
        waiting = c.result("choose", id=0)
        assert waiting["capture_kind"] == "effect_booster_backdrop"
        frame = c.result("ack_capture", **capture_request(waiting, stage((160,96,112,255))))
        assert frame["effect_booster_wait_ms"] == 1
        while frame.get("phase") == "effect_booster_playback":
            frame = ack(c, frame, True)
        assert frame["message"] == "After"
        assert png_pixels(c.send("effect_booster_image", path="default.jpdc"))[0][0] == (160,96,112,255)


def verify_initial_capture(root):
    summary = setup(root)
    recipe = root / "effect.jpy1"
    authored = (b"[init]\n[first]\nfilename=default.jpdc\nsavecache=1\n"
                b"[second]\nloadcache=1\ntransparent=0\nvisible=0\nanimation=3\nwait=33\nnoise=1\nnoisepoint=30\n")
    (root / "default.jpdc").write_bytes(b"init")
    recipe.write_bytes(authored)
    req = dict(path=str(summary), member_levels=[2], capture_stage=True,
               effect_booster_playback=True, effect_booster_blend_capture=True)
    with Client() as c:
        c.result("start", **req)
        view = c.result("choose", id=0)
        assert view["capture_kind"] == "effect_booster_backdrop"
        view = c.result("ack_capture", **capture_request(view, stage((120,99,65,255))))
        assert view["effect_booster_backdrop"] and view["effect_booster_epoch"] == 1
        # Unlike the first part, this one clears color key. The uniform image
        # then becomes visible and the additive brightness can be measured.
        assert view["effect_booster_wait_ms"] == 33
        assert overlay_pixels(view)[0][0] == (150,129,95,255)
        assert ack(c, view)["message"] == "After"
    recipe.write_bytes(authored.replace(b"[first]", b"[earlier]\nanimation=4\nwait=1\n[first]"))
    with Client() as c:
        c.result("start", **req)
        waiting = c.result("choose", id=0)
        assert waiting["capture_kind"] == "effect_booster_backdrop"
        view = c.result("ack_capture", **capture_request(waiting, stage((120,99,65,255))))
        assert view["effect_booster_wait_ms"] == 1
        view = ack(c, view)
        assert view["effect_booster_wait_ms"] == 33
        assert overlay_pixels(view)[0][0] == (150,129,95,255)
        assert ack(c, view)["message"] == "After"


def verify_classic_redisplay(folder):
    from coupon_roundtrip import field, message, node, number, write_classic_area, write_summary

    write_summary(folder, 40000, "Flagged redisplay")
    summary = folder / "Summary.wsm"
    flag = field("Show")
    summary.write_bytes(summary.read_bytes()[:-20] + number(0) + number(1) + flag
                        + b"\0" + field("On") + field("Off") + bytes(12))
    tail = node(64, "", [message("", "Still visible", [])], b"")
    reveal = node(64, "", [message("", "Revealed", [tail])], b"")
    start = message("", "Before", [node(16, "", [reveal], flag + b"\1")])
    write_classic_area(folder, start)
    def image(name, flag):
        return number(0) * 2 + number(40632) + number(420) + field(name) + b"\0" + field(flag) + b"\0"
    area = folder / "Area1.wid"
    old = number(1) + image("Black.bmp", "")
    assert area.read_bytes().endswith(old)
    area.write_bytes(area.read_bytes()[:-len(old)] + number(2) + image("Black.bmp", "") + image("Reveal.jpy1", "Show"))
    (folder / "default.jpdc").write_bytes(b"init")
    recipe = folder / "Reveal.jpy1"
    text = ("[init]\n[first]\nfilename=default.jpdc\nsavecache=1\n"
            "[second]\nloadcache=1\ntransparent=0\nvisible=1\nanimation=3\nwait=33\nnoise=1\nnoisepoint=30\n")
    req = dict(path=str(summary), member_levels=[2], capture_stage=True,
               effect_booster_playback=True, effect_booster_blend_capture=True)
    for fallback in (False, True):
        recipe.write_text(text + ("[bad]\nfilename=missing.bmp\nanimation=1\n" if fallback else ""), encoding="ascii")
        with Client() as c:
            opened = c.result("start", **req)
            assert opened["message"] == "Before"
            view = c.result("choose", id=0)
            assert view["capture_kind"] == "effect_booster_backdrop"
            assert not any(x.get("image_path") == "Reveal.jpy1" for x in view["background_layers"])
            pixels = stage((120,99,65,255))
            assert "error" in c.send("ack_capture", **capture_request(view, pixels, width=W-1))
            view = c.result("ack_capture", **capture_request(view, pixels))
            if fallback:
                assert "effect_booster_epoch" not in view
            else:
                assert overlay_pixels(view)[0][0] == (150,129,95,255)
                view = ack(c, view)
            assert view["message"] == "Revealed"
            assert any(x.get("image_path") == "Reveal.jpy1" for x in view["background_layers"])
            assert c.result("choose", id=0)["message"] == "Still visible"


def verify_accumulated_capture(folder, explicit):
    from effect_booster import png_pixels
    from jpdc_checkpoint import make_inn
    summary = setup(folder)
    inn = folder.parent / (folder.name + ".json")
    make_inn(inn)
    config = dict(inn_path=str(inn), capture_stage=True, effect_booster_playback=True,
                  effect_booster_blend_capture=True)
    (folder / "Capture.jpdc").write_text(
        "[jpdc:init]\n" + ("copymode=2\n" if explicit else "")
        + "clip=5,8,3,1\nsavefilename=Memory.bmp\n", encoding="ascii")
    (folder / "effect.jpy1").write_text("""[init]
backwidth=10
backheight=10
[red]
width=1
height=1
color=#ff0000
visible=0
transparent=0
animation=1
animeposition=5,8
wait=12
[green]
width=1
height=1
color=#00ff00
visible=0
transparent=0
animation=1
animeposition=6,8
wait=18
[capture]
filename=Capture.jpdc
visible=1
transparent=0
animation=3
animeposition=10,12
wait=-1
[future]
width=1
height=1
color=#ff00ff
visible=0
transparent=0
animation=1
animeposition=7,8
wait=23
""", encoding="ascii")
    before = snapshot(folder)
    expected = [[(255,0,0,255), (0,255,0,255), (22,33,44,255)]]
    with Client() as c:
        c.result("start", path=str(summary), member_levels=[2], **config)
        original = c.result("choose", id=0)
        assert original["capture_kind"] == "effect_booster_backdrop"
        frame = c.result("ack_capture", **capture_request(original, stage((22,33,44,255))))
        assert frame["effect_booster_wait_ms"] == 12 and "effect_booster_epoch" not in frame
        assert "error" in c.send("effect_booster_image", path="Memory.bmp")
        frame = ack(c, frame)
        assert frame["effect_booster_wait_ms"] == 18
        frame = ack(c, frame)
        assert frame["effect_booster_wait_requires_click"]
        pixels = overlay_pixels(frame)
        # Frame transports only changed pixels; the blue third pixel already
        # exists in the retained logical backdrop at its destination.
        assert pixels[-1][-2:] == expected[0][:2]
        assert "error" in c.send("save_adventure")
        assert "error" in c.send("effect_booster_image", path="Memory.bmp")
        frame = ack(c, frame, True)
        assert frame["effect_booster_wait_ms"] == 23
        final = ack(c, frame)
        assert final["message"] == "After" and final["effect_booster_epoch"] == 1
        assert png_pixels(c.send("effect_booster_image", path="Memory.bmp")) == expected
        assert png_pixels(c.send("effect_booster_image", path="Capture.jpdc")) == expected
        assert "error" in c.send("ack_capture", **capture_request(original, stage((0,0,0,255))))
        assert c.result("suspend")["phase"] == "suspended"
    with Client() as c:
        restored = c.result("resume", **config)
        assert restored["message"] == "After" and not restored.get("effect_booster_frame_id")
        assert png_pixels(c.send("effect_booster_image", path="Memory.bmp")) == expected
    assert snapshot(folder) == before


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--thunder-directory", type=Path)
    parser.add_argument("--boss-directory", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        synthetic = root / "synthetic"
        synthetic.mkdir()
        verify(synthetic)
        verify_binary(root / "classic", False)
        verify_binary(root / "next", True)
        initial = root / "initial"
        initial.mkdir()
        verify_initial_capture(initial)
        verify_classic_redisplay(root / "redisplay")
        for explicit in (True, False):
            ordered = root / f"ordered-{explicit}"
            ordered.mkdir()
            verify_accumulated_capture(ordered, explicit)
        if args.thunder_directory:
            authored = root / "thunder"
            authored.mkdir()
            authored_thunder(authored, args.thunder_directory)
        if args.boss_directory:
            boss = root / "boss"
            boss.mkdir()
            authored_boss(boss, args.boss_directory)
    print("EffectBooster MIN/ADD, clipping, restoration, and one-shot captured backdrop passed.")
