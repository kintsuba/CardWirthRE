"""Opt-in numeric presentation and debug disclosure through JSONL, no gameplay changes."""
import json
from pathlib import Path
import tempfile

from coupon_roundtrip import CHOOSE, write_summary, write_classic_area, next_message, next_node, write_next_area
from dialogue import message, classic_effect, node
from enemy_owned_cards import next_fixture
from jpdc_checkpoint import make_inn
from next_combat_cards import write_fixture, card, life_motion, HEAL, ATTACK, cast, effect
from skill_roundtrip import next_menu
from script_wait import Client
from suspend_area import classic_battle_fixture, wsn_battle_fixture
from wsn_status import fixture as wsn_fixture, line as wsn_line


def no_new_fields(value):
    if isinstance(value, dict):
        assert "numeric_details" not in value and "debug_details" not in value, value
        assert value.get("kind") != "life_change", value
        if status := value.get("card_status"):
            assert "hp" not in status and "max_hp" not in status, status
        for child in value.values():
            no_new_fields(child)
    elif isinstance(value, list):
        for child in value:
            no_new_fields(child)


def life_changes(view):
    return [event for event in view.get("visual_events", []) if event.get("kind") == "life_change"]


def enemy_views(root, reversed_duration=1):
    summary = next_fixture(root, reversed_duration=reversed_duration)
    with Client() as c:
        c.result("start", path=str(summary), party_size=2, member_coupons=[[], []])
        base = c.result("click", id=0)
        no_new_fields(base)
        baseline = base["battle"]["enemies"]
        assert len(baseline) == 4
        numeric = c.result("numeric_snapshot", numeric_display="numeric")["battle"]["enemies"]
        exposed, concealed, reversed_, empty = numeric
        assert exposed["numeric_details"]["status"]["hp"] == 100
        assert exposed["numeric_details"]["physical"]["strength"] == 6
        assert exposed["owned_cards"][0]["numeric_details"]["motions"]
        assert "numeric_details" not in concealed and "hp" not in concealed
        assert "debug_details" not in concealed and "owned_cards" not in concealed
        assert "numeric_details" not in reversed_ and "owned_cards" not in reversed_
        assert ("hp" in reversed_) == bool(reversed_duration)
        debug = c.result("numeric_snapshot", numeric_display="debug")["battle"]["enemies"]
        assert [row["id"] for row in debug] == [row["id"] for row in baseline]
        assert debug[1]["debug_details"]["hp"] == 100
        assert len(debug[1]["debug_details"]["owned_cards"]) == 3
        assert "hp" not in debug[1] and "owned_cards" not in debug[1]
        assert debug[2]["debug_details"] == {"hp": 100, "max_hp": 100}, debug[2]
        assert "owned_cards" not in debug[2]
        again = c.result("numeric_snapshot", numeric_display="numeric")
        assert "debug_details" not in again["battle"]["enemies"][1]
        assert "debug_details" not in again["battle"]["enemies"][2]
        no_new_fields(c.result("numeric_snapshot"))
        later = c.result("start_battle_round")
        no_new_fields(later)
        assert "owned_cards" not in later["battle"]["enemies"][0]


def inn_profile(root):
    root.mkdir()
    inn = root / "inn.json"
    make_inn(inn)
    save = json.loads(inn.read_bytes())
    member = save["party"]["members"][0]
    member["aptitudes"] = {"physical":[1,2,3,4,5,6],"mental":[-1,2,3,-4,5],
                          "innate":{"flags":0,"weaknesses":0,"avoidance":1,"resistance":2,"defense":-3}}
    member["items"] = [{"id":1,"name":"Potion","quantity":1,"origin":str(root),
                        "next_wid":list(card(root, 3, 1, "Potion", 2, life_motion(0, 2)))}]
    inn.write_text(json.dumps(save, ensure_ascii=False), encoding="utf8")
    before = inn.read_bytes()
    with Client() as c:
        base = c.result("inn_inspect_member", inn_path=str(inn), member_slot=0)
        no_new_fields(base)
        numer = c.result("inn_inspect_member", inn_path=str(inn), member_slot=0, numeric_display="numeric")
        details = numer["details"]["numeric_details"]
        assert details["physical"]["dexterity"] == 1 and details["mental"]["cautious"] == -4
        assert details["innate"]["defense"] == -3
        assert "status" not in details
        motion = numer["cards"][0]["numeric_details"]["motions"][0]
        assert motion["kind"] == "heal" and motion["amount"] == 2, motion
        assert inn.read_bytes() == before
        scenario = root / "scenario"
        write_summary(scenario, 40000, "Numeric member")
        write_classic_area(scenario, message("", "hello"))
        c.result("start", path=str(scenario/"Summary.wsm"), inn_path=str(inn), numeric_display="numeric")
        snapshot = c.result("numeric_snapshot", numeric_display="numeric")
        member = snapshot["members"][0]["details"]["numeric_details"]
        assert member["status"]["hp"] == member["status"]["max_hp"] > 0
        assert member["status"]["enhancements"]["defense"] == {"value":0,"turns":0}
        no_new_fields(c.result("numeric_snapshot"))
    assert inn.read_bytes() == before


