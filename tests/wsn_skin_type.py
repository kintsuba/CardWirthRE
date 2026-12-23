"""REIWA's current skin type is constant, including across suspension."""
from pathlib import Path
from tempfile import TemporaryDirectory
import json
import os

from wsn_common_functions import fixture, branch, result


def verify(root):
    path = root / "skin.wsn"
    inn = root / "inn.json"
    ini = root / "materials"
    ini.mkdir()
    (ini / "Skin.xml").write_text("<Skin><Property><Type>Modern</Type></Property></Skin>",encoding="utf8")
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=7,
        party=dict(money=0,backpack=[],members=[dict(name="Test",coupons={})]))),encoding="utf8")
    definitions = '<Variants><Variant defaulttype="String" defaultvalue=""><Name>SavedSkin</Name></Variant></Variants>'
    contents = ('<ContentsLine><Set type="Variant" variant="SavedSkin"><Expression>SKINTYPE()</Expression></Set>'
        '<Talk type="Message"><Text>paused</Text></Talk>'
        + branch('SKINTYPE() = "MedievalFantasy" AND VAR("SavedSkin") = skintype()')
        + '</ContentsLine>')
    fixture(path, contents, definitions)
    start=dict(command="start", path=str(path), inn_path=str(inn))
    opened, suspended = result(start,dict(command="suspend"))
    assert opened["message"] == "paused" and suspended["phase"] == "suspended", (opened,suspended)
    # Supplying a Py-like material directory when starting another engine
    # cannot change the skin type or invalidate the previously stored variant.
    old = os.environ.get("CARDWIRTH_MATERIAL_ROOT")
    try:
        os.environ["CARDWIRTH_MATERIAL_ROOT"] = str(ini)
        restored, compared = result(dict(command="resume",inn_path=str(inn)),dict(command="choose",id=0))
        assert restored["message"] == "paused" and compared["message"] == "yes", (restored,compared)
        invalid_path=root / "invalid.wsn"
        fixture(invalid_path, branch('SKINTYPE(1) = "MedievalFantasy"'))
        invalid, = result(dict(command="start",path=str(invalid_path)))
        assert invalid["message"] == "no", invalid
    finally:
        if old is None:
            os.environ.pop("CARDWIRTH_MATERIAL_ROOT", None)
        else:
            os.environ["CARDWIRTH_MATERIAL_ROOT"] = old


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        verify(Path(tmp))
    print("WSN SKINTYPE default, argument count, material independence and resume passed.")
