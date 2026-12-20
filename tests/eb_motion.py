"""Verify JPY1 speed and scoped WAV cues via the regular RE JSONL interface."""
import argparse
import base64
import hashlib
from pathlib import Path
import shutil
import struct
import tempfile
from zipfile import ZipFile

from eb_timeline import ack, author_background
from jpdc import snapshot
from script_wait import Client


def setup(directory, recipe="effect.jpy1"):
    (directory / "Area").mkdir()
    (directory / "Summary.xml").write_text("""<Summary dataVersion="4"><Property>
    <Name>Motion and sound</Name><Author>Verifier</Author><StartAreaId>1</StartAreaId>
    </Property></Summary>""", encoding="utf8")
    (directory / "Area/Area1.xml").write_text(f"""<Area><Property><Id>1</Id><Name>Stage</Name></Property>
    <Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
    <Talk type="Message"><Text>Before</Text></Talk><Get type="Money" value="5"/>
    {author_background(recipe)}
    <Get type="Money" value="7"/><Talk type="Message"><Text>After</Text></Talk>
    </ContentsLine></Contents></Event></Events></Area>""", encoding="utf8")
    return directory / "Summary.xml"


def data_cue(frame):
    return base64.b64decode(frame["effect_booster_sound"]["wav_b64"], validate=True)


def waveform(t=200):
    data = struct.pack("<hhhh", t, -t, t, -t)
    return b"RIFF" + struct.pack("<I", 36 + len(data)) + b"WAVEfmt " + struct.pack(
        "<IHHIIHH", 16, 1, 1, 8000, 16000, 2, 16) + b"data" + struct.pack("<I", len(data)) + data


def fixture(directory):
    source = setup(directory)
    (directory / "piece.wav").write_bytes(waveform())
    (directory / "seq.jpy1").write_text("[init]\nanimation=4\nwait=-1\n", encoding="ascii")
    (directory / "effect.jpy1").write_text("""[init]
backwidth=4
backheight=4
[flash]
width=1
height=1
color=#00ff00
transparent=0
animation=1
animeposition=1,1
wait=15
[sound]
filename=piece.wav
[move]
width=1
height=1
color=#0000ff
transparent=0
animeposition=6,8
animation=3
animespeed=5
wait=20
[relative]
width=1
height=1
color=#ff0000
transparent=0
animemove=12,0
animation=3
animespeed=1
wait=1
[click]
filename=seq.jpy1
[second-sound]
filename=piece.wav
""", encoding="ascii")
    return source


def frames(client, path):
    assert client.result("start", path=str(path), member_levels=[2],
                         effect_booster_playback=True)["message"] == "Before"
    return client.result("choose", id=0)


