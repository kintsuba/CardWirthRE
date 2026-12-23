"""WSN FlagValue compares local flags without exposing foreign scenario flags."""
from pathlib import Path
import json
import tempfile
from zipfile import ZipFile
from engine_test_client import engine_requests


def flags(values):
    return "<Flags>" + "".join(
        f'<Flag default="{value}"><Name>{name}</Name><True>Y</True><False>N</False></Flag>'
        for name, value in values.items()
    ) + "</Flags>"


def branches():
    return ('<Talk type="Message" name="×"><Text>different</Text></Talk>'
            '<ContentsLine><Check type="Flag" flag="disabled" name="○"/>'
            '<Talk type="Message"><Text>filtered</Text></Talk></ContentsLine>'
            '<Talk type="Message" name="○"><Text>equal</Text></Talk>')


def comparison(children, first="from", second="to"):
    return f'<Branch type="FlagValue" from="{first}" to="{second}"><Contents>{children}</Contents></Branch>'


def fixture(path, values, *, opening="", card=None, author="Tester"):
    summary = (f'<Summary dataVersion="4"><Property><Name>Flag comparison</Name><Author>{author}</Author>'
               '<StartAreaId>1</StartAreaId></Property>' + flags(dict(disabled="False", **values)) + '</Summary>')
    event = f'<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>{opening}</Contents></Event></Events>' if opening else ""
    menus = ('<MenuCards><MenuCard><Property><Name>Get card</Name></Property>'
             '<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>'
             '<Get type="Item" id="1" number="1" targets="Selected"/>'
             '</Contents></Event></Events></MenuCard><MenuCard><Property><Name>End</Name></Property>'
             '<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>'
             '<End complete="False"/></Contents></Event></Events></MenuCard></MenuCards>')
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", summary)
        archive.writestr("Area/01.xml", f'<Area><Property><Id>1</Id><Name>Start</Name></Property>{event}{menus}</Area>')
        if card:
            archive.writestr("ItemCard/01.xml", card)


def result(*commands):
    replies = engine_requests(*commands)
    assert all("result" in reply for reply in replies), replies
    return [reply["result"] for reply in replies]


def verify(root):
    for name, values, expected in (
        ("equal-true", {"from": "True", "to": "True"}, "equal"),
        ("equal-false", {"from": "False", "to": "False"}, "equal"),
        ("different", {"from": "True", "to": "False"}, "different"),
        ("missing-first", {"to": "False"}, None),
        ("missing-second", {"from": "True"}, None),
    ):
        path = root / (name + ".wsn")
        fixture(path, values, opening=comparison(branches()))
        first, = result(dict(command="start", path=str(path), party_size=1))
        if expected is None:
            assert first["phase"] == "area", (name, first)
        else:
            assert first.get("message") == expected, (name, first)

    path = root / "scope.wsn"
    foreign = root / "foreign.wsn"
    inn = root / "inn.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
        party=dict(money=0, backpack=[], members=[dict(name="Test", coupons={})]))), encoding="utf8")
    card = ('<ItemCard><Property><Id>1</Id><Name>Compare</Name><Target>None</Target>'
            '<UseLimit max="10">10</UseLimit></Property>' + flags({"from": "True"}) +
            '<Events><Event><Contents>' + comparison(branches()) + '</Contents></Event></Events></ItemCard>')
    fixture(path, {"from": "False", "to": "True"}, card=card)
    fixture(foreign, {"from": "False", "to": "True"}, author="Different")
    start = dict(command="start", path=str(path), inn_path=str(inn))
    use = dict(command="use_item", member_slot=0, item_index=0)
    _, _, compared, _, ended = result(start, dict(command="click", id=0), use,
        dict(command="choose", id=0), dict(command="click", id=1))
    assert compared["message"] == "equal" and ended["inn_saved"], compared
    _, compared = result(dict(start, path=str(foreign)), use)
    assert compared["message"] == "different", compared


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        verify(Path(tmp))
    print("WSN flag comparison (boolean branches, checks, missing and local/foreign scope) passed.")
