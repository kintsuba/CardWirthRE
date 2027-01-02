"""Exercise the inn management protocol across process restarts."""

import json
from pathlib import Path
import tempfile

from coupon_roundtrip import CHOOSE, next_message, next_node, write_next_area, write_summary
from engine_test_client import engine_requests


def card_rows(rows):
    return [{k:v for k,v in row.items() if k!="disposal"} for row in rows]


def storage_after_dissolve(actual, expected):
    # Quotes depend on the receiving account; all authored/display fields must
    # continue to match, and every quoted sale now targets shared funds.
    assert card_rows(actual)==card_rows(expected)
    assert all(r["disposal"]["sell"].get("account","shared_money")=="shared_money" for r in actual)


def inn_requests(path):
    def request(command, **fields):
        reply, = engine_requests(dict(command=command, inn_path=str(path), **fields))
        return reply

    return request


def check_management(directory):
    path = directory / "宿.json"
    request = inn_requests(path)
    assert "error" in request("inn_get") and not path.exists()
    assert "error" in request("inn_create", name=" \t ") and not path.exists()
    empty = request("inn_create", name=" 風待ち亭 ")["result"]
    assert empty == dict(name="風待ち亭", money=0, shared_money=0, members=[], adventurers=[], has_checkpoint=False,
                         supports_set_description=True, supports_coupon_editor=True, supports_dismiss_adventurer=True, supports_dissolve_party=True, supports_inn_snapshots=True, supports_inn_snapshot_slots=True, supports_snapshot_delete=True,
                         supports_inn_edit_sessions=True, supports_revisioned_discard=True, supports_inn_album=True, waiting_parties=[],
                         supports_shared_storage=True, max_money=9_999_999, supports_levelup_suspend=True, supports_utility_records=True, levelup_suspended=False,
                         revision=empty["revision"])
    original = path.read_bytes()
    assert "party is empty" in request("inn_dissolve_party", revision=empty["revision"])["error"]
    assert "error" in request("inn_create", name="別の宿")
    assert path.read_bytes() == original

    state = empty
    names = ["ニナ", "ユイ", "レン", "スズ", "ヒナ", "カイ"]
    for count, name in enumerate(names, 1):
        added = request("inn_add_member", name=name, revision=state["revision"])["result"]
        assert [member["name"] for member in added["members"]] == names[:count]
        assert added["revision"] != state["revision"]
        assert request("inn_get")["result"] == added
        state = added

    original = path.read_bytes()
    assert "error" in request("inn_add_member", name="七人目", revision=state["revision"])
    for invalid in ([0], [0, 1, 2, 3, 4, 4], [0, 1, 2, 3, 4, 6], [0, 1, 2, 3, 4, -1]):
        assert "error" in request("inn_reorder", order=invalid, revision=state["revision"])
    assert path.read_bytes() == original

    order = list(reversed(range(6)))
    reordered = request("inn_reorder", order=order, revision=state["revision"])["result"]
    assert [{k: v for k, v in row.items() if k != "details"} for row in reordered["members"]] == [dict(name=name, level=1, level_limit=1) for name in reversed(names)]
    assert request("inn_get")["result"] == reordered
    assert "changed by another session" in request("inn_reorder", order=order,
                                                   revision=state["revision"])["error"]
    assert request("inn_get")["result"] == reordered

    legacy = json.loads(path.read_bytes())
    legacy.update(version=9, album=[dict(name="旅人", level=2, coupons={"＿死亡": 0})])
    path.write_text(json.dumps(legacy), encoding="utf-8")
    state = request("inn_get")["result"]
    parked = request("inn_park_party", revision=state["revision"])["result"]
    other = request("inn_add_member", name="留守番", revision=parked["revision"])["result"]
    current = request("inn_switch_party", party_index=0, revision=other["revision"])["result"]
    assert current["members"] == reordered["members"]
    assert current["waiting_parties"][0]["members"] == ["留守番"]
    assert json.loads(path.read_bytes())["album"] == legacy["album"]

    folder = directory / "編成確認"
    write_summary(folder, 70000, "宿の隊列から冒険を開始します。")
    write_next_area(folder, next_node(0))
    started, suspended = engine_requests(
        dict(command="start", path=str(folder / "Summary.wsm"), inn_path=str(path)),
        dict(command="suspend"),
    )
    assert [member["name"] for member in started["result"]["members"]] == names[::-1]
    assert suspended["result"]["phase"] == "suspended"
    checkpoint = request("inn_get")["result"]
    assert checkpoint["has_checkpoint"]
    assert checkpoint["waiting_parties"] == current["waiting_parties"]
    original = path.read_bytes()
    for command, fields in (("inn_add_member", dict(name="追加")),
                            ("inn_reorder", dict(order=order)),
                            ("inn_dismiss_adventurer", dict(member_slot=0)),
                            ("inn_dissolve_party", {}),
                            ("inn_park_party", {}),
                            ("inn_switch_party", dict(party_index=0)),
                            ("inn_move_storage_cards", dict(source="backpack", moves=[])),
                            ("inn_set_party_money", dict(money=0))):
        assert "saved NEXT adventure" in request(command, revision=checkpoint["revision"],
                                                  **fields)["error"]
    assert "suspended adventure" in request("inn_save_snapshot",
                                           revision=checkpoint["revision"])["error"]
    assert request("inn_snapshot_status")["result"]["exists"] is False
    assert path.read_bytes() == original
    resumed = engine_requests(dict(command="resume", inn_path=str(path)))[0]["result"]
    assert [member["name"] for member in resumed["members"]] == names[::-1]


