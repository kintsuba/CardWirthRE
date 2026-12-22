"""Shared material resolution: source/skin/bundle priority and unsafe paths."""

import base64
import os
import json
import subprocess
from pathlib import Path
import tempfile
from zipfile import ZIP_DEFLATED, ZipFile

from coupon_roundtrip import write_classic_area, write_summary
from dialogue import message
from engine_test_client import ENGINE, engine_requests, encode_request
from wsn_scenario import ART

LOCAL = ART[:-4] + bytes([10, 20, 30, 0])
SHARED = ART[:-4] + bytes([40, 50, 60, 0])

SUMMARY = b"""<Summary dataVersion="2"><Property>
<Name>Material test</Name><Author>QA</Author><ImagePath>Material/Shared.bmp</ImagePath>
<StartAreaId>1</StartAreaId></Property></Summary>"""
AREA = b"""<Area><Property><Id>1</Id><Name>Material test</Name></Property>
<BgImages><BgImage><ImagePath>Material/Shared.bmp</ImagePath>
<Location left="0" top="0"/><Size width="632" height="420"/></BgImage></BgImages>
<MenuCards><MenuCard><Property><Name>Shared</Name><ImagePath>Material/Shared.bmp</ImagePath></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
<Talk type="Message" path="Material/Shared.bmp"><Text>Portrait</Text></Talk>
</Contents></Event></Events></MenuCard>
<MenuCard><Property><Name>Local</Name><ImagePath>Material/Collision.bmp</ImagePath></Property></MenuCard></MenuCards>
</Area>"""


def request(path, kind="image"):
    return dict(command="scenario_material", path=path, kind=kind)


def check_scenario(path):
    replies = engine_requests(
        dict(command="start", path=str(path), party_size=2),
        request("Material/Shared.bmp"),
        request("Material/Collision.bmp"),
        request("missing.bmp"),
        request("bad.exe"),
        request("../Shared.bmp"),
        request("a:Shared.bmp"),
        request("Large.bmp"),
        request("some/Track.mid", "music"),
        request("some/Click.wav", "sound"),
        request("Material/Long.wav", "sound"),
        request("Material/Archive.ogg", "music"),
    )
    first = replies[0]["result"]
    assert "error" not in replies[1], replies[1]
    assert bytes(replies[1]["result"]["image"]) == SHARED
    assert bytes(replies[2]["result"]["image"]) == LOCAL
    assert replies[3]["result"]["image"] == []
    assert all("error" in reply for reply in replies[4:8]), replies[4:8]
    for reply, extension, expected in ((replies[8], "mid", b"music"),
                                        (replies[9], "wav", b"sound")):
        data = reply["result"]
        assert data["extension"] == extension and not data["data_base64"], data
        assert Path(data["file_path"]).read_bytes() == expected, data
    if path.suffix.lower() != ".wsn":
        data = replies[10]["result"]
        assert not data["data_base64"] and data["extension"] == "wav"
        assert Path(data["file_path"]).stat().st_size == 9 * 1024 * 1024
    else:
        archived = replies[10]["result"]
        assert archived["extension"] == "wav" and not archived["data_base64"]
        # This convenience helper closes the engine; its generated cache is gone.
        assert not Path(archived["file_path"]).exists()
        data = replies[11]["result"]
        assert "file_path" not in data and data["extension"] == "ogg"
        assert base64.b64decode(data["data_base64"]) == b"archive audio"
    if path.suffix.lower() in (".wsn", ".xml"):
        cards = first["cards"]
        assert bytes(cards[0]["image"]) == SHARED, cards[0]
        assert bytes(cards[1]["image"]) == LOCAL, cards[1]
        assert bytes(first["background_layers"][0]["image_bytes"]) == SHARED
        opened, clicked = engine_requests(
            dict(command="start", path=str(path), party_size=2),
            dict(command="click", id=cards[0]["id"]),
        )
        assert bytes(clicked["result"]["portrait_image"]) == SHARED, clicked