def checkpoint_modes(root, fixture, expected_hp):
    root.mkdir()
    path = fixture(root / "scenario")
    inn = root / "inn.json"
    make_inn(inn)
    with Client() as c:
        start = c.result("start", path=str(path), inn_path=str(inn), numeric_display="debug")
        assert start["message"] == "Battle opening"
        assert start["members"][0]["card_status"]["hp_segments"] == 5
        assert start["members"][0]["card_status"]["hp"] == start["members"][0]["card_status"]["max_hp"]
        enemy = start["battle"]["enemies"][0]
        assert "hp" not in enemy and enemy["debug_details"]["max_hp"] == expected_hp, enemy
        assert c.result("suspend")["phase"] == "suspended"
    with Client() as c:
        restored = c.result("resume", inn_path=str(inn))
        assert restored["message"] == "Battle opening", restored
        assert restored["members"][0]["card_status"]["hp_segments"] == 5
        no_new_fields(restored)
        debug = c.result("numeric_snapshot", numeric_display="debug")
        assert debug["battle"]["enemies"][0]["debug_details"]["max_hp"] == expected_hp
        no_new_fields(c.result("numeric_snapshot"))
        ready = c.result("choose", id=0, numeric_display="numeric")
        assert ready["phase"] == "battle"
        assert "debug_details" not in ready["battle"]["enemies"][0]
        assert "hp" not in ready["battle"]["enemies"][0]


def field_card_status(root, format_):
    root.mkdir()
    inn = root / "inn.json"
    inn.write_text(json.dumps({"format": "reiwa-cardwirth-inn", "version": 7,
        "party": {"members": [{"name": "First", "coupons": {}, "level": 2},
                              {"name": "Second", "coupons": {}, "level": 2}],
                  "money": 0, "backpack": []}}), encoding="utf8")
    before = inn.read_bytes()
    if format_ == "Classic":
        scenario = root / "scenario"
        write_summary(scenario, 40000, "Field gauge")
        recovery = classic_effect(6, [life_motion(0, 0, 2)], message("", "Recovered"))
        action = classic_effect(6, [life_motion(1, 8)], message("", "Damaged", [recovery]))
        write_classic_area(scenario, action)
        path = scenario / "Summary.wsm"
    elif format_ == "NEXT":
        scenario = root / "scenario"
        write_summary(scenario, 70000, "Field gauge")
        recovery = effect(2, life_motion(0, 0, 2), next_message("Recovered"))
        action = effect(2, life_motion(1, 8), next_message("Damaged", recovery))
        write_next_area(scenario, action)
        path = scenario / "Summary.wsm"
    else:
        path = root / "field.wsn"
        def motion(kind, mode, value):
            return f'<Motion type="{kind}" damagetype="{mode}" value="{value}"/>'
        def effect_xml(motions):
            return ('<Effect targetm="Party" resisttype="Unfail" effecttype="None">'
                    f'<Motions>{motions}</Motions></Effect>')
        def talk(text):
            return f'<Talk type="Message"><Text>{text}</Text></Talk>'
        wsn_fixture(path, wsn_line(
            effect_xml(motion("Damage", "Fixed", 8) + '<Motion type="Bind" duration="10"/>')
            + talk("Damaged") + effect_xml(motion("Heal", "Max", 0) + '<Motion type="DisBind"/>')
            + talk("Recovered")))

    def statuses(response):
        return [member["card_status"] for member in response["members"]]

    def assert_standard(rows, *expected):
        assert all("hp" not in row and "max_hp" not in row for row in rows), rows
        assert [row["injury"] for row in rows] == list(expected), rows

    with Client() as c:
        opened = c.result("start", path=str(path), inn_path=str(inn))
        assert opened["phase"] == "message" and opened["message"] == "Damaged", opened
        standard = statuses(opened)
        assert_standard(standard, "injured", "injured")
        assert all(0 < row["hp_segments"] <= 5 for row in standard), standard
        if format_ == "Py":
            assert all("bind" in row["status_effects"] for row in standard), standard
        for mode in ("numeric", "debug", "numeric"):
            rows = statuses(c.result("numeric_snapshot", numeric_display=mode))
            for row, coarse in zip(rows, standard):
                assert (row["hp"] * 5 + row["max_hp"] - 1) // row["max_hp"] == coarse["hp_segments"], row
                assert {k: v for k, v in row.items() if k not in ("hp", "max_hp")} == coarse
        assert statuses(c.result("numeric_snapshot")) == standard
        recovered = c.result("choose", id=0, numeric_display="numeric")
        assert recovered["message"] == "Recovered", recovered
        rows = statuses(recovered)
        assert all(row["hp"] == row["max_hp"] and row["hp_segments"] == 5
                   and row["injury"] == "healthy" and not row["status_effects"] for row in rows), rows
        area = c.result("choose", id=0)
        assert area["phase"] == "area", area
        assert_standard(statuses(area), "healthy", "healthy")
        assert all(row["hp_segments"] == 5 for row in statuses(area))
    assert inn.read_bytes() == before