def check_existing_inn(directory):
    path = directory / "旧い宿.json"
    request = inn_requests(path)
    member = dict(name=None, coupons={"街道の案内人": 3}, level=2, skills=[])
    path.write_text(json.dumps({
        "format": "reiwa-cardwirth-inn", "version": 1,
        "party": {"money": 500, "backpack": [], "members": [member]},
        "gossips": ["港の噂"], "completion_stamps": ["港の冒険"],
    }), encoding="utf-8")
    legacy = request("inn_get")["result"]
    assert legacy["name"] is None
    assert [{k: v for k, v in row.items() if k != "details"} for row in legacy["members"]] == [{"name": None, "level": 2, "level_limit": 2}]
    assert legacy["adventurers"] == []
    assert legacy["money"] == 500
    assert legacy["shared_money"] == 0

    # The slot stores pre-feature inn versions without re-encoding them.
    old_bytes = path.read_bytes()
    old_slot = request("inn_save_snapshot", revision=legacy["revision"])["result"]
    assert path.with_name(f".{path.name}.manual-save").read_bytes() == old_bytes
    restored = request("inn_restore_snapshot", snapshot_revision=old_slot["snapshot_revision"],
                       destination=str(directory / "移行確認の宿.json"), name="移行確認の宿")["result"]
    assert restored["members"] == legacy["members"] and restored["money"] == 500
    assert path.read_bytes() == old_bytes

    # An inn with a configured reserve keeps it distinct across writes and reopenings.
    save = json.loads(path.read_bytes())
    save["shared_money"] = 1250
    path.write_text(json.dumps(save), encoding="utf-8")
    legacy = request("inn_get")["result"]
    assert (legacy["shared_money"], legacy["money"]) == (1250, 500)

    folder = directory / "同時に操作する冒険"
    write_summary(folder, 70000, "別の処理による宿の更新を確認します。")
    write_next_area(folder, next_message("冒険から帰宿します。", next_node(3, payload=b"\0")))
    opened, blocked, changed, returned = engine_requests(
        dict(command="start", path=str(folder / "Summary.wsm"), inn_path=str(path)),
        dict(command="inn_move_cards", inn_path=str(path), revision=legacy["revision"], source="backpack",
             moves=[dict(member_slot=0, kind="item", card_index=0, quantity=1)]),
        dict(command="inn_add_member", inn_path=str(path), name="ネネ", revision=legacy["revision"]),
        CHOOSE,
    )
    assert opened["result"]["message"] == "冒険から帰宿します。"
    assert "during an active adventure" in blocked["error"]
    assert changed["result"]["members"][-1]["name"] == "ネネ"
    assert (changed["result"]["shared_money"], changed["result"]["money"]) == (1250, 500)
    assert "changed by another session" in returned["error"]
    saved = json.loads(path.read_bytes())
    assert saved["shared_money"] == 1250
    assert saved["party"]["members"][0]["coupons"] == member["coupons"]
    assert saved["gossips"] == ["港の噂"] and saved["completion_stamps"] == ["港の冒険"]

    _, returned = engine_requests(
        dict(command="start", path=str(folder / "Summary.wsm"), inn_path=str(path)),
        CHOOSE,
    )
    assert returned["result"]["inn_saved"]
    reopened = request("inn_get")["result"]
    assert (reopened["shared_money"], reopened["money"]) == (1250, 500)

    # A missing destination in a normal scenario must not rewrite the inn.
    from coupon_roundtrip import compact
    write_next_area(folder, next_message("移動前", next_node(5, payload=compact(2))))
    before = path.read_bytes()
    start = dict(command="start", path=str(folder / "Summary.wsm"), inn_path=str(path))
    opened, failed = engine_requests(start, CHOOSE)
    assert opened["result"]["message"] == "移動前"
    assert "no readable NEXT v7 area with ID 2" in failed["error"]
    assert path.read_bytes() == before


def check_descriptions(directory):
    path = directory / "解説.json"
    request = inn_requests(path)
    empty = request("inn_create", name="解説")["result"]
    profile = dict(sex="女性", age="若者", aptitude="標準型",
                   traits=["秀麗", "高貴の出", "都会育ち", "裕福"], portrait=None)
    ready = request("inn_register_adventurer", name="旅人", profile=profile,
                    revision=empty["revision"])["result"]
    initial = "　" * 8 + "標準型\n\n秀麗" + "　" * 5 + "高貴の出" + "　" * 3 + "都会育ち\n裕福"
    assert ready["supports_set_description"]
    assert ready["adventurers"][0]["details"]["description"] == initial
    original = json.loads(path.read_bytes())
    # Old registrations lack a source profile, while migrated characters can have a blank one.
    source = original["adventurers"][0].pop("source_profile")
    path.write_text(json.dumps(original), encoding="utf8")
    assert request("inn_get")["result"]["adventurers"][0]["details"]["description"] == initial
    source.update(description="移行元", portraits=[[1, 2]], original_coupons=[["称号", 1]])
    original["adventurers"][0]["source_profile"] = source
    path.write_text(json.dumps(original), encoding="utf8")
    state = request("inn_get")["result"]
    assert state["adventurers"][0]["description"] == "移行元"
    before = path.read_bytes()
    for args in ({}, dict(adventurer_id=2), dict(member_slot=0), dict(adventurer_id=1, member_slot=0)):
        assert "error" in request("inn_set_description", **args, revision=state["revision"], description="")
    assert "error" in request("inn_set_description", adventurer_id=1, revision=empty["revision"], description="")
    assert path.read_bytes() == before
    edit = "d" * 32
    request("inn_edit_begin", revision=state["revision"], edit_id=edit)["result"]
    edited = request("inn_set_description", adventurer_id=1, edit_id=edit, revision=state["revision"],
                     description="　北の街\r\n出身。\r旅人")["result"]
    assert path.read_bytes() == before
    request("inn_edit_commit", edit_id=edit, revision=edited["revision"])["result"]
    saved = json.loads(path.read_bytes())["adventurers"][0]["source_profile"]
    assert saved == dict(source, description="　北の街\n出身。\n旅人")
    party = request("inn_enlist_adventurer", adventurer_id=1, revision=edited["revision"])["result"]
    assert party["members"][0]["details"]["description"] == saved["description"]
    request("inn_set_description", member_slot=0, revision=party["revision"], description="")["result"]
    assert request("inn_get")["result"]["members"][0]["details"]["description"] == ""


def check_adventurer_registration(directory):
    path = directory / "冒険者の宿.json"
    request = inn_requests(path)
    empty = request("inn_create", name="冒険者の宿")["result"]
    profile = dict(sex="女性", age="大人", aptitude="知将型",
                   traits=["秀麗", "都会育ち"], portrait="portrait.png")
    original = path.read_bytes()
    for traits in (["秀麗", "醜悪"], ["秀麗", "秀麗"], ["不明な特性"]):
        assert "error" in request("inn_register_adventurer", name="ニナ",
                                  profile={**profile, "traits": traits},
                                  revision=empty["revision"])
    for field, value in (("sex", ""), ("age", "成人"), ("aptitude", "凡庸型"), ("portrait", " ")):
        assert "error" in request("inn_register_adventurer", name="ニナ",
                                  profile={**profile, field: value}, revision=empty["revision"])
    assert path.read_bytes() == original

    registered = request("inn_register_adventurer", name=" ニナ ", profile=profile,
                         revision=empty["revision"])["result"]
    adventurer, = registered["adventurers"]
    assert {k: v for k, v in adventurer.items() if k != "details"} == dict(id=1, name="ニナ", level=2, level_limit=2, profile=profile, description="　" * 8 + "知将型\n\n秀麗" + "　" * 5 + "都会育ち")
    assert registered["members"] == []
    assert request("inn_get")["result"] == registered
    assert "changed by another session" in request("inn_enlist_adventurer", adventurer_id=1,
                                                   revision=empty["revision"])["error"]

    other_profile = dict(sex="男性", age="若者", aptitude="標準型", traits=[], portrait=None)
    populated = request("inn_register_adventurer", name="ニナ", profile=other_profile,
                        revision=registered["revision"])["result"]
    assert {k: v for k, v in populated["adventurers"][1].items() if k != "details"} == dict(id=2, name="ニナ", level=1, level_limit=1, profile=other_profile, description="　" * 8 + "標準型")
    enlisted = request("inn_enlist_adventurer", adventurer_id=1,
                       revision=populated["revision"])["result"]
    assert enlisted["members"] == [adventurer]
    assert enlisted["adventurers"] == [populated["adventurers"][1]]
    assert "not waiting" in request("inn_enlist_adventurer", adventurer_id=1,
                                    revision=enlisted["revision"])["error"]

    folder = directory / "冒険者で帰宿"
    write_summary(folder, 70000, "登録した冒険者で帰宿します。")
    write_next_area(folder, next_message("冒険から帰宿します。", next_node(3, payload=b"\0")))
    started, returned = engine_requests(
        dict(command="start", path=str(folder / "Summary.wsm"), inn_path=str(path)),
        CHOOSE,
    )
    assert started["result"]["members"][0]["name"] == "ニナ"
    assert returned["result"]["finished"]
    reloaded = request("inn_get")["result"]
    assert reloaded["adventurers"] == [populated["adventurers"][1]]
    assert reloaded["members"] == [adventurer]
    saved_member = json.loads(path.read_bytes())["party"]["members"][0]
    assert saved_member["aptitudes"] == dict(physical=[7, 6, 9, 5, 2, 6], mental=[0, 1, 0, 1, 0])
    for coupon in ("＿♀", "＿大人", "＿知将型", "＿秀麗", "＿都会育ち"):
        assert saved_member["coupons"][coupon] == 0
    assert saved_member["coupons"]["熟練"] == 2

    before = path.read_bytes()
    for invalid_slot in (-1, 1, 0.5):
        assert "error" in request("inn_dismiss_adventurer", member_slot=invalid_slot,
                                  revision=reloaded["revision"])
    assert path.read_bytes() == before
    waiting = request("inn_dismiss_adventurer", member_slot=0, revision=reloaded["revision"])["result"]
    assert waiting["members"] == []
    assert waiting["adventurers"] == populated["adventurers"]
    assert request("inn_get")["result"] == waiting
    assert "changed by another session" in request("inn_dismiss_adventurer", member_slot=0,
                                                   revision=reloaded["revision"])["error"]
    reloaded = request("inn_enlist_adventurer", adventurer_id=1, revision=waiting["revision"])["result"]
    assert reloaded["members"] == [adventurer]
    assert json.loads(path.read_bytes())["party"]["members"][0] == saved_member

    for name in ("二人目", "三人目", "四人目", "五人目", "六人目"):
        reloaded = request("inn_add_member", name=name, revision=reloaded["revision"])["result"]
    before = path.read_bytes()
    assert "six members" in request("inn_enlist_adventurer", adventurer_id=2,
                                    revision=reloaded["revision"])["error"]
    assert path.read_bytes() == before
    dissolved = request("inn_dissolve_party", revision=reloaded["revision"])["result"]
    assert not dissolved["members"] and len(dissolved["adventurers"]) == 7
    assert dissolved["adventurers"][0] == adventurer
    assert dissolved["adventurers"][1] == populated["adventurers"][1]
    assert json.loads(path.read_bytes())["adventurers"][0] == saved_member