def check_live_archive(archive):
    proc = subprocess.Popen([ENGINE], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE, encoding="utf-8")
    def send(req):
        proc.stdin.write(encode_request(req))
        proc.stdin.flush()
        return json.loads(proc.stdout.readline())
    try:
        assert "result" in send(dict(command="start", path=str(archive), party_size=2))
        request_long = request("Material/Long.wav", "sound")
        first = send(request_long)["result"]
        saved = Path(first["file_path"])
        directory = saved.parent
        assert first["data_base64"] == "" and first["extension"] == "wav"
        assert saved.name.startswith("audio-") and directory.name.startswith("reiwa-audio-")
        assert saved.read_bytes() == bytes(9 * 1024 * 1024)
        assert send(request_long)["result"]["file_path"] == first["file_path"]
        assert "error" in send(request("Material/TooLong.wav", "sound"))
        assert "error" in send(request("../Long.wav", "sound"))
        assert saved.is_file(), "cache must remain available during the engine lifetime"
    finally:
        proc.stdin.close()
        proc.wait(timeout=15)
    assert not saved.exists() and not directory.exists()

def main():
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        selected = root / "selected"
        table = selected / "Data/Skin/Classic/Table"
        table.mkdir(parents=True)
        (table / "Shared.png").write_bytes(SHARED)
        (table / "Collision.bmp").write_bytes(SHARED)
        (table / "Large.bmp").write_bytes(bytes(2 * 1024 * 1024 + 1))
        for folder, filename, data in (
            ("Bgm", "Track.mid", b"music"), ("Sound", "Click.wav", b"sound")
        ):
            directory = selected / "Data/Skin/Classic" / folder
            directory.mkdir()
            (directory / filename).write_bytes(data)
        os.environ["CARDWIRTH_MATERIAL_ROOT"] = str(selected)
        assert "error" in engine_requests(request("Shared.bmp"))[0]
        files = {"Summary.xml": SUMMARY, "Area/01.xml": AREA, "Material/Collision.bmp": LOCAL}
        loose = root / "loose"
        for name, data in files.items():
            path = loose / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        (loose / "Material/Long.wav").write_bytes(bytes(9 * 1024 * 1024))
        check_scenario(loose / "Summary.xml")
        archive = root / "archive.wsn"
        with ZipFile(archive, "w", compression=ZIP_DEFLATED) as encoded:
            for name, data in files.items():
                encoded.writestr("example/" + name, data)
            encoded.writestr("example/Material/Long.wav", bytes(9 * 1024 * 1024))
            encoded.writestr("example/Material/Archive.ogg", b"archive audio")
            with encoded.open("example/Material/TooLong.wav", "w") as stream:
                for _ in range(65):
                    stream.write(bytes(1024 * 1024))
        check_scenario(archive)
        check_live_archive(archive)
        classic = root / "classic"
        write_summary(classic, 40000, "Material test")
        write_classic_area(classic, message("", "Test"))
        (classic / "Material").mkdir()
        (classic / "Material/Collision.bmp").write_bytes(LOCAL)
        (classic / "Material/Long.wav").write_bytes(bytes(9 * 1024 * 1024))
        check_scenario(classic / "Summary.wsm")
        # Exercise real links when permitted by the host. Neither scenario-relative
        # nor configured shared roots may return a path into another directory.
        outside = root / "outside"
        outside.mkdir()
        (outside / "Leak.wav").write_bytes(b"test")
        try:
            (classic / "Escape.wav").symlink_to(outside / "Leak.wav")
            (selected / "Data/Skin/Classic/Sound/Leak.wav").symlink_to(outside / "Leak.wav")
        except OSError:
            pass
        else:
            refused = engine_requests(
                dict(command="start", path=str(classic / "Summary.wsm"), party_size=2),
                request("Escape.wav", "sound"), request("Leak.wav", "sound"),
            )
            assert all("outside" in report.get("error", "") for report in refused[1:]), refused

    print("Shared material folder, WSN, Classic, safety and collisions passed.")


if __name__ == "__main__":
    main()
