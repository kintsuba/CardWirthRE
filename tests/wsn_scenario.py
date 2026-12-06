"""Run the same WSN through the protocol as a folder and as a compressed archive."""

import argparse
import json
from pathlib import Path
import struct
import tempfile
from zipfile import ZIP_DEFLATED, ZipFile

from engine_test_client import engine_requests


ART = (b"BM" + struct.pack("<IHHI", 58, 0, 0, 54)
       + struct.pack("<IiiHHIIiiII", 40, 1, 1, 1, 24, 0, 4, 0, 0, 0, 0) + b"\x28\x44\x66\x00")
SUMMARY = """<Summary dataVersion="2"><Property>
<Name>風待ちの塔</Name><Author>検証係</Author>
<Description>依頼です。\n来たれ冒険者。</Description>
<ImagePath>Material/塔.bmp</ImagePath><Level min="1" max="3"/><StartAreaId>7</StartAreaId>
</Property><Flags><Flag default="False"><Name>開門</Name><True>開</True><False>閉</False></Flag></Flags>
<Steps><Step default="0"><Name>段階</Name><Value>最初</Value><Value>到着</Value></Step></Steps></Summary>"""
OPENING = """<Area><Property><Id>7</Id><Name>塔の入口</Name></Property>
<BgImages><BgImage mask="False"><ImagePath>Material/塔.bmp</ImagePath>
<Location left="0" top="0"/><Size width="632" height="420"/></BgImage></BgImages>
<MenuCards><MenuCard><Property><Name>門</Name><Flag>開門</Flag>
<ImagePath>Material/塔.bmp</ImagePath><Description>塔の門です。</Description></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
<Change type="Area" id="8"/></Contents></Event></Events></MenuCard></MenuCards>
<Events>
<Event><Ignitions><Number>2</Number></Ignitions><Contents><End type="BadEnd"/></Contents></Event>
<Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
<Start/><Talk type="Message"><Text>門はまだ閉じています。</Text></Talk>
<Call type="Package" call="3"/>
</ContentsLine></Contents></Event></Events></Area>"""
DESTINATION = """<Area><Property><Id>8</Id><Name>塔の中</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
<Branch type="Flag" flag="開門"><Contents>
<Talk type="Message" name="○"><Text>門の奥へ入りました。</Text><Contents>
<Effect name="未対応の効果"/><End name="帰宿する" complete="True"/>
</Contents></Talk>
<End name="×" complete="False"/>
</Contents></Branch></Contents></Event></Events></Area>"""
PACKAGE = """<Package><Property><Id>3</Id><Name>開門</Name></Property>
<Events><Event><Contents><ContentsLine>
<Start/><Set type="Step" step="段階" value="1"/><Set type="Flag" flag="開門" value="True"/>
</ContentsLine></Contents></Event></Events></Package>"""


FILES = {
    "Summary.xml": SUMMARY.encode(),
    "Area/01.xml": OPENING.encode(),
    "Area/02.xml": DESTINATION.encode(),
    "Package/01.xml": PACKAGE.encode(),
    "Material/塔.bmp": ART,
}


def archive_fixture(archive):
    archive.parent.mkdir(parents=True, exist_ok=True)
    with ZipFile(archive, "w", ZIP_DEFLATED) as wsn:
        for name, content in FILES.items():
            wsn.writestr(f"nested/{name}", content)


def fixtures(root):
    folder = root / "unpacked"
    for name, content in FILES.items():
        path = folder / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
    archive = root / "package.wsn"
    archive_fixture(archive)
    return folder / "Summary.xml", archive


def check(root):
    sources = fixtures(root)
    broken = root / "invalid.wsn"
    broken.write_bytes(b"invalid archive")
    catalog, = engine_requests(dict(command="list", directory=str(root)))
    works = {Path(work["path"]): work for work in catalog["result"]["scenarios"]}
    assert set(works) == {*sources, broken}
    assert "error" in works[broken]
    for source in sources:
        assert works[source] == dict(path=str(source), title="風待ちの塔", start_area=7, format="WSN",
                                     description="依頼です。\n来たれ冒険者。", author="検証係",
                                     level_min=1, level_max=3, has_image=True)
        save = root / f"{source.stem}.json"
        poster, preview, opening, veranda, hall, unsupported, end = engine_requests(
            dict(command="scenario_image", path=str(source)),
            dict(command="preview", path=str(source)),
            dict(command="start", path=str(source), inn_path=str(save)),
            dict(command="choose", id=0),
            dict(command="click", id=0),
            dict(command="choose", id=0),
            dict(command="choose", id=1),
        )
        assert poster["result"]["image"] == list(ART)
        for reply in (preview, opening):
            assert reply["result"]["message"] == "門はまだ閉じています。"
            assert reply["result"]["background_layers"][0]["image_bytes"] == list(ART)
        assert veranda["result"]["cards"] == [
            dict(id=0, label="門", description="塔の門です。", image_path="Material/塔.bmp", image=list(ART))
        ]
        assert hall["result"]["message"] == "門の奥へ入りました。"
        assert "unsupported WSN content Effect" in unsupported["error"]
        assert end["result"]["inn_saved"]
        assert json.loads(save.read_bytes())["completion_stamps"] == ["風待ちの塔"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixtures", type=Path, metavar="DIRECTORY", help="write a sample .wsn")
    options = parser.parse_args()
    if options.fixtures:
        path = options.fixtures / "風待ちの塔.wsn"
        archive_fixture(path)
        print(path.resolve())
    else:
        with tempfile.TemporaryDirectory() as directory:
            check(Path(directory))
        print("WSN metadata, images, opening, choices, package, area change and inn save passed")