def check_inventory(directory):
    from coupon_roundtrip import next_text
    from next_combat_cards import card, classic_combat_card, life_motion
    from skill_roundtrip import NAME, skill_wid

    path = directory / "荷物の宿.json"
    request = inn_requests(path)
    state = request("inn_create", name="荷物の宿")["result"]
    for name in ("リサ", "ロアン"):
        state = request("inn_add_member", name=name, revision=state["revision"])["result"]
    empty = request("inn_inventory")["result"]
    assert empty == dict(revision=state["revision"], has_checkpoint=False, backpack=[], pockets=[[], []],
                         storage=[], has_party=True, money=0, shared_money=0, max_money=9_999_999,
                         supports_shared_storage=True)

    save = json.loads(path.read_bytes())
    classic = classic_combat_card(3, "傷薬", 2, life_motion(0, 0, 2), rarity=1, keycode="リサイクル")
    next_item = bytearray(card(directory, 3, 2, "薬瓶", 1, life_motion(0, 5)))
    rarity_offset = next_item.rindex(next_text(directory.name) + next_text("令和版CardWirth")) - 2
    next_item[rarity_offset] = 2
    beast = card(directory, 6, 3, "相棒", 1, life_motion(0, 5), uses=0)
    temporary = card(directory, 6, 4, "一時召喚", 1, life_motion(0, 5))
    save["party"]["backpack"] = [
        dict(kind="classic_item", id=1, name="傷薬", quantity=4, origin=str(directory), classic_wid=list(classic)),
        dict(kind="next_item", id=2, name="薬瓶", quantity=1, origin=str(directory), next_wid=list(next_item)),
        dict(kind="next_skill", id=1, name=NAME, origin=str(directory), next_wid=list(skill_wid(directory.name))),
        dict(kind="next_beast", id=3, name="相棒", quantity=1, origin=str(directory), next_wid=list(beast)),
        dict(kind="next_beast", id=4, name="一時召喚", quantity=1, origin=str(directory), next_wid=list(temporary)),
    ]
    path.write_text(json.dumps(save), encoding="utf-8")

    view = request("inn_inventory")["result"]
    assert [entry["kind"] for entry in view["backpack"]] == ["item", "item", "skill", "beast", "beast"]
    assert view["backpack"][1]["description"] == "戦闘カードの確認用です。"
    assert not view["backpack"][4]["movable"]
    assert [entry["rarity"] for entry in view["backpack"]] == ["rare", "premium", "normal", "normal", "normal"]
    assert view["backpack"][0]["recycle"] is True
    assert "recycle" not in view["backpack"][1]
    assert "max_uses" not in view["backpack"][2]
    assert view["backpack"][2]["skill_level"] == 1
    assert "skill_level" not in view["backpack"][1]

    def move(view, kind, index, *, source="backpack", slot=0):
        return request("inn_move_card", revision=view["revision"], source=source,
                       member_slot=slot, kind=kind, card_index=index)

    def bulk(revision, moves):
        return request("inn_move_cards", revision=revision, source="backpack", moves=moves)

    def row(index, quantity, kind="item", slot=0):
        return dict(card_index=index, member_slot=slot, kind=kind, quantity=quantity)

    check_storage(path, view, directory)
    check_snapshot(path, view, directory)
    check_edit_workspaces(path, directory)

    original = path.read_bytes()
    assert "move 0:" in bulk(view["revision"], [row(0, 3), row(1, 1)])["error"]
    assert path.read_bytes() == original
    assert "duplicate source" in bulk(view["revision"], [row(0, 1), row(0, 1)])["error"]
    assert path.read_bytes() == original
    bulk_view = bulk(view["revision"], [row(0, 2), row(1, 1, slot=1)])["result"]
    assert bulk_view["backpack"][0]["quantity"] == 2
    assert [len(pocket) for pocket in bulk_view["pockets"]] == [2, 1]
    assert "changed by another session" in bulk(view["revision"], [row(0, 1)])["error"]
    path.write_bytes(original)

    updated = move(view, "item", 0)["result"]
    assert updated["backpack"][0]["quantity"] == 3
    assert updated["pockets"][0][0]["remaining_uses"] == 1
    assert request("inn_inventory")["result"] == updated
    before = path.read_bytes()
    assert "changed by another session" in move(view, "item", 0)["error"]
    assert "kind does not match" in move(updated, "skill", 0)["error"]
    assert "unknown party member" in move(updated, "item", 0, slot=2)["error"]
    assert "この召喚獣は渡せません" in move(updated, "beast", 4)["error"]
    assert before == path.read_bytes()

    for _ in range(2):
        updated = move(updated, "item", 0)["result"]
    assert "いっぱい" in move(updated, "item", 0)["error"]
    updated = move(updated, "item", 1, slot=1)["result"]
    updated = move(updated, "skill", 1, slot=1)["result"]
    updated = move(updated, "beast", 1, slot=1)["result"]
    assert [entry["kind"] for entry in updated["pockets"][1]] == ["skill", "item", "beast"]
    skill = updated["pockets"][1][0]
    assert skill["skill_level"] == 1
    assert skill["max_uses"] == skill["remaining_uses"] > 0
    assert updated["pockets"][1][1]["rarity"] == "premium"
    assert request("inn_inventory")["result"] == updated
    waiting = request("inn_dismiss_adventurer", member_slot=1, revision=updated["revision"])["result"]
    adventurer, = waiting["adventurers"]
    assert {k: v for k, v in adventurer.items() if k != "details"} == dict(id=1, name="ロアン", level=1, level_limit=1, profile=None)
    assert request("inn_get")["result"] == waiting
    reenlisted = request("inn_enlist_adventurer", adventurer_id=adventurer["id"],
                        revision=waiting["revision"])["result"]
    assert reenlisted["adventurers"] == []
    restored = request("inn_inventory")["result"]
    assert restored["pockets"] == updated["pockets"]
    assert restored["backpack"] == updated["backpack"]
    updated = restored
    for kind in ("skill", "item", "beast"):
        updated = move(updated, kind, 0, source="member", slot=1)["result"]
    assert updated["pockets"][1] == []
    assert request("inn_inventory")["result"] == updated

    # Dissolve in one write, even with a mix of previously registered and legacy
    # party members, personal cards, and a populated shared storage.
    stock = updated["backpack"][0]
    assert stock["kind"] == "item" and updated["pockets"][0]
    request("inn_move_storage_cards", source="backpack", revision=updated["revision"],
            moves=[dict(card_index=0, kind="item", quantity=1)])["result"]
    saved = json.loads(path.read_bytes())
    saved["shared_money"] = 9_999_996
    saved["party"]["money"] = 100
    normal = json.dumps(saved).encode("utf-8")
    exhausted = dict(saved, last_adventurer_id=(1 << 64) - 1)
    path.write_text(json.dumps(exhausted), encoding="utf-8")
    before = path.read_bytes()
    state = request("inn_get")["result"]
    assert "exhausted its adventurer IDs" in request("inn_dissolve_party",
                                                      revision=state["revision"])["error"]
    assert path.read_bytes() == before

    path.write_bytes(normal)
    state = request("inn_get")["result"]
    before = request("inn_inventory")["result"]
    assert "changed by another session" in request("inn_dissolve_party",
                                                  revision=updated["revision"])["error"]
    assert path.read_bytes() == normal
    result = request("inn_dissolve_party", revision=state["revision"])["result"]
    assert result["members"] == [] and result["money"] == 0
    assert result["shared_money"] == 9_999_999
    assert [adventurer["id"] for adventurer in result["adventurers"]] == [1, 2]
    assert [adventurer["name"] for adventurer in result["adventurers"]] == ["ロアン", "リサ"]
    assert request("inn_get")["result"] == result
    after = request("inn_inventory")["result"]
    assert not after["backpack"]
    storage_after_dissolve(after["storage"], before["storage"] + [dict(c, index=i) for i, c in enumerate(before["backpack"], len(before["storage"]))])
    assert not after["has_party"] and not after["pockets"]
    saved_dissolved = json.loads(path.read_bytes())
    assert "members" not in saved_dissolved["party"] or saved_dissolved["party"]["members"] is None
    assert saved_dissolved["adventurers"][1]["items"] == saved["party"]["members"][0]["items"]

    reformed = request("inn_enlist_adventurer", adventurer_id=2,
                       revision=result["revision"])["result"]
    assert reformed["money"] == 4000
    assert card_rows(request("inn_inventory")["result"]["pockets"][0]) == card_rows(before["pockets"][0])



