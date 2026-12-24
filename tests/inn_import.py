
"""Migration must never update the input or replace an existing inn."""
import json
import base64
from decimal import Decimal
from xml.etree import ElementTree
from pathlib import Path
from tempfile import TemporaryDirectory
from engine_test_client import engine_requests


def run(root):
    src = root / "移行元"
    out = root / "new.json"

    def write(key, data):
        path = src / key
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(data, encoding="utf-8")
        return path

    def inspect():
        return engine_requests(dict(command="inspect_inn_import", source_path=str(src)))[0]

    def create(preview, **extra):
        args = dict(command="import_inn", source_path=str(src), inn_path=str(out),
                    revision=preview["revision"])
        return engine_requests({**args, **extra})[0]

    write("Environment.xml", """<Environment dataVersion="1"><Property>
<Name>風の宿</Name><Cashbox>600</Cashbox><NowSelectingParty>Party/東/Party.xml</NowSelectingParty>
</Property><Gossips><Gossip>噂</Gossip></Gossips><CompleteStamps><CompleteStamp>冒険</CompleteStamp></CompleteStamps>
<SavedVariables><Variables scenario="塔" author="作者"><Flags><Flag name="開始" value="True"/></Flags>
<Steps><Step name="進行" value="3"/></Steps><Variants><Variant name="文字" type="String" value="文字列"/></Variants></Variables></SavedVariables></Environment>""")
    person = """<Adventurer><Property><Name>同名</Name><Level>2</Level><Life max="12" coefficient="0.5">12</Life>
<ImagePaths><ImagePath>Material/a.png</ImagePath></ImagePaths><Description>紹介</Description>
<Ability><Physical dex="8" agl="7" int="5" str="6" vit="6" min="6"/></Ability>
<Feature><Resist ice="True"/></Feature><Coefficient level="1.1" ep="15"/><Coupons><Coupon value="2">勇者</Coupon></Coupons></Property>
<ItemCards><ItemCard><Property><Id>2</Id><Name>傷薬</Name><UseLimit max="3">2</UseLimit></Property></ItemCard></ItemCards>
</Adventurer>"""
    write("Material/a.png", "abc")
    for key in ["一", "二", "三"]:
        write(f"Adventurer/{key}.xml", person)
    party = """<Party><Property><Name>隊</Name><Money>123</Money><Members><Member>{}</Member></Members></Property></Party>"""
    write("Party/東/Party.xml", party.format("一"))
    write("Party/西/Party.xml", party.format("二"))
    write("Album/先輩.xml","""<Album><Property><Name>先輩</Name><Level>3</Level>
<Ability><Physical dex="9" agl="8" int="7" str="6" vit="5" min="4"/>
<Mental aggressive=" -1.0 " cheerful="2.125" brave="-3.00" cautious="4e0" trickish="-5.00000000000000001"/>
<Enhance avoid="-6" resist="7" defense="-8"/></Ability></Property></Album>""")
    write("Album/旧記録.xml","<Album><Property><Name>旧記録</Name><Level>1</Level></Property></Album>")
    item = "<ItemCard><Property><Id>1</Id><Name>証</Name><UseLimit>0</UseLimit></Property></ItemCard>"
    write("SkillCard/技.xml", """<SkillCard><Property><Id>1</Id><Name>技</Name>
<Target>None</Target><Level>1</Level><UseLimit max="1">1</UseLimit></Property></SkillCard>""")
    write("Party/西/BeastCard/守り手.xml", """<BeastCard><Property><Id>1</Id><Name>守り手</Name>
<UseLimit>0</UseLimit><Attachment>False</Attachment></Property></BeastCard>""")
    write("ItemCard/証.xml", item)
    write("Party/東/ItemCard/証.xml", item)
    preview = inspect()["result"]
    assert not preview["warnings"] and preview["cards"] == 7, preview
    assert (preview["adventurers"],preview["parties"],preview["album"]) == (3,2,2)
    assert not out.exists()
    assert "error" in create(preview,inn_path=str(src / "inside.json"))
    assert not (src/"inside.json").exists()
    bad = write("SkillCard/未対応.xml","<SkillCard><Property><Name>未対応</Name></Property></SkillCard>")
    assert "error" in create(preview,allow_partial=True)
    partial = inspect()["result"]
    assert partial["skipped_cards"] == len(partial["warnings"]) == 1
    assert "error" in create(partial)
    assert "error" in create(partial,allow_partial="true")
    assert not out.exists()
    suspended = write("Party/西/Party.wsl","suspended")
    assert inspect()["error_code"] == "inn.import_in_progress"
    assert create(partial, allow_partial=True)["error_code"] == "inn.import_in_progress"
    suspended.unlink()
    before = {p:p.read_bytes() for p in src.rglob("*") if p.is_file()}
    reply = create(partial,allow_partial=True)
    assert "result" in reply,reply
    view = reply["result"]
    assert {p:p.read_bytes() for p in src.rglob("*") if p.is_file()} == before
    data = json.loads(out.read_bytes())
    assert data["version"] == 12 and "未対応" in next(iter(data["import_archive"].values()))
    assert data["gossips"] == ["噂"] and data["completion_stamps"] == ["冒険"]
    assert data["wsn_scenario_variables"]["塔"]["作者"]["steps"]["進行"] == 3
    assert view["shared_money"]==600 and view["money"]==123 and len(view["waiting_parties"])==1
    entries = {a["name"]: a for a in data["album"]}
    assert entries["先輩"]["aptitudes"] == dict(
        physical=[9, 8, 7, 6, 5, 4], mental=[-1, 2.125, -3, 4, -5], enhance=[-6, 7, -8])
    exact = next(a for a in json.loads(out.read_bytes(), parse_float=Decimal)["album"] if a["name"] == "先輩")
    assert exact["aptitudes"]["mental"] == [-1, Decimal("2.125"), -3, 4, Decimal("-5.00000000000000001")]
    assert "aptitudes" not in entries["旧記録"]
    assert len(data["storage"]) == 2
    assert len(data["party"]["backpack"]) == len(data["adventurers"]) == 1
    assert len(data["waiting_parties"][0]["backpack"]) == 1
    member = data["party"]["members"][0]
    assert member["source_profile"]["portraits"]==[[97,98,99]] and member["coupons"]["勇者"]==2
    assert member["aptitudes"]["life"]["coefficient"]==0.5
    assert member["aptitudes"]["growth"]==dict(level=1.1,ep=15)
    assert member["aptitudes"]["innate"]["flags"]==128
    old = out.read_bytes()
    assert "error" in create(partial,allow_partial=True) and old == out.read_bytes()
    bad.unlink()
    assert "result" in create(preview,inn_path=str(root/"complete.json"))
    dest = root / "Py出力"
    def export(source, rev):
        return engine_requests(dict(command="export_py_inn", inn_path=str(source),
                                    destination_path=str(dest), revision=rev))[0]

    assert export(out, view["revision"])["error_code"] == "inn.export_archive" and not dest.exists()
    full = root / "complete.json"
    saved = json.loads(full.read_bytes())
    saved["name"] = '宿<&>"'
    pixel = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=")
    for who in [saved["party"]["members"][0], saved["adventurers"][0],
                saved["waiting_parties"][0]["members"][0]]:
        who["source_profile"]["portraits"] = [list(pixel)]
    saved_json = json.dumps(saved)
    assert '"mental": [-1, 2.125, -3, 4, -5.0]' in saved_json
    saved_json = saved_json.replace('"mental": [-1, 2.125, -3, 4, -5.0]',
                                    '"mental": [-1, 2.125, -3, 4, -5.00000000000000001]')
    full.write_text(saved_json, encoding="utf-8")
    original = full.read_bytes()
    rev = engine_requests(dict(command="inn_get", inn_path=str(full)))[0]["result"]["revision"]
    assert "error" in export(full, "stale") and not dest.exists()
    result = export(full, rev)
    assert result["result"]["cards"] == 7 and result["result"]["adventurers"] == 3, result
    assert full.read_bytes() == original
    content = (dest/"Environment.xml").read_bytes()
    assert export(full, rev)["error_code"] == "inn.export_destination" and (dest/"Environment.xml").read_bytes() == content
    again = engine_requests(dict(command="inspect_inn_import", source_path=str(dest)))[0]["result"]
    assert not again["warnings"] and again["cards"] == 7 and again["album"] == 2
    roundtrip = root / "roundtrip.json"
    reply = engine_requests(dict(command="import_inn", source_path=str(dest),
                                 inn_path=str(roundtrip), revision=again["revision"]))[0]
    assert "result" in reply, reply
    restored = json.loads(roundtrip.read_bytes())
    for k in ("name", "shared_money", "gossips", "completion_stamps", "wsn_scenario_variables"):
        assert restored[k] == saved[k], k
    assert restored["album"] == saved["album"]
    exported_albums = [ElementTree.parse(p) for p in (dest/"Album").glob("*.xml")]
    ability = next(a.find("Property/Ability/Mental") for a in exported_albums
                   if a.findtext("Property/Name") == "先輩")
    assert ability.attrib == dict(aggressive="-1", cheerful="2.125", brave="-3", cautious="4",
                                  trickish="-5.00000000000000001")
    assert json.loads(roundtrip.read_bytes(), parse_float=Decimal)["album"] == json.loads(full.read_bytes(), parse_float=Decimal)["album"]
    assert restored["party"]["money"] == 123 and len(restored["waiting_parties"]) == 1
    assert restored["party"]["members"][0]["aptitudes"] == member["aptitudes"]
    assert restored["party"]["members"][0]["source_profile"]["portraits"] == [list(pixel)]
    inventory2 = engine_requests(dict(command="inn_inventory", inn_path=str(roundtrip)))[0]
    assert inventory2["result"]["pockets"][0][0]["remaining_uses"] == 2
    write("Party/西/Party.xml",party.format("一"))
    assert "error" in inspect()
    src.rename(root/"renamed")
    get, inventory, switched = engine_requests(
        dict(command="inn_get",inn_path=str(out)),dict(command="inn_inventory",inn_path=str(out)),
        dict(command="inn_switch_party",inn_path=str(out),revision=view["revision"],party_index=0))
    assert get["result"] == view and switched["result"]["members"]!=view["members"]
    assert inventory["result"]["pockets"][0][0]["remaining_uses"]==2
    assert json.loads(out.read_bytes())["import_archive"]==data["import_archive"]


if __name__ == "__main__":
    with TemporaryDirectory() as folder:
        run(Path(folder))
    print("Py inn inspection, consent, archive, party switching and safe creation passed")
