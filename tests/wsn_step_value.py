"""WSN StepValue compares the same scope and labels as classic StepValue."""
from pathlib import Path
import json
import tempfile
from zipfile import ZipFile
from engine_test_client import engine_requests


def steps(values):
    return "<Steps>" + "".join(
        f'<Step default="{v}"><Name>{name}</Name>' + "<Value/>" * 5 + "</Step>"
        for name, v in values.items()
    ) + "</Steps>"


def branches():
    return ('<Talk type="Message" name="&gt;"><Text>greater</Text></Talk>'
            '<ContentsLine><Check type="Flag" flag="disabled" name="="/>'
            '<Talk type="Message"><Text>filtered</Text></Talk></ContentsLine>'
            '<Talk type="Message" name="="><Text>equal</Text></Talk>'
            '<Talk type="Message" name="="><Text>second equal</Text></Talk>'
            '<Talk type="Message" name="&lt;"><Text>less</Text></Talk>')


def comparison(children, first="from", second="to"):
    return f'<Branch type="StepValue" from="{first}" to="{second}"><Contents>{children}</Contents></Branch>'


def fixture(path, values, *, opening="", card=None, author="Tester"):
    summary = f'<Summary dataVersion="4"><Property><Name>Step comparison</Name><Author>{author}</Author><StartAreaId>1</StartAreaId></Property>' + steps(values) + '<Flags><Flag default="False"><Name>disabled</Name><True>Y</True><False>N</False></Flag></Flags></Summary>'
    event = f'<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>{opening}</Contents></Event></Events>' if opening else ""
    menus = '<MenuCards><MenuCard><Property><Name>Get card</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><Get type="Item" id="1" number="1" targets="Selected"/></Contents></Event></Events></MenuCard><MenuCard><Property><Name>End</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><End complete="False"/></Contents></Event></Events></MenuCard></MenuCards>'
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
    for name, values, contents, expected in (
        ("less", {"from": 1, "to": 2}, branches(), "less"),
        ("equal", {"from": 2, "to": 2}, branches(), "equal"),
        ("greater", {"from": 3, "to": 2}, branches(), "greater"),
        ("missing-from", {"to": 2}, branches(), None),
        ("missing-to", {"from": 2}, branches(), None),
        ("no-branch", {"from": 2, "to": 2}, '<Talk type="Message" name="&gt;"><Text>wrong</Text></Talk>', None),
    ):
        path = root / (name + ".wsn")
        opening = comparison(contents)
        fixture(path, values, opening=opening)
        first, = result(dict(command="start", path=str(path), party_size=1))
        if expected is None:
            assert first["phase"] == "area", (name, first)
        else:
            assert first.get("message") == expected, (name, first)

    # A card-local 'from' shadows its scene counterpart, while 'to' falls
    # back to the current scenario only when the original author/title match.
    path = root / "scope.wsn"
    foreign = root / "foreign.wsn"
    inn = root / "inn.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
        party=dict(money=0, backpack=[], members=[dict(name="Test", coupons={})]))), encoding="utf8")
    card = '<ItemCard><Property><Id>1</Id><Name>Compare</Name><Target>None</Target><UseLimit max="10">10</UseLimit></Property>' + steps({"from": 3}) + '<Events><Event><Contents>' + comparison(branches()) + '</Contents></Event></Events></ItemCard>'
    fixture(path, {"from": 0, "to": 2}, card=card)
    fixture(foreign, {"from": 0, "to": 2}, author="Different")
    start = dict(command="start", path=str(path), inn_path=str(inn))
    use = dict(command="use_item", member_slot=0, item_index=0)
    opened, got, compared, _, ended = result(start, dict(command="click", id=0), use, dict(command="choose", id=0), dict(command="click", id=1))
    assert compared["message"] == "greater" and ended["inn_saved"], compared
    opened, compared = result(dict(start, path=str(foreign)), use)
    assert compared["phase"] == "area", compared


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        verify(Path(tmp))
    print("WSN step comparison (ordering, checks, missing branch, card scope) passed.")