def check_storage(path, view, directory):
    request = inn_requests(path)
    original = path.read_bytes()

    def move(state, source, *rows):
        return request("inn_move_storage_cards", source=source, revision=state["revision"],
                       moves=[dict(card_index=index, kind=kind, quantity=qty)
                              for index, kind, qty in rows])

    for source, rows in (
        ("member", [(0, "item", 1)]),
        ("backpack", [(0, "item", 1), (4, "beast", 1)]),
        ("backpack", [(0, "item", 1), (0, "item", 1)]),
        ("backpack", [(0, "item", 5)]),
        ("backpack", [(0, "skill", 1)]),
        ("backpack", [(1, "item", -1)]),
        ("backpack", [(500, "item", 1)]),
        ("backpack", []),
    ):
        assert "error" in move(view, source, *rows)
        assert path.read_bytes() == original

    moved = move(view, "backpack", (3, "beast", 1), (0, "item", 2), (2, "skill", 1))["result"]
    stored = json.loads(path.read_bytes())
    assert stored["version"] == 8
    prior = json.loads(original)["party"]["backpack"]
    assert stored["storage"] == [dict(prior[0], quantity=2), prior[2], prior[3]]
    assert stored["party"]["backpack"] == [dict(prior[0], quantity=2), prior[1], prior[4]]
    assert [entry["kind"] for entry in moved["storage"]] == ["item", "skill", "beast"]
    assert [entry["index"] for entry in moved["storage"]] == [0, 1, 2]
    assert all("origin" not in entry for entry in moved["storage"])
    assert request("inn_inventory")["result"] == moved
    assert "changed by another session" in move(view, "storage", (0, "item", 1))["error"]

    # Preserve each party independently, including cards and money.
    parked = request("inn_park_party", revision=moved["revision"])["result"]
    assert not parked["members"] and not parked["money"]
    assert len(parked["waiting_parties"]) == 1
    assert json.loads(path.read_bytes())["version"] == 10
    assert "error" in request("inn_park_party", revision=parked["revision"])
    assert "error" in request("inn_switch_party", party_index=1, revision=parked["revision"])
    second = request("inn_add_member", name="リリ", revision=parked["revision"])["result"]
    taken = move(second, "storage", (0, "item", 1))["result"]
    assert "error" in request("inn_switch_party", party_index=0, revision=second["revision"])
    first = request("inn_switch_party", party_index=0, revision=taken["revision"])["result"]
    assert first["waiting_parties"][0]["members"] == ["リリ"]
    assert first["money"] == moved["money"] and first["shared_money"] == second["shared_money"]
    assert request("inn_inventory")["result"]["backpack"] == moved["backpack"]
    other = request("inn_switch_party", party_index=0, revision=first["revision"])["result"]
    assert request("inn_inventory")["result"]["backpack"] == taken["backpack"]
    dissolved = request("inn_dissolve_party", revision=other["revision"])["result"]
    storage_after_dissolve(request("inn_inventory")["result"]["storage"], taken["storage"] + [dict(taken["backpack"][0], index=len(taken["storage"]))])
    again = request("inn_switch_party", party_index=0, revision=dissolved["revision"])["result"]
    assert again["members"] == first["members"] and not again["waiting_parties"]
    path.write_bytes(json.dumps(stored).encode())
    moved = request("inn_inventory")["result"]

    # Duplicating an inn keeps the storage; neither copy changes the source.
    backup_path = directory / "保管札の複製.json"
    copy = request("inn_duplicate", revision=moved["revision"], destination=str(backup_path),
                   name="保管札の複製")["result"]
    copied = inn_requests(backup_path)("inn_inventory")["result"]
    assert copied["storage"] == moved["storage"] and copy["revision"] == copied["revision"]
    assert request("inn_inventory")["result"] == moved

    # Adventure inventory excludes the inn storage, while returns preserve it.
    from skill_roundtrip import create_classic_use_fixture
    classic = create_classic_use_fixture(directory)
    _, _, carried = engine_requests(
        dict(command="start", path=str(classic), inn_path=str(path)),
        CHOOSE, dict(command="adventure_inventory"),
    )
    assert "storage" not in carried["result"]
    carried_cards = {(card["name"], card["quantity"]) for card in carried["result"]["backpack"]}
    assert ("傷薬", 2) in carried_cards
    assert all(card["name"] != "相棒" for card in carried["result"]["backpack"])
    folder = directory / "保管札と冒険"
    write_summary(folder, 70000, "保管札が持ち込み対象にならないことを確認します。")
    write_next_area(folder, next_message("宿へ戻ります。", next_node(3, payload=b"\0")))
    opened, blocked_move, blocked_money, blocked_dissolve, returned = engine_requests(
        dict(command="start", path=str(folder / "Summary.wsm"), inn_path=str(path)),
        dict(command="inn_move_storage_cards", inn_path=str(path), revision=moved["revision"],
             source="storage", moves=[dict(card_index=0, kind="item", quantity=1)]),
        dict(command="inn_set_party_money", inn_path=str(path), revision=moved["revision"], money=0),
        dict(command="inn_dissolve_party", inn_path=str(path), revision=moved["revision"]),
        CHOOSE,
    )
    assert opened["result"]["message"] == "宿へ戻ります。"
    assert "during an active adventure" in blocked_move["error"]
    assert "during an active adventure" in blocked_money["error"]
    assert "during an active adventure" in blocked_dissolve["error"]
    assert returned["result"]["inn_saved"]
    assert json.loads(path.read_bytes())["storage"] == stored["storage"]

    state = request("inn_inventory")["result"]
    for _ in range(2):
        state = request("inn_dismiss_adventurer", revision=state["revision"], member_slot=0)["result"]
    no_party = request("inn_inventory")["result"]
    assert no_party["has_party"] is False
    storage_after_dissolve(no_party["storage"], moved["storage"] + [dict(c, index=i) for i, c in enumerate(moved["backpack"], len(moved["storage"]))])
    before = path.read_bytes()
    assert "requires a party" in move(no_party, "storage", (0, "item", 1))["error"]
    assert "requires a party" in request("inn_set_party_money", money=0,
                                        revision=no_party["revision"])["error"]
    assert path.read_bytes() == before
    state = request("inn_enlist_adventurer", revision=no_party["revision"], adventurer_id=1)["result"]
    restored = move(state, "storage", (0, "item", 2), (1, "skill", 1), (2, "beast", 1))["result"]
    assert restored["storage"] == moved["backpack"]
    data = json.loads(path.read_bytes())
    # The successful return records completion history even without a stamp.
    # Subsequent inventory and roster edits must preserve that history.
    assert data["version"] == 15 and data["storage"] == stored["party"]["backpack"]
    assert data["adventure_history"] == [[folder.name, "令和版CardWirth"]]
    assert data["party"]["backpack"][-3:] == stored["storage"]
    assert request("inn_inventory")["result"] == restored

    save = data
    save["shared_money"] = 9_999_998
    save["party"]["money"] = 5
    path.write_text(json.dumps(save), encoding="utf-8")
    before = path.read_bytes()
    state = request("inn_inventory")["result"]
    for amount in (0, 3, 10_000_000, -1, 10.5, "500"):
        reply = request("inn_set_party_money", revision=state["revision"], money=amount)
        assert "outside the available balance range" in reply["error"], reply
        assert path.read_bytes() == before
    unchanged = request("inn_set_party_money", revision=state["revision"], money=5)["result"]
    assert unchanged["revision"] == state["revision"] and path.read_bytes() == before
    result = request("inn_set_party_money", revision=state["revision"], money=8_000_000)["result"]
    assert (result["money"], result["shared_money"]) == (8_000_000, 2_000_003)
    assert request("inn_get")["result"] == result
    assert "changed by another session" in request("inn_set_party_money", revision=state["revision"],
                                                   money=9_999_999)["error"]
    assert request("inn_set_party_money", revision=result["revision"], money=4)["result"]["shared_money"] == 9_999_999
    path.write_bytes(original)