def companion_vanish(root):
    write_summary(root, 70000, "Numeric companion disappearance")
    (root / "Mate1.wid").write_bytes(cast("Guide", 1, False))
    # An event selects the companion and applies damage then disappearance.
    # The actor can no longer be displayed, so there must not be a life popup.
    vanish = next_node(11, children=[next_message("Gone")],
                       payload=bytes([0,0,4,2,0,0,1,2]) + life_motion(1, 1, 1)
                       + bytes([6,8,7,0,0,0,0,0]))
    select = next_node(70, children=[
        next_node(0, "○", [vanish]), next_message("Select failed", name="×")
    ], payload=b"\4\1\1\1")
    join = next_node(26, children=[select], payload=b"\1")
    write_next_area(root, next_node(0), [next_menu("Join and vanish", join, 250)])
    for mode in ("standard", "numeric", "debug"):
        with Client() as c:
            c.result("start", path=str(root/"Summary.wsm"), party_size=2,
                     visual_playback=True, numeric_display=mode)
            after = c.result("click", id=0, numeric_display=mode)
            assert after["message"] == "Gone", after
            assert not after["companions"], after
            assert not life_changes(after), after


def battle_changes(root, absorb=False):
    path = write_fixture(root)
    if absorb:
        (root/"Item2.wid").write_bytes(card(
            root, 3, 2, ATTACK, 3, life_motion(2, 500), all_targets=True, visual=2,
            events=[next_message("攻撃カードの使用時イベントです。")], keycodes=["訓練攻撃"],
        ))
    with Client() as c:
        def request(command, **kw):
            return c.result(command, numeric_display="numeric", **kw)
        start = request("start", path=str(path), visual_playback=True, party_size=2,
                        member_levels=[2, 2], member_names=["first","second"])
        changes = life_changes(start)
        assert [e["target"] for e in changes] == [{"side":"party","id":0},{"side":"party","id":1}], changes
        assert all(e["damage"] > 0 and e["hp_recovered"] == 0 for e in changes)
        ready = request("choose", id=0)
        healed = request("use_item", member_slot=0, item_index=0, target_member_slot=1)
        changes = life_changes(healed)
        assert changes == [{"kind":"life_change","target":{"side":"party","id":1},
                            "damage":0,"hp_recovered":healed["item_used"]["targets"][0]["hp_recovered"]}], changes
        assert changes[0]["hp_recovered"] > 0
        combat = request("click", id=0)
        attack = combat["battle_hands"][0][1]
        assert attack["name"] == ATTACK and attack["numeric_details"]["motions"][0]["kind"] == ("absorb" if absorb else "damage")
        assert all("hp" not in x and "debug_details" not in x for x in combat["battle"]["enemies"])
        request("set_battle_action", member_slot=0, hand_index=1)
        request("set_battle_action", member_slot=1, hand_index=0)
        replies = [request("start_battle_round")]
        for _ in range(6):
            replies.append(request("choose", id=0))
        hits = [change for result in replies for change in life_changes(result) if change["target"]["side"] == "enemy"]
        assert [e["target"]["id"] for e in hits] == [0,1], hits
        assert all(e["damage"] > 0 and e["hp_recovered"] == 0 for e in hits)
        if absorb:
            healing = [change for result in replies for change in life_changes(result)
                       if change["target"] == {"side":"party","id":0} and change["hp_recovered"] > 0]
            assert len(healing) == 1, healing
            ordered = [change for result in replies for change in life_changes(result)]
            assert ordered.index(hits[0]) < ordered.index(healing[0]) < ordered.index(hits[1]), ordered
    with Client() as c:
        start = c.result("start", path=str(path), visual_playback=True, party_size=2,
                         member_levels=[2,2], member_names=["first","second"])
        assert not life_changes(start)
        no_new_fields(start)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temporary:
        path = Path(temporary)
        enemy_views(path / "enemies")
        enemy_views(path / "undisclosed_reversed", reversed_duration=0)
        inn_profile(path / "profiles")
        checkpoint_modes(path / "classic", classic_battle_fixture, 17)
        checkpoint_modes(path / "wsn", wsn_battle_fixture, 12)
        for format_ in ("Classic", "NEXT", "Py"):
            field_card_status(path / ("field-" + format_), format_)
        companion_vanish(path / "vanish")
        battle_changes(path / "effects")
        battle_changes(path / "absorb", absorb=True)
    print("Numeric modes, safe snapshot, hidden/reversed enemy exclusions and damage/heal notifications OK.")
