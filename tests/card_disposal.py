"""Single-card disposal: exact prices, protected cards, revision/quote guards and edit persistence."""
import json
import struct
from pathlib import Path
from tempfile import TemporaryDirectory

from engine_test_client import engine_requests
from inn_management import inn_requests
from next_combat_cards import card, classic_combat_card, life_motion
from coupon_roundtrip import next_text, next_node, write_summary, write_next_area
from skill_roundtrip import NAME, skill_wid


def wsn_item(root, ident, name, *, price=101, rarity="Normal", uses=2, maximum=3,
             quantity=1, old=False, star=0, remaining=None):
    xml = ('<ItemCard dataVersion="4"><Property'+(' versionHint="1.28"' if old else '')+'>'
           f'<Id>{ident}</Id><Name>{name}</Name><Description>試験</Description>'
           f'<Premium>{rarity}</Premium><UseLimit max="{maximum}">{uses}</UseLimit>'
           + (f'<Price>{price}</Price>' if price is not None else "") + f'<Star>{star}</Star>'
           '</Property></ItemCard>')
    result = dict(kind="classic_item", id=ident, name=name, quantity=quantity,
                  origin=str(root / "removed-source"), wsn=dict(xml=xml, image=[], materials={"files":{"Shared.wav":[1,2,3]}}))
    if remaining is not None:
        result["remaining_uses"] = remaining
    return result


def classic_item(root, ident, name, *, price=102, uses=2, maximum=3, rarity=1, quantity=1):
    raw = classic_combat_card(3,name,2,life_motion(0,0,2),card_id=ident,rarity=rarity)
    raw = raw[:-24]+struct.pack("<IIIiii",uses,maximum,price,0,0,0)
    return dict(kind="classic_item",id=ident,name=name,quantity=quantity,origin=str(root),classic_wid=list(raw))


def next_item(root, ident, name, *, price=102, uses=2, maximum=3, rarity=1):
    raw=bytearray(card(root,3,ident,name,1,life_motion(0,5)))
    raw[raw.rindex(next_text(root.name)+next_text("令和版CardWirth"))-2]=rarity
    raw[-7:]=bytes([0,uses,maximum,price,0,0,0])
    return dict(kind="next_item",id=ident,name=name,quantity=1,origin=str(root),next_wid=list(raw))


def fixture(root, path):
    member=dict(name="旅人",level=6,coupons={},items=[{k:v for k,v in item.items() if k!="kind"} for item in (classic_item(root,7,"所有薬"),wsn_item(root,8,"所有破棄"))],
                skills=[dict(id=1,name=NAME,origin=str(root),next_wid=list(skill_wid(root.name)[:-1]+b"\0"),learned=True)])
    skill=dict(kind="next_skill",id=1,name=NAME,origin=str(root),next_wid=list(skill_wid(root.name)))
    permanent=dict(kind="next_beast",id=3,name="相棒",quantity=1,origin=str(root),next_wid=list(card(root,6,3,"相棒",1,life_motion(0,5),uses=0)))
    temporary=dict(kind="next_beast",id=4,name="一時召喚",quantity=1,origin=str(root),next_wid=list(card(root,6,4,"一時召喚",1,life_motion(0,5))))
    data=dict(format="reiwa-cardwirth-inn",version=8,name="売却検証",
              party=dict(money=120,backpack=[
                  wsn_item(root,1,"薬草",price=101,quantity=3,uses=3,remaining=2),
                  wsn_item(root,2,"薬草",price=101,remaining=1),
                  next_item(root,11,"NEXTレア"),
                  wsn_item(root,3,"プレミア",rarity="Premium"),
                  wsn_item(root,4,"スター",star=1),
                  wsn_item(root,5,"不明価格",price=None),
                  wsn_item(root,6,"不明レア度",rarity="Unknown"),
                  wsn_item(root,7,"旧版レア",price=102,rarity="Rare",old=True),
                  wsn_item(root,8,"無限",price=101,uses=0,maximum=0),
                  wsn_item(root,9,"0価格",price=0,uses=0,maximum=0),
                  skill,permanent,temporary
              ],members=[member]),shared_money=200,
              storage=[classic_item(root,9,"保管薬",quantity=3),wsn_item(root,12,"置場の破棄")],
              adventurers=[],gossips=[],completion_stamps=[],last_adventurer_id=0)
    path.write_text(json.dumps(data,ensure_ascii=False),encoding="utf8")


