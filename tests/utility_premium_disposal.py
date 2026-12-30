"""A premium discard is exceptional, explicit, revisioned, and never a sale."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from card_disposal import wsn_item, classic_item, next_item
from engine_test_client import engine_requests
from inn_management import inn_requests
from coupon_roundtrip import write_summary, write_next_area, next_node


def run(root):
    path = root / "inn.json"
    member_skill = dict(id=10, name="Learned premium", origin=str(root), next_wid=[], learned=True,
                        wsn=dict(image=[], xml='<SkillCard dataVersion="4"><Property><Id>10</Id>'
                            '<Name>Learned premium</Name><Level>1</Level><Premium>Premium</Premium>'
                            '</Property></SkillCard>'))
    member_item = {k: v for k, v in wsn_item(root, 9, "Member premium", rarity="Premium").items() if k != "kind"}
    data = dict(format="reiwa-cardwirth-inn", version=8, name="Utility disposal",
        party=dict(money=123, backpack=[
            wsn_item(root, 1, "Stack premium", rarity="Premium", quantity=2),
            wsn_item(root, 2, "Star premium", rarity="Premium", star=1),
            wsn_item(root, 3, "Unknown", rarity="Unknown"),
            classic_item(root, 4, "Classic premium", rarity=2),
            next_item(root, 5, "NEXT premium", rarity=2),
        ], members=[dict(name="Member", level=6, coupons={}, items=[member_item], skills=[member_skill])]),
        shared_money=456, storage=[wsn_item(root, 6, "Storage premium", rarity="Premium", quantity=2)],
        adventurers=[], gossips=[], completion_stamps=[], last_adventurer_id=0)
    path.write_text(json.dumps(data), encoding="utf8")
    q = inn_requests(path)
    def inventory(**kw):
        return q("inn_inventory", **kw)["result"]
    def request(view, source, index=0, kind="item", action="discard", **kw):
        return dict(command="inn_dispose_card", inn_path=str(path), revision=view["revision"],
                    source=source, kind=kind, card_index=index, action=action, **kw)
    def send(req):
        return engine_requests(req)[0]
    def protected(view, source, index=0, kind="item", **kw):
        result=send(request(view, source, index, kind, **kw))
        assert result["error_code"] == "inventory.disposal_blocked", result

    view = inventory()
    before = path.read_bytes()
    for row in [view["backpack"][i] for i in (0,3,4)] + [view["storage"][0], next(r for r in view["pockets"][0] if r["kind"]=="item")]:
        assert row["disposal"]["utility_discard"] is True, row
        assert row["disposal"]["sell"] == row["disposal"]["discard"] == dict(allowed=False, reason="premium")
    for row in [view["backpack"][i] for i in (1,2)] + [next(r for r in view["pockets"][0] if r["kind"]=="skill")]:
        assert row["disposal"]["discard"]["allowed"] is False and not row["disposal"].get("utility_discard"), row
    protected(view, "backpack", 0)
    protected(view, "backpack", 0, allow_premium_discard=False)
    protected(view, "backpack", 0, numeric_display="debug")
    protected(view, "backpack", 1, allow_premium_discard=True)
    protected(view, "backpack", 2, allow_premium_discard=True)
    protected(view, "member", 0, "skill", member_slot=0, allow_premium_discard=True)
    for bad in ("yes", 1, None):
        assert send(request(view, "backpack", 0, allow_premium_discard=bad))["error_code"] == "inventory.disposal_invalid"
    assert send(request(view,"backpack",0,action="sell",allow_premium_discard=True,expected_account="money",expected_amount=0))["error_code"] == "inventory.disposal_invalid"
    protected(view,"backpack",0,action="sell",expected_account="money",expected_amount=50,numeric_display="debug")
    assert before == path.read_bytes()
    # Discard one, preserve other copies, balances and stored materials.
    current = send(request(view,"backpack",0,allow_premium_discard=True))["result"]
    assert (current["money"], current["shared_money"]) == (123,456)
    assert current["backpack"][0]["quantity"] == 1
    assert json.loads(path.read_bytes())["party"]["backpack"][0]["wsn"]["materials"] == data["party"]["backpack"][0]["wsn"]["materials"]
    assert send(request(view,"backpack",0,allow_premium_discard=True))["error_code"] == "inn.conflict"
    current = send(request(current,"backpack",0,allow_premium_discard=True))["result"]
    assert current["backpack"][0]["name"] == "Star premium"
    # Both binary formats retain ordinary premium protection without opt-in.
    for name in ("Classic premium","NEXT premium"):
        row=next(r for r in current["backpack"] if r["name"] == name)
        protected(current,"backpack",row["index"])
        current=send(request(current,"backpack",row["index"],allow_premium_discard=True))["result"]
    current=send(request(current,"member",member_slot=0,allow_premium_discard=True))["result"]
    assert all(r["kind"] != "item" for r in current["pockets"][0])
    assert (current["money"],current["shared_money"]) == (123,456)
    # Transaction behavior is identical to other inn edits.
    for edit_id, commit in (("1"*32,False),("2"*32,True)):
        before=path.read_bytes(); actual=inventory()
        q("inn_edit_begin",revision=actual["revision"],edit_id=edit_id)["result"]
        staged=send(request(inventory(edit_id=edit_id),"storage",allow_premium_discard=True,edit_id=edit_id))["result"]
        assert staged["storage"][0]["quantity"]==1 and path.read_bytes()==before
        assert (staged["money"],staged["shared_money"])==(123,456)
        assert q("inn_edit_commit" if commit else "inn_edit_discard",revision=staged["revision"],edit_id=edit_id)["result"]["closed"]
        assert inventory()["storage"][0]["quantity"]==(1 if commit else 2)
    # Active/suspended adventure guards apply even with explicit opt-in.
    folder=root/"active";write_summary(folder,70000,"Test");write_next_area(folder,next_node(0))
    current=inventory(); discard=request(current,"storage",allow_premium_discard=True)
    started,blocked,suspended=engine_requests(dict(command="start",path=str(folder/"Summary.wsm"),inn_path=str(path)),discard,dict(command="suspend"))
    assert "result" in started and blocked["error_code"]=="inventory.disposal_active" and suspended["result"]["phase"]=="suspended"
    current=inventory(); before=path.read_bytes()
    assert not current["storage"][0]["disposal"].get("utility_discard")
    protected(current,"storage",allow_premium_discard=True)
    assert before==path.read_bytes()
    # No party: storage is still valid; no currency changes.
    data["party"]=dict(money=0,backpack=[],members=None)
    path=root/"empty.json";path.write_text(json.dumps(data),encoding="utf8");q=inn_requests(path)
    current=inventory()
    current=send(request(current,"storage",allow_premium_discard=True))["result"]
    assert current["storage"][0]["quantity"]==1
    assert current["money"]==0 and current["shared_money"]==456


if __name__ == "__main__":
    with TemporaryDirectory() as temp:
        run(Path(temp))
    print("Premium discard remains guarded, revisioned and zero-SP in utility mode")
