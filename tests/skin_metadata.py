"""Py skin definitions, selection, revision, and migration preservation."""
import os
from pathlib import Path
from tempfile import TemporaryDirectory
from engine_test_client import engine_requests
from wsn_common_functions import fixture, branch

def run(root):
    skins = root / "skins"
    for id, world, cash in [("City", "Modern", 0), ("City2", "Modern", 10), ("Other", "School", 50)]:
        p = skins / id
        p.mkdir(parents=True)
        (p / "Skin.xml").write_text(f'<Skin dataVersion="11"><Property><Name>{id}</Name><Type>{world}</Type><InitialCash>{cash}</InitialCash></Property></Skin>', encoding="utf8")
    os.environ["CARDWIRTH_SKIN_ROOT"] = str(skins)
    def request(command, **fields):
        return engine_requests(dict(command=command, **fields))[0]
    assert {s["id"] for s in request("skin_list")["result"]["skins"]} == {"Classic", "City", "City2", "Other"}
    inn = root / "inn.json"
    path = dict(inn_path=str(inn))
    assert "error" in request("inn_create", **path, name="bad", skin_id="../City")
    assert not inn.exists()
    created = request("inn_create", **path, name="city", skin_id="City")["result"]
    assert created["skin"]["selection"]["type"] == "Modern" and created["shared_money"] == 0
    old = inn.read_bytes()
    assert "error" in request("inn_set_skin", **path, skin_id="Other", revision=created["revision"])
    assert inn.read_bytes() == old
    switched = request("inn_set_skin", **path, skin_id="City2", revision=created["revision"])["result"]
    assert switched["shared_money"] == 0 and switched["skin"]["selection"]["id"] == "City2"
    assert "error" in request("inn_set_skin", **path, skin_id="City", revision=created["revision"])
    added = request("inn_add_member", **path, name="Tester", revision=switched["revision"])["result"]
    scenario = root / "city.wsn"
    fixture(scenario, '<ContentsLine><Talk type="Message"><Text>paused</Text></Talk>' + branch('SKINTYPE() = "Modern"') + '</ContentsLine>')
    replies = engine_requests(dict(command="start", path=str(scenario), **path), dict(command="inn_set_skin", **path, skin_id="City", revision=added["revision"]), dict(command="suspend"))
    assert replies[0]["result"]["message"] == "paused", replies
    assert "error" in replies[1], replies
    assert replies[2]["result"]["phase"] == "suspended", replies
    assert "error" in request("inn_set_skin", **path, skin_id="City", revision=request("inn_get", **path)["result"]["revision"])
    resumed = engine_requests(dict(command="resume", **path), dict(command="choose", id=0))
    assert resumed[1]["result"]["message"] == "yes", resumed
    src = root / "source"
    src.mkdir()
    (src / "Environment.xml").write_text('<Environment dataVersion="1"><Property><Name>city</Name><Skin>City</Skin><Type>Modern</Type><Cashbox>321</Cashbox><NowSelectingParty/></Property></Environment>',encoding="utf8")
    variables = '<SkinVariables><Variables key="city"><Flags><Flag value="True">test</Flag></Flags></Variables></SkinVariables>'
    (src / "SkinVariables.xml").write_text(variables,encoding="utf8")
    new = root / "import.json"
    preview = request("inspect_inn_import",source_path=str(src))["result"]
    imported = request("import_inn", source_path=str(src), inn_path=str(new), revision=preview["revision"])
    assert "result" in imported, imported
    v = request("inn_get", inn_path=str(new))["result"]
    assert v["skin"]["selection"]["id"] == "City", v
    output = root / "output"
    exported = request("export_py_inn",inn_path=str(new),destination_path=str(output),revision=v["revision"])
    assert "result" in exported, exported
    assert (output / "SkinVariables.xml").read_text(encoding="utf8") == variables
    assert "<Skin>City</Skin><Type>Modern</Type>" in (output / "Environment.xml").read_text(encoding="utf8")
    # Explicit Classic must survive the Py roundtrip. Legacy implicit RE
    # must not become explicit merely by exporting/importing its own output.
    for label, skin_id in [("explicit", "Classic"), ("implicit", None)]:
        original=root/(label+".json")
        fields={} if skin_id is None else {"skin_id":skin_id}
        state=request("inn_create",inn_path=str(original),name=label,**fields)["result"]
        exported=root/(label+"-py")
        result=request("export_py_inn",inn_path=str(original),destination_path=str(exported),revision=state["revision"])
        assert "result" in result,result
        xml=(exported/"Environment.xml").read_text(encoding="utf8")
        assert ("reiwaImplicit" in xml)==(skin_id is None),xml
        target=root/(label+"-restored.json")
        preview=request("inspect_inn_import",source_path=str(exported))["result"]
        result=request("import_inn",source_path=str(exported),inn_path=str(target),revision=preview["revision"])
        assert "result" in result,result
        after=request("inn_get",inn_path=str(target))["result"]
        assert ("skin" in after)==(skin_id is not None),after
        if skin_id is not None:
            assert after["skin"]["selection"]=={"id":"Classic","type":"MedievalFantasy"}
        # A Py-authored change to another skin takes precedence over a
        # retained private marker from an earlier implicit RE export.
        if skin_id is None:
            (exported/"Environment.xml").write_text(xml.replace(">Classic</Skin>",">City</Skin>").replace("MedievalFantasy","Modern"),encoding="utf8")
            preview=request("inspect_inn_import",source_path=str(exported))["result"]
            target=root/"changed-restored.json"
            changed=request("import_inn",source_path=str(exported),inn_path=str(target),revision=preview["revision"])
            assert changed["result"]["skin"]["selection"]=={"id":"City","type":"Modern"},changed
    print("Py skin metadata, Classic identity, selection, checkpoint, and migration passed")

if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        run(Path(tmp))
