"""Inventory keycodes: Classic, NEXT, WSN, stock/pocket views and mutation responses."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from engine_test_client import engine_requests
from inn_management import inn_requests
from next_combat_cards import card, classic_combat_card, life_motion
from skill_roundtrip import NAME, skill_wid
from card_disposal import wsn_item


def fixture(root, path):
    classic = dict(kind="classic_item", id=1, name="Classic", quantity=1, origin=str(root),
                   classic_wid=list(classic_combat_card(3, "Classic", 2, life_motion(0,0,2), keycode="古い扉", card_id=1)))
    nxt = dict(kind="next_item", id=2, name="NEXT", quantity=1, origin=str(root),
               next_wid=list(card(root,3,2,"NEXT",1,life_motion(0,5),keycodes=("新しい扉","解除"))))
    wsn = wsn_item(root,3,"WSN",quantity=1)
    wsn["wsn"]["xml"] = wsn["wsn"]["xml"].replace("</Property>", "<KeyCodes>解錠\n灯火</KeyCodes></Property>")
    empty = wsn_item(root,4,"Empty",quantity=1)
    skill = dict(kind="next_skill", id=1, name=NAME, origin=str(root), next_wid=list(skill_wid(root.name,keycode="手当")))
    beast = dict(kind="next_beast", id=5, name="Beast", quantity=1, origin=str(root),
                 next_wid=list(card(root,6,5,"Beast",1,life_motion(0,5),uses=0,keycodes=("精霊",))))
    pocket = dict(name="冒険者",level=6,coupons={},
                  items=[{k:v for k,v in nxt.items() if k!="kind"}],
                  skills=[{k:v for k,v in skill.items() if k!="kind"}],
                  next_attachments=[beast["next_wid"]])
    data = dict(format="reiwa-cardwirth-inn",version=8,name="キーコードの宿",
                party=dict(money=100,backpack=[classic,nxt,wsn,empty,skill,beast],members=[pocket]),
                shared_money=0,storage=[classic,nxt,wsn,empty],adventurers=[],gossips=[],completion_stamps=[],last_adventurer_id=0)
    path.write_text(json.dumps(data,ensure_ascii=False),encoding="utf8")


def main(root):
    path=root/"inn.json"
    fixture(root,path)
    before=path.read_bytes()
    q=inn_requests(path)
    reply=q("inn_inventory")
    assert "result" in reply,reply
    v=reply["result"]
    def codes(rows):
        return {r["name"]:r.get("keycodes") for r in rows}
    expected={"Classic":["古い扉"],"NEXT":["新しい扉","解除"],"WSN":["解錠","灯火"],"Empty":[]}
    assert codes(v["backpack"])==expected | {NAME:["手当"],"Beast":["精霊"]},v["backpack"]
    assert codes(v["storage"])==expected,v["storage"]
    assert codes(v["pockets"][0])=={"NEXT":["新しい扉","解除"],NAME:["手当"],"Beast":["精霊"]},v["pockets"]
    assert before==path.read_bytes()
    # The mutation response includes equivalent card metadata, so filtering
    # continues without a separate query or stale inventory.
    result=q("inn_move_storage_cards",revision=v["revision"],source="storage",
             moves=[dict(kind="item",card_index=2,quantity=1)])["result"]
    assert [r["keycodes"] for r in result["backpack"] if r["name"]=="WSN"]==[["解錠","灯火"]]*2
    assert "WSN" not in codes(result["storage"])

    # A read-only adventure inventory uses the same builder and never exposes
    # shared stock. Its keycodes survive opening the scenario.
    scenario=root/"scenario"
    scenario.mkdir()
    (scenario/"Summary.xml").write_text('<Summary dataVersion="4"><Property><Name>Probe</Name><Author>Test</Author><StartAreaId>1</StartAreaId></Property></Summary>',encoding="utf8")
    (scenario/"Area").mkdir()
    (scenario/"Area"/"01.xml").write_text('<Area><Property><Id>1</Id><Name>Probe</Name></Property></Area>',encoding="utf8")
    started, inv=engine_requests(dict(command="start",path=str(scenario/"Summary.xml"),inn_path=str(path)),dict(command="adventure_inventory"))
    assert "result" in started,started
    assert "result" in inv,inv
    assert codes(inv["result"]["backpack"])==codes(result["backpack"])
    assert codes(inv["result"]["pockets"][0])==codes(result["pockets"][0])
    assert "storage" not in inv["result"]

if __name__=="__main__":
    with TemporaryDirectory() as temp:
        main(Path(temp))
    print("Classic/NEXT/WSN inventory keycodes: PASS")
