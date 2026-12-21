
"""Classic inn migration fixtures. No distributed game data required."""
from pathlib import Path
from tempfile import TemporaryDirectory
import json
import struct
import xml.etree.ElementTree as ET
from next_combat_cards import classic_image
from engine_test_client import engine_requests
from dialogue import field, number
from next_combat_cards import classic_combat_card, life_motion


def fixture(src, version):
    src.mkdir()
    def write(file, data):
        (src / file).write_bytes(data)
    def member(name):
        stats = [7, 6, 7, 8, 6, 6, -1, 0, 0, 0, 1]
        return (field(name) + number(50001) + bytes(10) + number(2)
                + field("TEXT\r\n案内役") + number(12)*2 + bytes(20)
                + b"".join(map(number, stats)) + bytes(53)
                + number(1) + item + bytes(8) + number(1) + field("冒険者") + number(3))
    base = classic_combat_card(3, "薬", 2, life_motion(0, 1))
    item = (b"\x00" + base[1:5+len(field("薬"))] + number(50001)
            + base[9+len(field("薬")):-24] + number(5) + number(3)*2 + bytes(16))
    write("薬.wid", item)
    write("Environment.wyd", field(f"DATAVERSION_{version}") + b"\x01" + bytes(28+(version==11))
          + field("冒険\r\n訓練\r\n") + field("") + field("噂")
          + number(1) + field("薬") + number(2) + b"\x00"
          + number(1) + bytes(2) + field("薬") + field("") + b"\x02" + field("薬")
          + number(2) + number(1234) + field("東"))
    for label, name in [("東","リサ"),("西","ノア")]:
        write(label+".wpl",bytes(2)+field(src.name)+bytes(4)+field(name)+field(label)+number(310)+b"\x00")
        write(label+".wpt",b"\x1f\x00\x00\x00\x05"+bytes(4)+member(name)+bytes(4)+field(label)
              +number(1)+field("薬")+number(1)+b"\x01"+number(310)+bytes(5))
    write("待機.wch",bytes(2)+field("待機")+bytes(4)+b"\x02\x00"+field("")+bytes(16))
    write("待機.wcp",bytes(5)+member("待機"))
    album_stats = [8, 7, 6, 5, 4, 3, -4, 3, -2, 1, 0, -3, 2, -1]
    write("記録.wrm",bytes(2)+field("記録")+bytes(4)+b"\x02\x00"+bytes(6)
          +struct.pack("<14h", *album_stats)+bytes(4)
          +field("記録の説明")+number(1)+field("記録の称号")+number(2))


def run(root,version):
    src=root/f"風の宿{version}"
    fixture(src,version)
    inspect=dict(command="inspect_inn_import",source_path=str(src))
    original={p.name:p.read_bytes() for p in src.iterdir()}
    preview,=engine_requests(inspect)
    assert "result" in preview,preview
    view=preview["result"]
    assert view["format"]=="Classic" and view["version"]==version
    assert not view["warnings"] and view["cards"]==6,view
    dest=root/f"{version}.json"
    create=dict(command="import_inn",source_path=str(src),inn_path=str(dest),revision=view["revision"])
    imported,inventory=engine_requests(create,dict(command="inn_inventory",inn_path=str(dest)))
    assert "result" in imported,imported
    saved=json.loads(dest.read_bytes())
    assert saved["completion_stamps"]==["冒険","訓練"] and saved["gossips"]==["噂"]
    assert saved["party"]["members"][0]["name"]=="リサ" and saved["waiting_parties"][0]["name"]=="西"
    assert saved["shared_money"]==1234 and saved["party"]["money"]==310
    assert saved["album"][0]["coupons"]=={"記録の称号":2}
    assert saved["album"][0]["aptitudes"] == dict(
        physical=[8, 7, 6, 5, 4, 3], mental=[-4, 3, -2, 1, 0], enhance=[-3, 2, -1])
    assert saved["adventurers"][0]["name"]=="待機"
    assert saved["adventurers"][0]["source_profile"]["description"]=="案内役"
    inv=inventory["result"]
    assert [inv[k][0]["remaining_uses"] for k in ("storage","backpack")]==[2,1],inv
    assert inv["pockets"][0][0]["remaining_uses"]==3
    assert original=={p.name:p.read_bytes() for p in src.iterdir()}
    # Add a Classic skill with a real BMP (including trailing NUL bytes) and
    # an attached beast, alongside the three independent uses of the same item.
    skill = classic_combat_card(5, "技&術", 1, life_motion(0, 5), rarity=1, keycode="治療")
    skill = skill.replace(field("（なし）"), field("システム・回避.wav"), 1)
    image = classic_image()
    skill = skill[:1] + image + skill[5:-4] + number(2) + number(6)
    beast = classic_combat_card(6, "守護", 1, life_motion(0, 0, 2))
    split = 5 + len(field("守護"))
    beast = (b"\0" + beast[1:split] + number(50001) + beast[split+4:-4]
             + number(4) + number(0) + b"\0")
    old = original["薬.wid"] + bytes(8)
    expanded = original["薬.wid"] + number(1) + skill + number(1) + beast
    (src/"東.wpt").write_bytes(original["東.wpt"].replace(old, expanded))
    extra = root / f"extra{version}.json"
    inspection, = engine_requests(inspect)
    assert inspection["result"]["cards"] == 8, inspection
    created, = engine_requests(dict(create, revision=inspection["result"]["revision"], inn_path=str(extra)))
    folder = root / f"Py{version}"
    exported, = engine_requests(dict(command="export_py_inn", inn_path=str(extra),
                                      revision=created["result"]["revision"], destination_path=str(folder)))
    assert exported["result"]["cards"] == 8, exported
    check, = engine_requests(dict(inspect, source_path=str(folder)))
    assert check["result"]["cards"] == 8 and not check["result"]["warnings"], check
    album = ET.parse(folder/"Album/R000000.xml")
    assert album.find("Property/Ability/Mental").get("aggressive") == "-4"
    assert album.find("Property/Ability/Enhance").attrib == {"avoid": "-3", "resist": "2", "defense": "-1"}
    person = ET.parse(folder/"Adventurer/A000002.xml")
    props = person.find("SkillCards/SkillCard/Property")
    assert [props.findtext(k) for k in ("Name","Level","UseLimit","Premium","KeyCodes")] == ["技&術","2","6","Rare","治療"]
    assert props.findtext("SoundPath") == "システム・回避.wav"
    assert (folder/props.findtext("ImagePath")).read_bytes() == image[4:]
    assert person.findtext("BeastCards/BeastCard/Property/Attachment") == "True"
    assert person.findtext("ItemCards/ItemCard/Property/UseLimit") == "3"
    for location, uses in [(folder, "2"), (folder/"Party/P000000", "1")]:
        xml = ET.parse(next((location/"ItemCard").glob("*.xml")))
        limit = xml.find("Property/UseLimit")
        assert limit.text == uses and limit.get("max") == "3"
    (src/"東.wpt").write_bytes(original["東.wpt"])
    for file in ("西.wpl","西.wpt"):
        (src/file).write_bytes(original[file][:-1]+b"\x01")
        assert engine_requests(inspect)[0]["error_code"] == "inn.import_in_progress"
        (src/file).write_bytes(original[file])
    (src/"東.wpt").write_bytes(original["東.wpt"][:-5])
    assert "error" in engine_requests(inspect)[0]


if __name__ == "__main__":
    with TemporaryDirectory() as d:
        for v in (10,11):
            run(Path(d),v)
    print("Classic DATAVERSION_10 and 11 migration passed")