def main(root):
    path=root/"inn.json"
    fixture(root,path)
    q=inn_requests(path)
    view=lambda **kw: q("inn_inventory",**kw)["result"]
    def dispose(v,source,index,kind="item",action="sell",slot=None,**extra):
        rows=v["pockets"][slot] if source=="member" else v[source]
        row=next(r for r in rows if r["index"]==index and r["kind"]==kind)
        request=dict(revision=v["revision"],source=source,card_index=index,kind=kind,action=action)
        if slot is not None: request["member_slot"]=slot
        if action=="sell":
            offer=row["disposal"]["sell"]
            request.update(expected_amount=offer.get("amount",0),expected_account=offer.get("account","money"))
        request.update(extra)
        return q("inn_dispose_card",**request)
    v=view()
    rows=v["backpack"]
    assert [r["disposal"]["sell"].get("amount") for r in rows]==[33,16,50,None,None,None,None,34,50,0,300,500,None],rows
    assert [rows[i]["disposal"]["sell"]["reason"] for i in (3,4,5,6,12)]==["premium","starred","unknown_price","unknown_metadata","temporary_beast"]
    assert rows[12]["disposal"]["discard"]["allowed"]
    assert v["pockets"][0][0]["disposal"]["discard"]["reason"]=="learned"
    original=path.read_bytes()
    for row in (3,4,6,12):
        kind=rows[row]["kind"]
        assert dispose(v,"backpack",row,kind)["error_code"]=="inventory.disposal_blocked"
    assert "error" in dispose(v,"member",0,"skill",action="discard",slot=0)
    assert "error" in dispose(v,"backpack",0,expected_amount=99)
    assert dispose(v,"backpack",0,expected_account="shared_money")["error_code"]=="inventory.disposal_quote_changed"
    assert "error" in dispose(v,"backpack",0,quantity=2)
    assert "error" in dispose(v,"backpack",0,member_slot=0)
    assert "error" in dispose(v,"backpack",0,action="discard",expected_amount=0)
    assert path.read_bytes()==original
    # Same-name rows, remaining uses, stock quantities, source-independent XML.
    sold=dispose(v,"backpack",0)["result"]
    assert sold["money"]==153 and sold["shared_money"]==200
    assert sold["backpack"][0]["quantity"]==2 and sold["backpack"][0]["remaining_uses"]==2 and sold["backpack"][1]["remaining_uses"]==1
    assert all(c["wsn"]["materials"]["files"]["Shared.wav"]==[1,2,3] for c in json.loads(path.read_bytes())["party"]["backpack"][:2])
    assert dispose(v,"backpack",0)["error_code"]=="inn.conflict"
    v=dispose(sold,"backpack",0,action="discard")["result"]
    assert v["money"]==153 and v["backpack"][0]["quantity"]==1
    v=dispose(v,"member",0,slot=0)["result"]
    assert v["money"]==203 and next(r for r in v["pockets"][0] if r["kind"]=="item")["name"]=="所有破棄"
    v=dispose(v,"member",0,slot=0,action="discard")["result"]
    assert v["money"]==203 and all(r["kind"]!="item" for r in v["pockets"][0])
    v=dispose(v,"storage",0)["result"]
    assert v["money"]==253 and v["storage"][0]["quantity"]==2
    v=dispose(v,"storage",0,action="discard")["result"]
    assert v["money"]==253 and v["storage"][0]["quantity"]==1
    assert view()==v
    lock=path.with_name("."+path.name+".lock")
    lock.unlink(missing_ok=True); lock.mkdir()
    unchanged=path.read_bytes()
    try:
        assert dispose(v,"storage",0)["error_code"]=="inventory.disposal_write"
        assert path.read_bytes()==unchanged
    finally: lock.rmdir()
    for ident, commit in (("1"*32,False),("2"*32,True)):
        before=path.read_bytes(); actual=view()
        q("inn_edit_begin",revision=actual["revision"],edit_id=ident)["result"]
        staged=dispose(view(edit_id=ident),"storage",0,edit_id=ident)["result"]
        assert staged["money"]==actual["money"]+50 and path.read_bytes()==before
        ended=q("inn_edit_commit" if commit else "inn_edit_discard",revision=staged["revision"],edit_id=ident)["result"]
        assert ended["closed"]
        if commit:
            assert view()["money"]==303 and view()["storage"][0]["name"]=="置場の破棄"
        else:
            assert path.read_bytes()==before and view()==actual
    v=view()
    # Money ceiling: do not silently lose a portion of sale value.
    data=json.loads(path.read_bytes());data["party"]["money"]=9_999_999-32
    path.write_text(json.dumps(data),encoding="utf8"); v=view(); before=path.read_bytes()
    assert v["backpack"][0]["disposal"]["sell"]["reason"]=="money_limit"
    assert "error" in dispose(v,"backpack",0) and path.read_bytes()==before
    data["party"]["money"]=9_999_999-33;path.write_text(json.dumps(data),encoding="utf8")
    v=dispose(view(),"backpack",0)["result"]
    assert v["money"]==9_999_999 and v["backpack"][0]["name"]=="薬草" and v["backpack"][0]["remaining_uses"]==1
    # 0 SP may be sold at the limit.
    zero=next(r for r in v["backpack"] if r["name"]=="0価格")
    assert dispose(v,"backpack",zero["index"])["result"]["money"]==9_999_999
    # Unreadable terms and temporary beasts can still be discarded where safe.
    v=view(); temp=next(r for r in v["backpack"] if r["name"]=="一時召喚")
    current=dispose(v,"backpack",temp["index"],"beast",action="discard")["result"]
    assert all(r["name"]!="一時召喚" for r in current["backpack"])
    # Existing active/adventure checkpoint gates are shared with card moves.
    folder=root/"active"; write_summary(folder,70000,"中断");write_next_area(folder,next_node(0))
    req=dict(command="inn_dispose_card",inn_path=str(path),revision=current["revision"],source="storage",kind="item",card_index=0,action="discard")
    started, blocked, suspended=engine_requests(dict(command="start",path=str(folder/"Summary.wsm"),inn_path=str(path)),req,dict(command="suspend"))
    assert "result" in started and blocked["error_code"]=="inventory.disposal_active" and suspended["result"]["phase"]=="suspended"
    v=view(); before=path.read_bytes()
    assert v["storage"][0]["disposal"]["discard"]["reason"]=="suspended"
    assert dispose(v,"storage",0,action="discard")["error_code"]=="inventory.disposal_blocked"
    assert path.read_bytes()==before
    # Separate empty party fixture: card placement still supports liquidation.
    path2=root/"empty.json"; fixture(root,path2)
    empty=json.loads(path2.read_bytes()); empty["party"]=dict(money=0,backpack=[],members=None)
    path2.write_text(json.dumps(empty),encoding="utf8"); q=inn_requests(path2)
    v=view(); assert v["storage"][0]["disposal"]["sell"]["account"]=="shared_money"
    v=dispose(v,"storage",0)["result"]
    assert v["shared_money"]==250 and v["money"]==0 and v["storage"][0]["quantity"]==2
    v=dispose(v,"storage",0,action="discard")["result"]
    assert v["shared_money"]==250 and v["storage"][0]["quantity"]==1 and view()==v
    # Non-item fixed prices, and removal of a binary attachment must also
    # remove the corresponding retained material entry, not its neighbour.
    path3=root/"nonitems.json";fixture(root,path3)
    data=json.loads(path3.read_bytes());members=data["party"]["members"]
    members[0]["skills"][0]["learned"]=False
    members[0]["skills"][0]["next_wid"]=list(skill_wid(root.name))
    members[0]["classic_attachments"]=[list(classic_combat_card(6,"古典相棒",1,life_motion(0,0,2)))]
    members[0]["next_attachments"]=[list(card(root,6,5,"NEXT相棒",1,life_motion(0,5),uses=0))]
    members[0]["binary_attachment_materials"]={
        "classic":[{"files":{"Unique.wav":[10]}}],
        "next":[{"files":{"Unique.wav":[20]}}]}
    path3.write_text(json.dumps(data),encoding="utf8");q=inn_requests(path3);v=view()
    v=dispose(v,"member",0,"skill",slot=0)["result"]
    assert v["money"]==420 and all(r["kind"]!="skill" for r in v["pockets"][0])
    v=dispose(v,"member",0,"beast",slot=0)["result"]
    assert v["money"]==920
    member=json.loads(path3.read_bytes())["party"]["members"][0]
    assert not member.get("classic_attachments")
    assert member["binary_attachment_materials"]["next"]==[{"files":{"Unique.wav":[20]}}]
    v=dispose(v,"member",0,"beast",slot=0,action="discard")["result"]
    assert v["money"]==920 and all(r["kind"]!="beast" for r in v["pockets"][0])
    # An item with an authored remaining count zero but maximum >0 has
    # zero sale value; it is not the unlimited-use max=0 case.
    data=json.loads(path3.read_bytes());data["party"]["backpack"]=[classic_item(root,22,"使用済",uses=0,maximum=3)]
    path3.write_text(json.dumps(data),encoding="utf8"); v=view()
    assert v["backpack"][0]["disposal"]["sell"]["amount"]==0
    assert dispose(v,"backpack",0)["result"]["money"]==920


if __name__=="__main__":
    with TemporaryDirectory() as folder:
        main(Path(folder))
    print("Card disposal exact prices, protection, revisions, edit/rollback, money limits and persistence passed")
