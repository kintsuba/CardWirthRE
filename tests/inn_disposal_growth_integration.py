"""Integration: scenario awards, level-up and single-card disposal share a saved inn."""
import json
from pathlib import Path
import tempfile

from engine_test_client import engine_requests
from wsn_common_functions import fixture


def check(root):
    inn = root / "integration-inn.json"
    def request(command, **kw):
        reply, = engine_requests(dict(command=command, inn_path=str(inn), **kw))
        assert "result" in reply, reply
        return reply["result"]

    state = request("inn_create", name="Integration")
    state = request("inn_register_adventurer", name="Rin", revision=state["revision"],
                    profile=dict(sex="女性", age="若者", aptitude="標準型", traits=[],
                                 portrait=None))
    state = request("inn_enlist_adventurer", revision=state["revision"],
                    adventurer_id=state["adventurers"][0]["id"])
    starting_money = state["money"]
    shared_money = state["shared_money"]
    scenario = root / "reward.wsn"
    item = ('<ItemCard><Property><Id>1</Id><Name>Reward potion</Name>'
            '<Description>Reward card for integration</Description><Premium>Normal</Premium>'
            '<Price>101</Price><UseLimit max="3">3</UseLimit><Target>None</Target>'
            '</Property></ItemCard>')
    fixture(scenario, '<ContentsLine><Get type="Coupon" targets="Party" coupon="TestExperience" value="2"/>'
            '<Get type="Item" targets="Backpack" id="1" number="3"/>'
            '<Get type="Money" value="25"/><End complete="False"/></ContentsLine>', card=item)
    returned = request("start", path=str(scenario))
    assert returned["inn_saved"] and returned["finished"], returned
    members = returned["return_members"]
    assert len(members) == 1 and members[0]["level_before"] == 1 and members[0]["level_after"] == 2, members
    assert members[0]["ep_gain"] == 10, members

    inventory = request("inn_inventory")
    assert inventory["money"] == starting_money + 25 and inventory["shared_money"] == shared_money, inventory
    bag = inventory["backpack"]
    assert len(bag) == 1 and bag[0]["quantity"] == 3, bag
    sale = bag[0]["disposal"]["sell"]
    assert sale["allowed"] and sale["amount"] == 50 and sale["account"] == "money", sale
    payload = dict(revision=inventory["revision"], source="backpack", kind="item",
                   card_index=bag[0]["index"], action="sell",
                   expected_amount=50, expected_account="money")
    sold = request("inn_dispose_card", **payload)
    assert sold["backpack"][0]["quantity"] == 2, sold
    assert sold["money"] == inventory["money"] + 50 and sold["shared_money"] == shared_money, sold
    assert request("inn_inventory") == sold
    before = inn.read_bytes()
    stale, = engine_requests(dict(command="inn_dispose_card", inn_path=str(inn), **payload))
    assert "error" in stale and inn.read_bytes() == before, stale

    discarded = request("inn_dispose_card", revision=sold["revision"], source="backpack",
                        kind="item", card_index=sold["backpack"][0]["index"], action="discard")
    assert discarded["backpack"][0]["quantity"] == 1, discarded
    assert discarded["money"] == sold["money"] and discarded["shared_money"] == shared_money, discarded
    # The next successful return must not duplicate past EP, lose the remaining
    # sold stack, reset its metadata, or undo either financial transaction.
    second = root / "return.wsn"
    fixture(second, '<End complete="True"/>')
    returned = request("start", path=str(second))
    assert returned["inn_saved"] and returned["finished"], returned
    assert returned["return_members"][0]["ep_gain"] == 0, returned
    after = request("inn_inventory")
    assert after["backpack"][0]["quantity"] == 1, after
    assert after["backpack"][0]["disposal"]["sell"] == sale, after
    assert after["money"] == sold["money"] and after["shared_money"] == shared_money, after
    saved = json.loads(inn.read_bytes())
    member = saved["party"]["members"][0]
    assert member["level"] == 2 and member["coupons"]["＠ＥＰ"] == 10, member
    assert member["coupons"]["TestExperience"] == 2, member
    print("Scenario award -> level-up -> sell -> discard -> next return: PASS")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        check(Path(tmp))
