"""Nested and subsequent-root JPDC retains exact occurrence pixels across restart."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile

from eb_blend import capture_request, stage
from eb_motion import setup
from eb_timeline import ack
from effect_booster import png_pixels
from engine_test_client import encode_request
from jpdc import snapshot
from jpdc_checkpoint import make_inn
from script_wait import Client


def verify(folder, old_engine):
    folder.mkdir()
    summary = setup(folder, "parent.jpy1")
    area = folder / "Area/Area1.xml"
    source = area.read_text(encoding="utf8")
    area.write_text(source.replace("</BgImages>",
        '<BgImage mask="False"><ImagePath>later.jpy1</ImagePath><Location left="0" top="0"/>'
        '<Size width="1" height="1"/></BgImage></BgImages>'), encoding="utf8")
    (folder / "parent.jpy1").write_text("""[init]
backwidth=4
backheight=1
[red]
width=1
height=1
color=#ff0000
visible=0
transparent=0
animation=2
animeposition=5,8
wait=20
[child]
filename=child.jpy1
transparent=0
position=0,0
""", encoding="ascii")
    (folder / "child.jpy1").write_text("""[init]
backwidth=2
backheight=1
[first]
filename=Capture.jpdc
transparent=0
position=0,0
[green]
width=1
height=1
color=#00ff00
visible=0
transparent=0
animation=3
animeposition=5,8
wait=30
[second]
filename=Capture.jpdc
transparent=0
position=1,0
""", encoding="ascii")
    (folder / "later.jpy1").write_text("""[init]
backwidth=1
backheight=1
[captured]
filename=Later.jpdc
transparent=0
position=0,0
""", encoding="ascii")
    for name in ("Capture", "Later"):
        (folder / f"{name}.jpdc").write_text(
            f"[jpdc:init]\ncopymode=2\nclip=5,8,1,1\nsavefilename={name}.bmp\n",
            encoding="ascii")
    inn = folder.parent / "inn.json"
    make_inn(inn)
    before = snapshot(folder)
    cfg = dict(inn_path=str(inn), capture_stage=True, effect_booster_playback=True,
               effect_booster_blend_capture=True)
    red, green = (255,0,0,255), (0,255,0,255)

    def verify_raster(client):
        parent = png_pixels(client.send("effect_booster_image", path="parent.jpy1"))
        assert parent[0][:2] == [red, green], parent
        assert png_pixels(client.send("effect_booster_image", path="later.jpy1")) == [[green]]
        assert png_pixels(client.send("effect_booster_image", path="Capture.bmp")) == [[green]]
        assert png_pixels(client.send("effect_booster_image", path="Later.bmp")) == [[green]]

    with Client() as client:
        client.result("start", path=str(summary), member_levels=[2], **cfg)
        first = client.result("choose", id=0)
        assert first["capture_kind"] == "effect_booster_backdrop"
        frame = client.result("ack_capture", **capture_request(first, stage((22,33,44,255))))
        assert frame["effect_booster_wait_ms"] == 20
        frame = ack(client, frame)
        assert frame["effect_booster_wait_ms"] == 30
        final = ack(client, frame)
        assert final["message"] == "After" and final["effect_booster_epoch"] == 1
        assert sorted(final["effect_booster_aliases"]) == ["capture.bmp", "later.bmp"]
        verify_raster(client)
        assert client.result("suspend")["phase"] == "suspended"
    saved = inn.read_bytes()
    assert json.loads(saved)["next_checkpoint"]["version"] == 4
    if old_engine:
        result = subprocess.run([str(old_engine)], check=True, capture_output=True, encoding="utf8",
                                input=encode_request(dict(command="resume", **cfg)))
        assert "error" in json.loads(result.stdout) and inn.read_bytes() == saved
    with Client() as client:
        result = client.result("resume", **cfg)
        assert result["message"] == "After" and not result.get("effect_booster_frame_id")
        verify_raster(client)
    assert snapshot(folder) == before


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--old-engine", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        verify(Path(temp) / "nested", args.old_engine)
    print("Nested and later-root captures retain each occurrence's exact pixels through checkpoint.")