def check_formation_funds(directory):
    path = directory / "編成資金の宿.json"
    request = inn_requests(path)
    for invalid in (-1, 10_000_000, "4000", 4000.5, None):
        assert "initial_shared_money" in request("inn_create", name="資金の宿",
                                                 initial_shared_money=invalid)["error"]
        assert not path.exists()

    def funds(state, party, shared):
        assert (state["money"], state["shared_money"]) == (party, shared), state
        assert request("inn_get")["result"] == state

    first = request("inn_create", name="資金の宿", initial_shared_money=4000)["result"]
    funds(first, 0, 4000)
    state = request("inn_add_member", name="ナナ", revision=first["revision"])["result"]
    funds(state, 4000, 0)
    # Leave money in the safe so we can show further members do not fund again.
    state = request("inn_set_party_money", money=2200, revision=state["revision"])["result"]
    state = request("inn_add_member", name="キイ", revision=state["revision"])["result"]
    funds(state, 2200, 1800)
    state = request("inn_dismiss_adventurer", member_slot=0, revision=state["revision"])["result"]
    funds(state, 2200, 1800)
    state = request("inn_dismiss_adventurer", member_slot=0, revision=state["revision"])["result"]
    funds(state, 0, 4000)
    state = request("inn_enlist_adventurer", adventurer_id=1, revision=state["revision"])["result"]
    funds(state, 4000, 0)

    state = request("inn_dismiss_adventurer", member_slot=0, revision=state["revision"])["result"]
    save = json.loads(path.read_bytes())
    save["shared_money"] = 550
    path.write_text(json.dumps(save), encoding="utf-8")
    state = request("inn_get")["result"]
    state = request("inn_enlist_adventurer", adventurer_id=1, revision=state["revision"])["result"]
    funds(state, 550, 0)

    # Actual scenario earnings can make the sum larger than either balance cap.
    save = json.loads(path.read_bytes())
    save["shared_money"] = 9_999_990
    path.write_text(json.dumps(save), encoding="utf-8")
    state = request("inn_get")["result"]
    state = request("inn_dismiss_adventurer", member_slot=0, revision=state["revision"])["result"]
    funds(state, 0, 9_999_999)
    state = request("inn_enlist_adventurer", adventurer_id=1, revision=state["revision"])["result"]
    funds(state, 4000, 9_995_999)

    # Do not overwrite the funds a pre-feature party might already have.
    state = request("inn_dismiss_adventurer", member_slot=0, revision=state["revision"])["result"]
    save = json.loads(path.read_bytes())
    save["party"]["money"] = 9_999_998
    save["shared_money"] = 100
    path.write_text(json.dumps(save), encoding="utf-8")
    state = request("inn_get")["result"]
    state = request("inn_enlist_adventurer", adventurer_id=1, revision=state["revision"])["result"]
    funds(state, 9_999_999, 99)


