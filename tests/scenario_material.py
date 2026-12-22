"""Shared material resolution: source/skin/bundle priority and unsafe paths."""

import base64
import os
from pathlib import Path
import tempfile
from zipfile import ZIP_DEFLATED, ZipFile

from coupon_roundtrip import write_classic_area, write_summary
from dialogue import message
from engine_test_client import engine_requests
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
    )
    first = replies[0]["result"]
    assert "error" not in replies[1], replies[1]
    assert bytes(replies[1]["result"]["image"]) == SHARED
    assert bytes(replies[2]["result"]["image"]) == LOCAL
    assert replies[3]["result"]["image"] == []
    assert all("error" in reply for reply in replies[4:8]), replies[4:8]
    assert base64.b64decode(replies[8]["result"]["data_base64"]) == b"music"
    assert replies[8]["result"]["extension"] == "mid"
    assert base64.b64decode(replies[9]["result"]["data_base64"]) == b"sound"
    assert replies[9]["result"]["extension"] == "wav"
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
        check_scenario(loose / "Summary.xml")
        archive = root / "archive.wsn"
        with ZipFile(archive, "w", compression=ZIP_DEFLATED) as encoded:
            for name, data in files.items():
                encoded.writestr("example/" + name, data)
        check_scenario(archive)
        classic = root / "classic"
        classic.mkdir()
        write_summary(classic, 40000, "Material test")
        write_classic_area(classic, message("Test"))
        (classic / "Material").mkdir()
        (classic / "Material/Collision.bmp").write_bytes(LOCAL)
        check_scenario(classic / "Summary.wsm")
    print("Shared material folder, WSN, Classic, safety and collisions passed.")


if __name__ == "__main__":
    main()
