"""Exercise owner-selected EB sound resources and archived WSN audio delivery."""
import base64
import os
from pathlib import Path
import tempfile
from zipfile import ZipFile

from eb_motion import setup, frames, data_cue, waveform
from eb_timeline import ack
from script_wait import Client
from wsn_scenario import write_audio_fixture


def run(root):
    selected = root / "original"
    wave = selected / "Data/Wave"
    wave.mkdir(parents=True)
    (wave / "fixture-shared.wav").write_bytes(waveform(710))
    table = selected / "Data/Table/nested"
    table.mkdir(parents=True)
    (table / "table.wav").write_bytes(waveform(920))
    (wave / "table.wav").write_bytes(waveform(31))
    (table / "shared.jpy1").write_text(
        "[init]\nbackwidth=2\nbackheight=2\n[cue]\nfilename=fixture-shared.wav\ndirtype=5\n"
        "[table-cue]\nfilename=table.wav\ndirtype=1\n",
        encoding="ascii",
    )
    os.environ["CARDWIRTH_MATERIAL_ROOT"] = str(selected)
    scenario = root / "effect"
    scenario.mkdir()
    summary = setup(scenario)
    (scenario / "fixture-shared.wav").write_bytes(waveform(11))
    (scenario / "effect.jpy1").write_text(
        "[init]\nbackwidth=2\nbackheight=2\n[cue]\nfilename=nested/shared.jpy1\ndirtype=2\n",
        encoding="ascii",
    )
    with Client() as client:
        frame = frames(client, summary)
        sounds = []
        for _ in range(32):
            if frame.get("effect_booster_sound"):
                sounds.append(data_cue(frame))
            if frame.get("phase") != "effect_booster_playback":
                break
            frame = ack(client, frame)
        assert sounds == [waveform(710), waveform(920)], (sounds, frame)
        assert frame.get("message") == "After", frame

    # Existing fixture produces simultaneous music and effect channels in the
    # opening event. Pack it with an extra leading directory, and add same-name
    # conflicting files beside the archive so precedence is actually exercised.
    source = root / "source"
    write_audio_fixture(source)
    archive = root / "scenario.wsn"
    with ZipFile(archive, "w") as output:
        for file in source.rglob("*"):
            if file.is_file():
                output.write(file, "Scenario/" + file.relative_to(source).as_posix())
    (root / "Material").mkdir()
    (root / "Material/main.wav").write_bytes(waveform(17))
    with Client() as client:
        state = client.result("start", path=str(archive), member_levels=[3])
        assert len(state["audio"]) >= 4, state
        for entry in state["audio"]:
            path = entry["path"]
            if not path:
                continue
            resource = client.result("scenario_material", path=path,
                kind="music" if entry["kind"] == "bgm" else "sound")
            assert resource["extension"] == "wav", resource
            assert base64.b64decode(resource["data_base64"], validate=True) == (source / path).read_bytes(), path
        assert client.result("scenario_material", path="Material/missing.wav", kind="sound")["data_base64"] == ""
        assert "error" in client.send("scenario_material", path="../original/Data/Wave/fixture-shared.wav", kind="sound")


def main():
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
    print("Shared EffectBooster WAV + nested Table and WSN archive audio delivery passed.")


if __name__ == "__main__":
    main()
