"""Bound animated zoom resizes without regressing the completed stage raster."""
from pathlib import Path
import tempfile

from eb_blend import capture_request, stage
from eb_motion import setup
from eb_timeline import ack, overlay_pixels
from effect_booster import png_pixels
from jpdc import snapshot
from script_wait import Client


def exercise(folder, width, height, error=None, *, visible=0):
    folder.mkdir()
    summary = setup(folder)
    (folder / "take.jpdc").write_text(
        "[jpdc:init]\nclip=50,60,2,2\ncopymode=2\n", encoding="ascii")
    (folder / "effect.jpy1").write_text(f"""[init]
backwidth=2
backheight=2
[seed]
width=2
height=2
color=#b85724
transparent=0
visible=0
savecache=1
[zoom]
loadcache=1
width={width}
height={height}
animation=1
animeposition=50,60
animeclip=50,60,2,2
transparent=0
visible={visible}
wait=10
[sample]
filename=take.jpdc
transparent=0
visible=1
""", encoding="ascii")
    before = snapshot(folder)
    with Client() as client:
        client.result("start", path=str(summary), capture_stage=True,
                      effect_booster_playback=True, effect_booster_blend_capture=True)
        capture = client.result("choose", id=0)
        pixels = stage((109, 82, 120, 255))
        result = client.send("ack_capture", **capture_request(capture, pixels))
        if error:
            assert error in result.get("error", ""), result
        else:
            draw = result["result"]
            target = (184, 87, 36, 255)
            assert overlay_pixels(draw) == [[target] * 2] * 2
            done = ack(client, draw)
            assert done["message"] == "After", done
            assert png_pixels(client.send("effect_booster_image", path="effect.jpy1")) == [[target] * 2] * 2
    assert snapshot(folder) == before


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        exercise(root / "bounded", 1264, 840)
        exercise(root / "out-of-range", 5106, 3360, "temporary resize dimensions exceed")
        exercise(root / "visible", 1264, 840, "image dimensions exceed", visible=1)
    print("Bounded temporary zoom clipped correctly; final render and original size limits preserved.")