def check_snapshot(path, view, directory):
    request = inn_requests(path)
    slot_path = path.with_name(f".{path.name}.manual-save")
    initial = path.read_bytes()
    assert request("inn_snapshot_status")["result"] == dict(
        exists=False, saved_at_unix=None, snapshot_revision=None)

    # A v8 inn with storage, backpack, party and split funds.
    moved = request("inn_move_storage_cards", revision=view["revision"], source="backpack",
                    moves=[dict(kind="item", card_index=0, quantity=2)])["result"]
    data = json.loads(path.read_bytes())
    data["shared_money"], data["party"]["money"] = 126, 874
    path.write_text(json.dumps(data), encoding="utf-8")
    saved_view = request("inn_inventory")["result"]
    assert "changed by another session" in request("inn_save_snapshot",
                                                  revision=moved["revision"])["error"]
    assert not slot_path.exists()
    slot_path.mkdir()
    before_failed_write = path.read_bytes()
    assert "regular file" in request("inn_save_snapshot", revision=saved_view["revision"])["error"]
    assert slot_path.is_dir() and before_failed_write == path.read_bytes()
    slot_path.rmdir()
    current = path.read_bytes()
    slot = request("inn_save_snapshot", revision=saved_view["revision"])["result"]
    assert slot["exists"] and slot["saved_at_unix"] > 0
    assert slot_path.read_bytes() == current == path.read_bytes()
    assert request("inn_snapshot_status")["result"] == slot

    # Automatic writes never move the manual save point.
    changed = request("inn_set_party_money", revision=saved_view["revision"], money=50)["result"]
    source_after_change = path.read_bytes()
    assert request("inn_snapshot_status")["result"] == slot
    assert slot_path.read_bytes() == current

    restore_path = directory / "復元の宿.json"
    def restore(dest=restore_path, name="復元の宿", revision=slot["snapshot_revision"]):
        return request("inn_restore_snapshot", destination=str(dest), name=name,
                       snapshot_revision=revision)

    assert "different name" in restore(name=data["name"])["error"]
    assert "destination already exists" in restore(dest=path)["error"]
    assert "error" in restore(dest=directory / "存在しないフォルダ" / "復元.json")
    assert "changed by another session" in restore(revision="obsolete")["error"]
    assert path.read_bytes() == source_after_change and slot_path.read_bytes() == current
    assert not restore_path.exists()

    for bad in (b'{broken', json.dumps(dict(data, version=500)).encode("utf-8")):
        slot_path.write_bytes(bad)
        token = request("inn_snapshot_status")["result"]["snapshot_revision"]
        assert "error" in restore(revision=token)
        assert not restore_path.exists()
        assert path.read_bytes() == source_after_change and slot_path.read_bytes() == bad
    slot_path.write_bytes(current)

    result = restore()["result"]
    assert result["name"] == "復元の宿" and result["members"] == changed["members"]
    assert (result["money"], result["shared_money"]) == (874, 126)
    reopened = inn_requests(restore_path)("inn_inventory")["result"]
    assert reopened["storage"] == saved_view["storage"] and reopened["backpack"] == saved_view["backpack"]
    assert inn_requests(restore_path)("inn_get")["result"] == result
    assert not reopened["has_checkpoint"]
    assert path.read_bytes() == source_after_change and slot_path.read_bytes() == current
    existing = restore_path.read_bytes()
    assert "destination already exists" in restore()["error"]
    assert restore_path.read_bytes() == existing

    # A second explicit snapshot replaces only the slot, not the live inn.
    newer = request("inn_save_snapshot", revision=changed["revision"])["result"]
    assert newer["snapshot_revision"] != slot["snapshot_revision"]
    assert "changed by another session" in restore(dest=directory / "旧世代.json")["error"]
    assert path.read_bytes() == slot_path.read_bytes() == source_after_change

    phase = directory / "手動セーブ中の冒険"
    write_summary(phase, 70000, "冒険中は宿の手動セーブをしません。")
    write_next_area(phase, next_message("冒険中です。", next_node(3, payload=b"\0")))
    opened, denied = engine_requests(
        dict(command="start", path=str(phase / "Summary.wsm"), inn_path=str(path)),
        dict(command="inn_save_snapshot", inn_path=str(path), revision=changed["revision"]),
    )
    assert opened["result"]["message"] == "冒険中です。"
    assert "active adventure" in denied["error"]
    assert path.read_bytes() == slot_path.read_bytes() == source_after_change
    path.write_bytes(initial)


def check_delete_slots(directory):
    path = directory / "削除確認.json"
    request = inn_requests(path)
    state = request("inn_create", name="削除確認")["result"]
    assert state["supports_snapshot_delete"]
    revision = state["revision"]

    def delete(tokens):
        return request("inn_delete", revision=revision, snapshot_revisions=tokens)

    tokens = {}
    for slot in (1, 100):
        saved = request("inn_save_snapshot", slot=slot, revision=revision,
                        snapshot_revision=None)["result"]
        assert "error" in delete(tokens)
        tokens[str(slot)] = saved["snapshot_revision"]
    first = path.with_name(f".{path.name}.manual-save")
    last = path.with_name(f".{path.name}.manual-save-100")
    last.write_bytes(b"broken")
    assert "error" in delete(tokens) and first.exists() and path.exists()
    blocked = path.with_name(f".{path.name}.manual-save-02")
    blocked.mkdir()
    assert "error" in delete(tokens) and first.exists()
    blocked.rmdir()
    slots = request("inn_snapshot_list")["result"]["slots"]
    assert "result" in delete({str(s["slot"]): s["snapshot_revision"] for s in slots})
    assert not any(p.exists() for p in (first, last, path))
    revision = request("inn_create", name="空")["result"]["revision"]
    assert "result" in delete({}) and not path.exists()


