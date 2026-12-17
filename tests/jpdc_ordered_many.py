"""Capture the same JPDC twice with different transient layers and reuse both results."""
from pathlib import Path
import tempfile

from eb_blend import capture_request, stage
from eb_motion import setup
from eb_timeline import ack, overlay_pixels
from effect_booster import png_pixels
from jpdc import snapshot
from jpdc_checkpoint import make_inn
from script_wait import Client


def verify(folder, old):
    folder.mkdir()
    summary = setup(folder)
    if old:
        (folder / "mode.ini").write_text("[Compatibility]\nengine=1.28\n", encoding="ascii")
    (folder / "Same.jpdc").write_text(
        "[jpdc:init]\ncopymode=1\nclip=5,8,1,1\nsavefilename=Memory.bmp\n", encoding="ascii")
    (folder / "Other.jpdc").write_text(
        "[jpdc:init]\ncopymode=2\nclip=5,8,1,1\nsavefilename=Other.bmp\n", encoding="ascii")
    (folder / "effect.jpy1").write_text("""[init]
backwidth=10
backheight=10
[red]
width=1
height=1
color=#ff0000
visible=0
transparent=0
animation=2
animeposition=5,8
wait=10
[first]
filename=Same.jpdc
savecache=1
visible=0
transparent=0
animation=3
animeposition=9,8
wait=20
[green]
width=1
height=1
color=#00ff00
visible=0
transparent=0
animation=1
animeposition=5,8
wait=30
[second]
filename=Same.jpdc
visible=0
transparent=0
animation=3
animeposition=10,8
wait=40
[yellow]
width=1
height=1
color=#ffff00
visible=0
transparent=0
animation=3
animeposition=5,8
wait=45
[other]
filename=Other.jpdc
visible=0
transparent=0
animation=3
animeposition=14,8
wait=50
[reuse-first]
loadcache=1
visible=1
transparent=0
animeposition=15,8
position=1,1
animation=1
wait=-1
""", encoding="ascii")
    inn = folder.parent / f"{folder.name}.json"
    make_inn(inn)
    before = snapshot(folder)
    cfg = dict(inn_path=str(inn), capture_stage=True, effect_booster_playback=True,
               effect_booster_blend_capture=True)
    base = (22,33,44,255)
    red = (255,0,0,255)
    green = (0,255,0,255)
    yellow = (255,255,0,255)
    with Client() as client:
        client.result("start", path=str(summary), member_levels=[2], **cfg)
        capture = client.result("choose", id=0)
        frame = client.result("ack_capture", **capture_request(capture, stage(base)))
        assert frame["effect_booster_wait_ms"] == 10
        frame = ack(client, frame)
        assert frame["effect_booster_wait_ms"] == 20
        if not old:
            assert frame["effect_booster_overlay"]["x"] == 9 and overlay_pixels(frame) == [[red]]
        else:
            assert frame["effect_booster_clear_overlay"]
        frame = ack(client, frame)
        assert frame["effect_booster_wait_ms"] == 30
        frame = ack(client, frame)
        assert frame["effect_booster_wait_ms"] == 40
        assert overlay_pixels(frame)[0][-1] == green
        assert frame["effect_booster_overlay"]["width"] == (1 if old else 6)
        frame = ack(client, frame)
        assert frame["effect_booster_wait_ms"] == 45
        frame = ack(client, frame)
        assert frame["effect_booster_wait_ms"] == 50
        assert overlay_pixels(frame)[0][-1] == yellow
        frame = ack(client, frame)
        assert frame["effect_booster_wait_requires_click"]
        assert frame["effect_booster_overlay"]["width"] == (1 if old else 11)
        assert overlay_pixels(frame)[0][-1] == (green if old else red)
        for path in ("Memory.bmp", "Other.bmp"):
            assert "error" in client.send("effect_booster_image", path=path)
        assert "error" in client.send("suspend")
        final = ack(client, frame, True)
        assert final["message"] == "After" and final["effect_booster_epoch"] == 1
        assert png_pixels(client.send("effect_booster_image", path="Memory.bmp")) == [[base if old else green]]
        assert png_pixels(client.send("effect_booster_image", path="Other.bmp")) == [[yellow]]
        assert client.result("suspend")["phase"] == "suspended"
    with Client() as client:
        restored = client.result("resume", **cfg)
        assert restored["message"] == "After" and not restored.get("effect_booster_frame_id")
        assert png_pixels(client.send("effect_booster_image", path="Same.jpdc")) == [[base if old else green]]
        assert png_pixels(client.send("effect_booster_image", path="Other.bmp")) == [[yellow]]
    assert snapshot(folder) == before


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        verify(root / "modern", False)
        verify(root / "old", True)
    print("Repeated JPDC, transient restoration, exclusive old mode 1, alias atomicity and fresh resume passed.")
