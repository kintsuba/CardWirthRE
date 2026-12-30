"""Revisioned, explicitly requested inn utility funds and stamp mutations."""
from pathlib import Path
from tempfile import TemporaryDirectory
import json

from coupon_roundtrip import next_node, write_next_area, write_summary
from engine_test_client import engine_requests


def check_records(directory):
    inn = directory / "utility.json"

    def request(command, **fields):
        return engine_requests(dict(command=command, inn_path=str(inn), **fields))[0]

    def utility(command, view, **fields):
        return request(command, revision=view["revision"], utility_mode=True, **fields)

    def result(reply):
        assert "result" in reply, reply
        return reply["result"]

    def rejected(reply, before, message=None):
        assert "error" in reply, reply
        if message:
            assert message in reply["error"], reply
        assert inn.read_bytes() == before

    current = result(request("inn_create", name="旅人の宿", initial_shared_money=1000))
    assert current["supports_utility_records"]
    original = inn.read_bytes()
    rejected(request("inn_utility_funds", revision=current["revision"], money=0, shared_money=9000),
             original, "utility_mode")
    rejected(request("inn_utility_funds", revision=current["revision"], utility_mode=False, money=0, shared_money=9000),
             original, "utility_mode")
    rejected(utility("inn_utility_funds", current, money=1, shared_money=9000), original, "without a party")
    for invalid in [-1, 10_000_000, 1.2, "10", True, None]:
        rejected(utility("inn_utility_funds", current, money=0, shared_money=invalid), original)
    current = result(utility("inn_utility_funds", current, money=0, shared_money=9000))
    assert (current["money"], current["shared_money"]) == (0, 9000)
    state = result(request("inn_add_member", name="ミナ", revision=current["revision"]))
    assert (state["money"], state["shared_money"]) == (4000, 5000)

    # Ordinary redistribution still conserves the original total.
    rejected(request("inn_set_party_money", revision=state["revision"], money=9001), inn.read_bytes())
    current = result(utility("inn_utility_funds", state, money=10_000, shared_money=9_999_999))
    assert (current["money"], current["shared_money"]) == (10_000, 9_999_999)
    original = inn.read_bytes()
    rejected(utility("inn_utility_funds", state, money=0, shared_money=0), original, "changed by another session")
    assert result(utility("inn_utility_funds", current, money=10_000, shared_money=9_999_999))["revision"] == current["revision"]
    assert inn.read_bytes() == original

    # Exact title, not author/path; adjacent title variants remain independent.
    title = "街道の冒険 "
    def status(title, view, **optional):
        return result(utility("inn_utility_stamp_status", view, title=title, **optional))
    assert status(title,current) == dict(title=title,present=False,revision=current["revision"])
    for invalid in ["", "   ", "a\0b", None, False]:
        rejected(utility("inn_utility_stamp_set", current, title=invalid, present=True), original)
    for invalid in ["true", 1, None]:
        rejected(utility("inn_utility_stamp_set", current, title=title, present=invalid), original)
    current = result(utility("inn_utility_stamp_set", current, title=title, present=True))
    assert status(title,current)["present"] and not status(title.rstrip(),current)["present"]
    assert json.loads(inn.read_bytes())["completion_stamps"] == [title]
    # Idempotent set is not a save operation.
    original = inn.read_bytes()
    assert result(utility("inn_utility_stamp_set", current, title=title, present=True))["revision"] == current["revision"]
    assert inn.read_bytes() == original

    # An edit workspace is isolated and discard cancels all utility edits.
    edit_id = "ab" * 16
    edit = result(request("inn_edit_begin", revision=current["revision"], edit_id=edit_id))
    working = result(utility("inn_utility_stamp_set", current, edit_id=edit_id, title=title, present=False))
    working = result(utility("inn_utility_funds", working, edit_id=edit_id, money=222, shared_money=333))
    assert not status(title, working, edit_id=edit_id)["present"]
    assert status(title, current)["present"] and inn.read_bytes() == original
    assert result(request("inn_edit_discard", edit_id=edit_id, revision=working["revision"]))["closed"]
    assert inn.read_bytes() == original
    edit = result(request("inn_edit_begin", revision=current["revision"], edit_id=edit_id))
    working = result(utility("inn_utility_stamp_set", current, edit_id=edit_id, title=title, present=False))
    working = result(utility("inn_utility_funds", working, edit_id=edit_id, money=922, shared_money=933))
    assert result(request("inn_edit_commit", edit_id=edit_id, revision=working["revision"]))["committed"]
    current = result(request("inn_get"))
    assert (current["money"], current["shared_money"]) == (922,933)
    assert not status(title, current)["present"]

    folder = directory / "冒険"
    write_summary(folder, 70000, "確認")
    write_next_area(folder, next_node(0))
    def command(name, **fields):
        return dict(command=name, inn_path=str(inn), utility_mode=True,
                    revision=current["revision"], **fields)
    start, bad_funds, bad_stamp_read, bad_stamp_write, suspend = engine_requests(
        dict(command="start", path=str(folder/"Summary.wsm"), inn_path=str(inn)),
        command("inn_utility_funds", money=0, shared_money=0),
        command("inn_utility_stamp_status", title=title),
        command("inn_utility_stamp_set", title=title, present=True),
        dict(command="suspend"))
    assert start["result"]["members"]
    for bad in (bad_funds, bad_stamp_read, bad_stamp_write):
        assert "active adventure" in bad["error"], bad
    assert suspend["result"]["phase"] == "suspended"
    suspended = result(request("inn_get"))
    assert suspended["has_checkpoint"]
    original = inn.read_bytes()
    rejected(utility("inn_utility_funds", suspended, money=0, shared_money=0), original, "saved NEXT adventure")
    rejected(utility("inn_utility_stamp_status", suspended, title=title), original, "saved NEXT adventure")
    rejected(utility("inn_utility_stamp_set", suspended, title=title, present=True), original, "saved NEXT adventure")


if __name__ == "__main__":
    with TemporaryDirectory() as root:
        check_records(Path(root))
    print("Inn utility records verified.")
