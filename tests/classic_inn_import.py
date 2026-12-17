
"""Classic inn migration fixtures. No distributed game data required."""
from pathlib import Path
from tempfile import TemporaryDirectory
import json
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
    write("記録.wrm",bytes(2)+field("記録")+bytes(4)+b"\x02\x00"+bytes(38)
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
    assert saved["adventurers"][0]["name"]=="待機"
    assert saved["adventurers"][0]["source_profile"]["description"]=="案内役"
    inv=inventory["result"]
    assert [inv[k][0]["remaining_uses"] for k in ("storage","backpack")]==[2,1],inv
    assert inv["pockets"][0][0]["remaining_uses"]==3
    assert original=={p.name:p.read_bytes() for p in src.iterdir()}
    for file in ("西.wpl","西.wpt"):
        (src/file).write_bytes(original[file][:-1]+b"\x01")
        assert "冒険" in engine_requests(inspect)[0]["error"]
        (src/file).write_bytes(original[file])
    (src/"東.wpt").write_bytes(original["東.wpt"][:-5])
    assert "error" in engine_requests(inspect)[0]


if __name__ == "__main__":
    with TemporaryDirectory() as d:
        for v in (10,11):
            run(Path(d),v)
    print("Classic DATAVERSION_10 and 11 migration passed")
