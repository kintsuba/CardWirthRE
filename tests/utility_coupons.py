"""Exercise explicit utility-only coupon editing of registered/party adventurers."""
import json
from pathlib import Path
import tempfile
from engine_test_client import engine_requests
from coupon_roundtrip import next_node, write_next_area, write_summary


def check(directory):
    path = directory / "inn.json"
    coupons = {"達成": 1, "＿秘密": -1, "＠ＥＰ": 4, "＿♂": 0, "＿若者": 0,
               "＿標準型": 0, "＿秀麗": 0, "＿１": 0, "：毒": 2, "；時限": 1, ":time": 1, ";time2": 2,
               "＠レベル原点": 1, "次の称号": 2}
    order = ["＿秘密", "達成", "＠ＥＰ", "達成", "：毒", "次の称号"]
    order += [name for name in coupons if name not in order]
    profile = dict(sex="男性", age="若者", aptitude="標準型", traits=["秀麗"], portrait=None)
    members = [
        dict(name="甲", level=1, coupons=coupons, coupon_order=order,
             registration=dict(id=1, profile=profile)),
        dict(name="乙", level=1, coupons={"乙称号": 0}),
    ]
    waiting = dict(name="丙", level=1, coupons={"待機称号": 2}, registration=dict(id=2, profile=profile))
    path.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7, name="称号検証の宿",
        party=dict(money=120, backpack=[], members=members), adventurers=[waiting], shared_money=3000,
        last_adventurer_id=2), ensure_ascii=False), encoding="utf8")
    def req(command, **fields):
        return engine_requests(dict(command=command, inn_path=str(path), **fields))[0]
    first = req("inn_get")["result"]
    assert first["supports_coupon_editor"]
    rev = first["revision"]
    details = first["members"][0]["details"]
    assert set(details["titles"]) == {"達成", "次の称号"}, details
    assert "debug_details" not in details
    assert "debug_details" not in req("inn_get", numeric_display="numeric")["result"]["members"][0]["details"]
    debug = req("inn_get", numeric_display="debug")["result"]["members"][0]["details"]
    assert debug["titles"] == details["titles"]
    assert debug["debug_details"]["titles"] == [name for name in order if not name.startswith("＠")]

    def list_for(revision=rev, **kw):
        return req("inn_coupon_list", revision=revision, utility_mode=True, **kw)
    def edit(action, name, revision, slot=0, **kw):
        return req("inn_edit_coupon", revision=revision, utility_mode=True, member_slot=slot,
                   coupon_action=action, coupon_name=name, **kw)
    rows = list_for(member_slot=0)["result"]["coupons"]
    assert rows == [dict(name="＿秘密", value=-1, hidden=True, count=1),
                    dict(name="達成", value=1, hidden=False, count=2),
                    dict(name="次の称号", value=2, hidden=False, count=1)], rows
    original = path.read_bytes()
    for fields in (dict(revision=rev), dict(revision=rev, utility_mode=False), dict(revision="stale", utility_mode=True)):
        assert "error" in req("inn_coupon_list", member_slot=0, **fields)
    for target in (dict(member_slot=9), dict(adventurer_id=1), dict(member_slot=0, adventurer_id=2)):
        assert "error" in list_for(**target)
    assert "error" in req("inn_edit_coupon", revision=rev, member_slot=0, coupon_action="delete", coupon_name="達成")
    for protected in ("＠ＥＰ", "＠レベル原点", "@sys", "＿１", "＿６", "＿♀", "＿若者", "＿英明型", "＿秀麗", "＿冷静沈着", "＿消滅予約", "＿死亡",
                      "：毒", "；時限", ":temp", ";temp", "\n", "　", "あ"*100):
        assert "error" in edit("add", protected, rev, coupon_value=0), protected
        if protected in coupons:
            assert "error" in edit("delete", protected, rev), protected
    for action,name,fields in (("add","達成",{"coupon_value":2}), ("set","not found",{"coupon_value":2}),
                               ("delete","not found",{}), ("set","達成",{"coupon_value":10000}),
                               ("set","達成",{"coupon_value":0.5}), ("delete","達成",{"coupon_value":0})):
        assert "error" in edit(action,name,rev,**fields)
    assert path.read_bytes() == original
    changed = edit("set", "達成", rev, coupon_value=-9999)["result"]
    assert changed["revision"] != rev
    saved = json.loads(path.read_bytes())
    after = saved["party"]["members"][0]
    assert after["coupon_order"] == order
    assert after["coupons"]["達成"] == -9999
    assert after["coupons"]["＠ＥＰ"] == 4 and after.get("level", 1) == 1
    assert "error" in edit("delete", "達成", rev)
    rev = changed["revision"]
    noop = path.read_bytes()
    assert edit("set", "達成", rev, coupon_value=-9999)["result"]["revision"] == rev
    assert path.read_bytes() == noop
    added = edit("add", "＿口調：丁寧", rev, coupon_value=9999)["result"]
    rev = added["revision"]
    assert json.loads(path.read_bytes())["party"]["members"][0]["coupon_order"] == order + ["＿口調：丁寧"]
    deleted = edit("delete", "達成", rev)["result"]
    rev = deleted["revision"]
    after = json.loads(path.read_bytes())["party"]["members"][0]
    assert "達成" not in after["coupons"] and "達成" not in after["coupon_order"]
    assert after["coupon_order"] == [name for name in order if name != "達成"] + ["＿口調：丁寧"]
    assert after.get("level", 1) == 1 and after["coupons"]["＠ＥＰ"] == 4
    waiting = req("inn_edit_coupon", adventurer_id=2, revision=rev, utility_mode=True,
        coupon_action="set", coupon_name="待機称号", coupon_value=4)["result"]
    rev = waiting["revision"]
    assert req("inn_coupon_list", adventurer_id=2, revision=rev, utility_mode=True)["result"]["coupons"][0]["value"] == 4
    before = path.read_bytes()
    for close, eid in (("inn_edit_discard", "0"*32), ("inn_edit_commit", "1"*32)):
        opened = req("inn_edit_begin", revision=rev, edit_id=eid)
        assert "result" in opened, opened
        # Editing copies are private and have independent revisions.
        changed = req("inn_edit_coupon", member_slot=1, revision=rev, edit_id=eid, utility_mode=True,
                      coupon_action="add", coupon_name="手動編集", coupon_value=0)["result"]
        assert path.read_bytes() == before
        assert "手動編集" not in req("inn_get")["result"]["members"][1]["details"]["titles"]
        list_reply = req("inn_coupon_list", member_slot=1, revision=changed["revision"], edit_id=eid, utility_mode=True)
        assert any(row["name"] == "手動編集" for row in list_reply["result"]["coupons"])
        closed = req(close, revision=changed["revision"], edit_id=eid)
        assert "result" in closed, closed
        if close == "inn_edit_discard":
            assert path.read_bytes() == before
        else:
            assert "手動編集" in req("inn_get")["result"]["members"][1]["details"]["titles"]
            rev = req("inn_get")["result"]["revision"]

    folder = directory / "シナリオ"
    write_summary(folder, 70000, "称号編集を禁止する")
    write_next_area(folder, next_node(0))
    fields = dict(inn_path=str(path), revision=rev, member_slot=0, utility_mode=True)
    started, denied_read, denied_write, debug_view, public_view, saved = engine_requests(
        dict(command="start", path=str(folder / "Summary.wsm"), inn_path=str(path)),
        dict(command="inn_coupon_list", **fields),
        dict(command="inn_edit_coupon", **fields, coupon_action="set", coupon_name="次の称号", coupon_value=7),
        dict(command="inspect_member", member_slot=0, numeric_display="debug"),
        dict(command="inspect_member", member_slot=0, numeric_display="numeric"),
        dict(command="suspend"),
    )
    assert "result" in started and "result" in saved
    assert "active adventure" in denied_read["error"] and "active adventure" in denied_write["error"]
    assert "＿秘密" in debug_view["result"]["details"]["debug_details"]["titles"]
    assert "debug_details" not in public_view["result"]["details"]
    rev = req("inn_get")["result"]["revision"]
    before = path.read_bytes()
    assert "saved NEXT adventure" in list_for(revision=rev, member_slot=0)["error"]
    assert "saved NEXT adventure" in edit("set", "次の称号", rev, coupon_value=7)["error"]
    assert path.read_bytes() == before


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        check(Path(temp))
    print("Utility coupon editor: protections, order, duplicates, growth, transactions, active and suspended adventure, debug display passed")