def check_snapshot_slots(directory):
    from concurrent.futures import ThreadPoolExecutor

    path = directory / "複数の保存枠.json"
    request = inn_requests(path)
    other = directory / "別の宿の保存枠.json"
    state = request("inn_create", name="複数の保存枠")["result"]
    inn_requests(other)("inn_create", name="別の宿")["result"]
    assert state["supports_inn_snapshot_slots"]
    assert request("inn_snapshot_list")["result"] == {"slots": []}
    assert not list(directory.glob(f".{path.name}.manual-save*"))

    for invalid in (-1, 0, 101, 1.5, "01", None, True):
        for command in ("inn_snapshot_status", "inn_save_snapshot", "inn_restore_snapshot"):
            assert "slot must be an integer" in request(command, slot=invalid)["error"]
    assert "missing snapshot_revision" in request("inn_save_snapshot", slot=2,
                                                  revision=state["revision"])["error"]
    assert "changed by another session" in request("inn_save_snapshot", slot=2,
                revision=state["revision"], snapshot_revision="not-empty")["error"]
    assert request("inn_snapshot_status", slot=3)["result"]["exists"] is False
    assert not list(directory.glob(f".{path.name}.manual-save*"))

    # Pre-extension clients can write/read physical slot 1 and use their
    # original revision tokens; the modern token has its own namespace.
    first = request("inn_save_snapshot", revision=state["revision"])["result"]
    first_path = path.with_name(f".{path.name}.manual-save")
    first_bytes = first_path.read_bytes()
    assert request("inn_snapshot_status")["result"] == first
    modern_first, = request("inn_snapshot_list")["result"]["slots"]
    assert modern_first["slot"] == 1 and modern_first["valid"]
    assert modern_first["snapshot_revision"] != first["snapshot_revision"]
    assert "changed by another session" in request("inn_save_snapshot", slot=1,
                revision=state["revision"], snapshot_revision=None)["error"]

    state = request("inn_add_member", name="ミオ", revision=state["revision"])["result"]
    second = request("inn_save_snapshot", slot=2, revision=state["revision"],
                     snapshot_revision=None)["result"]
    assert second["slot"] == 2 and second["valid"] and second["member_names"] == ["ミオ"]
    assert "changed by another session" in request("inn_save_snapshot", slot=2,
                revision=state["revision"], snapshot_revision=modern_first["snapshot_revision"])["error"]
    with ThreadPoolExecutor(max_workers=2) as pool:
        outputs = list(pool.map(lambda _: request("inn_save_snapshot", slot=100,
                    revision=state["revision"], snapshot_revision=None), range(2)))
    assert sum("result" in reply for reply in outputs) == 1, outputs
    hundred = request("inn_snapshot_status", slot=100)["result"]
    live = path.read_bytes()
    assert [item["slot"] for item in request("inn_snapshot_list")["result"]["slots"]] == [1, 2, 100]
    assert inn_requests(other)("inn_snapshot_list")["result"]["slots"] == []
    assert first_path.read_bytes() == first_bytes and request("inn_snapshot_status")["result"] == first
    restored = request("inn_restore_snapshot", slot=100, snapshot_revision=hundred["snapshot_revision"],
                       destination=str(directory / "枠100から復元.json"), name="枠100から復元")["result"]
    assert restored["members"] == state["members"] and path.read_bytes() == live
    assert request("inn_snapshot_status", slot=100)["result"] == hundred

    # Check stale confirmation on an occupied slot across process calls.
    state = request("inn_add_member", name="ユリ", revision=state["revision"])["result"]
    updated = request("inn_save_snapshot", slot=100, revision=state["revision"],
                      snapshot_revision=hundred["snapshot_revision"])["result"]
    assert updated["member_names"] == ["ミオ", "ユリ"]
    assert "changed by another session" in request("inn_save_snapshot", slot=100, revision=state["revision"],
                        snapshot_revision=hundred["snapshot_revision"])["error"]
    assert "changed by another session" in request("inn_restore_snapshot", slot=100,
                 snapshot_revision=hundred["snapshot_revision"])["error"]

    # A corrupt or unreadable slot does not poison its neighbors. It cannot
    # be restored, and an unreadable one cannot be mistaken for an empty slot.
    damaged_path = path.with_name(f".{path.name}.manual-save-02")
    damaged_path.write_bytes(b'{broken')
    blocked_path = path.with_name(f".{path.name}.manual-save-03")
    blocked_path.mkdir()
    rows = request("inn_snapshot_list")["result"]["slots"]
    assert [(item["slot"], item["valid"]) for item in rows] == [(1, True), (2, False), (3, False), (100, True)]
    corrupt = rows[1]
    assert corrupt["snapshot_revision"] is not None and corrupt["error"]
    assert "error" in request("inn_restore_snapshot", slot=2, snapshot_revision=corrupt["snapshot_revision"],
                              destination=str(directory / "破損から復元.json"), name="破損から復元")
    assert "error" in request("inn_save_snapshot", slot=3, revision=state["revision"], snapshot_revision=None)
    assert blocked_path.is_dir()
    assert request("inn_save_snapshot", slot=2, revision=state["revision"],
                   snapshot_revision=corrupt["snapshot_revision"])["result"]["valid"]
    assert first_path.read_bytes() == first_bytes


def check_edit_workspaces(path, directory):
    request = inn_requests(path)
    initial = path.read_bytes()
    seeded = json.loads(initial)
    seeded["shared_money"], seeded["party"]["money"] = 700, 500
    path.write_text(json.dumps(seeded), encoding="utf-8")
    committed = path.read_bytes()
    snapshot = request("inn_snapshot_status")["result"]
    source = request("inn_get")["result"]
    one, two, three = ("1"*32, "2"*32, "3"*32)

    def begin(edit_id, source=source):
        return request("inn_edit_begin", edit_id=edit_id, revision=source["revision"])["result"]

    def status(edit_id):
        return request("inn_edit_status", edit_id=edit_id)["result"]

    def close(command, edit_id, state):
        return request(command, edit_id=edit_id, revision=state["revision"])

    assert "edit_id" in request("inn_edit_begin", edit_id="../bad",
                                revision=source["revision"])["error"]
    assert "changed by another session" in request("inn_edit_begin", edit_id=one,
                                                  revision="stale")["error"]
    first = begin(one)
    assert first == status(one)
    assert not first["dirty"] and not first["conflict"]
    assert first["base_revision"] == source["revision"] and path.read_bytes() == committed
    assert "already exists" in request("inn_edit_begin", edit_id=one,
                                       revision=source["revision"])["error"]
    second = begin(two)
    funds = request("inn_set_party_money", edit_id=one, revision=first["revision"],
                    money=900)["result"]
    moved = request("inn_move_storage_cards", edit_id=one, source="backpack", revision=funds["revision"],
                    moves=[dict(kind="item", card_index=0, quantity=2)])["result"]
    staged = request("inn_reorder", edit_id=one, revision=moved["revision"], order=[1, 0])["result"]
    assert status(one)["dirty"] and not status(one)["conflict"]
    assert request("inn_get", edit_id=one)["result"] == staged
    assert status(two) == second
    assert request("inn_get")["result"] == source and path.read_bytes() == committed
    assert "not supported" in request("inn_save_snapshot", edit_id=one,
                                      revision=staged["revision"])["error"]
    assert request("inn_snapshot_status")["result"] == snapshot
    assert "does not exist" in close("inn_edit_discard", three, staged)["error"]
    assert "changed by another session" in close("inn_edit_discard", one, first)["error"]

    # A legacy/no-edit-id process writes directly. No work can silently win.
    outside = request("inn_add_member", name="別の操作", revision=source["revision"])["result"]
    newer = path.read_bytes()
    assert status(one)["conflict"] and status(two)["conflict"]
    assert "committed inn was changed" in close("inn_edit_commit", one, staged)["error"]
    assert path.read_bytes() == newer
    assert close("inn_edit_discard", one, staged)["result"]["closed"]
    assert close("inn_edit_discard", two, second)["result"]["closed"]
    assert "does not exist" in request("inn_get", edit_id=one)["error"]
    assert request("inn_get")["result"] == outside

    current = begin(three, outside)
    cash = request("inn_set_party_money", edit_id=three, revision=current["revision"],
                   money=835)["result"]
    staged = request("inn_move_storage_cards", edit_id=three, source="backpack",
                     revision=cash["revision"],
                     moves=[dict(kind="item", card_index=0, quantity=1)])["result"]
    assert path.read_bytes() == newer
    lock_path = path.with_name(f".{path.name}.lock")
    lock_path.unlink()
    lock_path.mkdir()
    denied = close("inn_edit_commit", three, staged)
    assert "error" in denied and path.read_bytes() == newer
    lock_path.rmdir()
    assert status(three)["dirty"]
    parallel = begin("4"*32, outside)
    saved = close("inn_edit_commit", three, staged)["result"]
    assert saved["committed"] and saved["closed"] and saved["money"] == 835
    assert request("inn_get")["result"]["revision"] == saved["revision"]
    assert request("inn_inventory")["result"]["storage"] == staged["storage"]
    assert "does not exist" in request("inn_get", edit_id=three)["error"]
    assert status("4"*32)["conflict"]
    assert "committed inn was changed" in close("inn_edit_commit", "4"*32, parallel)["error"]
    assert close("inn_edit_discard", "4"*32, parallel)["result"]["closed"]
    assert request("inn_snapshot_status")["result"] == snapshot
    path.write_bytes(initial)


