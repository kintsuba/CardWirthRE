"""Read-only adventurer profiles and authored pocket data, without hidden statistics."""
import json
from pathlib import Path
import tempfile

from coupon_roundtrip import write_classic_area, write_summary
from dialogue import message, node
from jpdc_checkpoint import make_inn
from next_combat_cards import card, life_motion
from script_wait import Client


def check(root):
    inn = root / "inn.json"
    scenario = root / "作者の作品"
    write_summary(scenario, 40000, "Inspector")
    later = message("", "Hidden")
    write_classic_area(scenario, message("", "Shown", [node(50, "", [later], b"")]))
    make_inn(inn)
    save = json.loads(inn.read_bytes())
    member = save["party"]["members"][0]
    member["registration"] = {"id": 1, "profile": {"sex":"女性","age":"若者","aptitude":"豪傑型","traits":[],"portrait":"portrait.png"}}
    member["coupons"] = {"称号":4, "＿内部":1, "：役割":1, "＠ＥＰ":12, "@private":8}
    member["items"] = [{
        "id":1, "name":"傷薬", "quantity":1, "origin":str(root / "not returned"),
        "next_wid":list(card(scenario, 3, 1, "傷薬", 2, life_motion(0, 2))),
    }]
    save["last_adventurer_id"] = 2
    standby = dict(member, name="Standby", registration={"id":2})
    save["adventurers"] = [standby]
    inn.write_text(json.dumps(save, ensure_ascii=False), encoding="utf8")
    before = inn.read_bytes()
    cfg = dict(inn_path=str(inn))
    with Client() as c:
        def check_read(result):
            details = result["details"]
            assert details["titles"] == ["称号"] and details["ep"] == 12
            assert not any(x in details for x in ("hp", "max_hp", "physical", "mental", "coupons"))
            pocket, = result["cards"]
            assert pocket["name"] == "傷薬" and pocket["scenario"] == "作者の作品"
            assert pocket["author"] == "令和版CardWirth"
            assert "確認用" in pocket["description"] and "origin" not in pocket
        found = c.result("inn_inspect_member", member_slot=0, **cfg)
        assert found["details"]["sex"] == "女性" and found["details"]["portrait"] == "portrait.png"
        check_read(found)
        found = c.result("inn_inspect_member", adventurer_id=2, **cfg)
        assert found["details"]["name"] == "Standby" and "portrait" not in found["details"]
        check_read(found)
        opened = c.result("start", path=str(scenario / "Summary.wsm"), **cfg)
        assert opened["members"][0]["details"]["titles"] == ["称号"]
        found = c.result("inspect_member", member_slot=0)
        assert found["details"]["conditions"] == []
        check_read(found)
        assert "error" in c.send("inspect_member", member_slot=99)
        hidden = c.result("choose", id=0)
        assert "details" not in hidden["members"][0]
        assert "error" in c.send("inspect_member", member_slot=0)
    assert inn.read_bytes() == before


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temporary:
        check(Path(temporary))
    print("Member and pocket inspector protects hidden details and leaves save data unchanged.")