def synthetic(path):
    token = lambda frame: frame["effect_booster_frame_id"]
    with Client() as client:
        first = frames(client, path)
        assert first["effect_booster_wait_ms"] == 15 and first["money"] == 5
        sound = ack(client, first)
        assert sound["effect_booster_wait_ms"] == 0 and sound["money"] == 5
        assert data_cue(sound) == waveform() and "effect_booster_overlay" not in sound
        assert "effect_booster_clear_overlay" not in sound
        assert "error" in client.send("ack_effect_booster_frame", effect_booster_frame_id=token(first))
        movement1 = ack(client, sound)
        movement2 = ack(client, movement1)
        for frame in (movement1, movement2):
            assert frame["effect_booster_wait_ms"] == 20 and "effect_booster_sound" not in frame
        overlay1, overlay2 = (f["effect_booster_overlay"] for f in (movement1, movement2))
        # Fixed green origin plus moving blue pixel at (3,4) / (6,8).
        assert (overlay1["x"], overlay1["y"], overlay1["width"], overlay1["height"]) == (1,1,3,4)
        assert (overlay2["x"], overlay2["y"], overlay2["width"], overlay2["height"]) == (1,1,6,8)
        # 1ms steps publish in groups; ninth logical position is (15,8).
        grouped = ack(client, movement2)
        assert grouped["effect_booster_wait_ms"] == 8
        overlay = grouped["effect_booster_overlay"]
        assert (overlay["x"], overlay["y"], overlay["width"], overlay["height"]) == (1,1,15,8)
        hold = ack(client, grouped)
        assert hold["effect_booster_wait_requires_click"] and hold["money"] == 5
        assert "error" in client.send("ack_effect_booster_frame", effect_booster_frame_id=token(hold))
        sound2 = ack(client, hold, click=True)
        assert data_cue(sound2) == waveform() and token(sound2) != token(sound)
        assert "error" in client.send("ack_effect_booster_frame", effect_booster_frame_id=token(sound))
        after=ack(client,sound2)
        assert after["message"]=="After" and after["money"]==12
        assert "effect_booster_sound" not in after
        assert "error" in client.send("ack_effect_booster_frame", effect_booster_frame_id=token(sound2))
        image = client.result("effect_booster_image", path="effect.jpy1")
        assert (image["width"],image["height"]) == (4,4)
    with Client() as client:
        client.result("start", path=str(path), member_levels=[2])
        assert client.result("choose", id=0)["message"] == "After"


def invalid(directory):
    summary = setup(directory)
    recipe = summary.parent / "effect.jpy1"
    for name, content, message in [
        ("bad.wav", b"malformed", "invalid or unsupported"),
        ("../escape.wav", None, "escapes scenario"),
        ("large.wav", bytes(1024 * 1024 + 1), "exceeds 1048576 bytes"),
    ]:
        if content is not None:
            (directory / name).write_bytes(content)
        recipe.write_text("[init]\n[cue]\nfilename="+name+"\n", encoding="ascii")
        with Client() as client:
            client.result("start", path=str(summary), member_levels=[2], effect_booster_playback=True)
            reply=client.send("choose", id=0)
            assert message in reply["error"], (name,reply)


def real(directory, recipe):
    before = snapshot(recipe.parent)
    source = setup(directory, recipe.name)
    # Preserve the original byte-for-byte authored recipe and only the two referenced fixtures.
    for source_file in sorted(recipe.parent.glob("*")):
        if source_file == recipe or source_file.name in {"矢_YUNI.bmp", "se_swing37_b_マッチメイカァズ.wav"}:
            shutil.copyfile(source_file, directory / source_file.name)
    expected = (directory / "se_swing37_b_マッチメイカァズ.wav").read_bytes()
    with Client() as client:
        frame = frames(client, source)
        assert frame["effect_booster_wait_ms"] == 10 and frame["effect_booster_clear_overlay"]
        frame = ack(client, frame)
        assert hashlib.sha256(data_cue(frame)).digest() == hashlib.sha256(expected).digest()
        positions = []
        for _ in range(3):
            frame = ack(client,frame)
            assert frame["effect_booster_wait_ms"] == 20
            positions.append(frame["effect_booster_overlay"]["x"])
        assert [x-positions[0] for x in positions] == [0,70,130], positions
        assert ack(client, frame)["message"] == "After"
    assert snapshot(recipe.parent) == before
    print("Real 誘いのうた recipe: authored WAV between the initial 10ms hold and three 20ms travel frames.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--real-recipe",type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root/"source").mkdir()
        source = fixture(root/"source")
        synthetic(source)
        package = root/"scenario.wsn"
        with ZipFile(package, "w") as zip:
            for file in source.parent.rglob("*"):
                if file.is_file():
                    zip.write(file, file.relative_to(source.parent).as_posix())
        synthetic(package)
        (root/"invalid").mkdir()
        invalid(root/"invalid")
        if args.real_recipe:
            (root/"real").mkdir()
            real(root/"real",args.real_recipe)
    print("JPY1 ordered WAV, speed, caching, mixed wait types, archive assets and validation passed.")