def check_edit_adventures(directory):
    import subprocess
    from engine_test_client import ENGINE, encode_request
    from skill_roundtrip import next_menu
    ids = ("a"*32, "b"*32, "c"*32)

    next_folder = directory / "NEXT手動保存"
    write_summary(next_folder, 70000, "手動保存の冒険です。")
    write_next_area(next_folder, next_node(0),
                    [next_menu("帰宿", next_node(3, payload=b"\0"), 150)])
    wsn = directory / "WSN手動保存"
    (wsn / "Area").mkdir(parents=True)
    (wsn / "Summary.xml").write_text(
        """<Summary dataVersion="4"><Property><Name>手動保存歩き</Name>
        <Author>検証</Author><StartAreaId>1</StartAreaId></Property></Summary>""",
        encoding="utf-8")
    (wsn / "Area" / "Area1.xml").write_text(
        """<Area><Property><Id>1</Id><Name>入口</Name></Property>
        <MenuCards><MenuCard><Property><Name>帰宿</Name></Property>
        <Events><Event><Ignitions><Number>1</Number></Ignitions>
        <Contents><End complete="True"/></Contents></Event></Events></MenuCard></MenuCards>
        <Events><Event><Ignitions><Number>1</Number></Ignitions>
        <Contents><Get type="Money" value="37"/></Contents></Event></Events></Area>""",
        encoding="utf-8")

    for number, (summary, reward) in enumerate(((next_folder / "Summary.wsm", 0),
                                                (wsn / "Summary.xml", 37))):
        path = directory / f"編集冒険{number}.json"
        request = inn_requests(path)
        state = request("inn_create", name="冒険の宿", initial_shared_money=4000)["result"]
        state = request("inn_add_member", name="確認", revision=state["revision"])["result"]
        previous = path.read_bytes()
        start = dict(command="start", path=str(summary), inn_path=str(path))
        click = dict(command="click", id=0)
        suspend = dict(command="suspend")
        current = request("inn_edit_begin", revision=state["revision"], edit_id=ids[0])["result"]
        opened, blocked, stopped = engine_requests(
            dict(start, edit_id=ids[0]),
            dict(command="inn_edit_commit", inn_path=str(path), edit_id=ids[0],
                 revision=current["revision"]),
            suspend,
        )
        assert opened["result"]["phase"] == "area", opened
        assert "active adventure" in blocked["error"]
        assert stopped["result"]["phase"] == "suspended", stopped
        assert path.read_bytes() == previous
        assert request("inn_get")["result"]["has_checkpoint"] is False
        assert "error" in request("resume")
        checkpoint = request("inn_edit_status", edit_id=ids[0])["result"]
        assert checkpoint["has_checkpoint"] and checkpoint["dirty"]
        refused = request("inn_edit_commit", edit_id=ids[0], revision=checkpoint["revision"])
        assert "resume or discard" in refused["error"]
        # Reopen in another process, then commit after return in that same
        # process, which must no longer treat the finished scenario as active.
        with subprocess.Popen([ENGINE], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              encoding="utf-8") as engine:
            def send(command, **fields):
                engine.stdin.write(encode_request(dict(command=command, **fields)))
                engine.stdin.flush()
                return json.loads(engine.stdout.readline())
            target = dict(inn_path=str(path), edit_id=ids[0])
            assert send("resume", **target)["result"]["phase"] == "area"
            assert send("click", id=0)["result"]["inn_saved"]
            work = send("inn_edit_status", **target)["result"]
            assert not work["has_checkpoint"] and path.read_bytes() == previous
            assert work["money"] == 4000 + reward
            assert send("inn_edit_commit", revision=work["revision"],
                        **target)["result"]["committed"]
            engine.stdin.close()
        after = request("inn_get")["result"]
        assert after["money"] == 4000 + reward

        # Explicit abandonment of a workspace keeps the live inn intact.
        previous = path.read_bytes()
        request("inn_edit_begin", revision=after["revision"], edit_id=ids[1])["result"]
        _, stopped = engine_requests(dict(start, edit_id=ids[1]), suspend)
        assert stopped["result"]["phase"] == "suspended"
        checkpoint = request("inn_edit_status", edit_id=ids[1])["result"]
        assert checkpoint["supports_revisioned_discard"]
        for stale in (previous.hex(), None):
            assert "error" in request("discard_adventure", edit_id=ids[1], revision=stale)
            assert request("inn_edit_status", edit_id=ids[1])["result"] == checkpoint
            assert path.read_bytes() == previous
        assert request("discard_adventure", edit_id=ids[1],
                       revision=checkpoint["revision"])["result"]["adventure_discarded"]
        assert path.read_bytes() == previous
        checkpoint = request("inn_edit_status", edit_id=ids[1])["result"]
        assert not checkpoint["has_checkpoint"]
        assert request("inn_edit_discard", edit_id=ids[1],
                       revision=checkpoint["revision"])["result"]["closed"]
        assert path.read_bytes() == previous

        # Old clients still autosave the same return immediately.
        _, returned = engine_requests(start, click)
        assert returned["result"]["inn_saved"]
        assert request("inn_get")["result"]["money"] == 4000 + reward * 2

    # Classic dialogue can be suspended without committing the departure inn.
    from coupon_roundtrip import write_classic_area
    from dialogue import message, node
    classic = directory / "Classic手動保存"
    write_summary(classic, 40000, "クラシックの手動保存テストです。")
    write_classic_area(classic, message("", "帰宿します。", [node(3, "", [], b"\x01")]))
    path = directory / "Classic編集冒険.json"
    request = inn_requests(path)
    state = request("inn_create", name="クラシック")["result"]
    state = request("inn_add_member", name="確認", revision=state["revision"])["result"]
    request("inn_edit_begin", revision=state["revision"], edit_id=ids[2])["result"]
    before = path.read_bytes()
    target = dict(inn_path=str(path), edit_id=ids[2])
    opened, stopped = engine_requests(
        dict(command="start", path=str(classic / "Summary.wsm"), **target),
        dict(command="suspend"),
    )
    resumed, returned = engine_requests(dict(command="resume", **target), CHOOSE)
    assert opened["result"]["message"] == "帰宿します。"
    assert stopped["result"]["phase"] == "suspended"
    assert resumed["result"]["scenario_format"] == "Classic"
    assert resumed["result"]["message"] == opened["result"]["message"]
    assert returned["result"]["inn_saved"]
    assert path.read_bytes() == before
    work = request("inn_edit_status", edit_id=ids[2])["result"]
    assert work["dirty"] and not work["has_checkpoint"]
    assert request("inn_edit_commit", edit_id=ids[2], revision=work["revision"])["result"]["closed"]
    assert path.read_bytes() != before


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        check_management(Path(folder))
        check_existing_inn(Path(folder))
        check_descriptions(Path(folder))
        check_adventurer_registration(Path(folder))
        check_inventory(Path(folder))
        check_formation_funds(Path(folder))
        check_edit_adventures(Path(folder))
        check_delete_slots(Path(folder))
        check_snapshot_slots(Path(folder))
    print("Inn creation, registration, enlistment, reordering, restart, and concurrent writes passed")
