"""WSN Branch/Battle obeys battle ID, victory context and foreign-card rule."""
import json
from pathlib import Path
import tempfile
from zipfile import ZipFile
from engine_test_client import engine_requests


def talk(name, body):
    return f'<Talk type="Message" name="{name}"><Text>{body}</Text></Talk>'


def branch(*children):
    return '<Branch type="Battle"><Contents>' + "".join(children) + '</Contents></Branch>'


BRANCH = branch(talk("8", "other"), talk("  3 ", "battle 3"), talk("Default", "default"))


def event(contents, number=1):
    return (f'<Event><Ignitions><Number>{number}</Number></Ignitions>'
            f'<Contents>{contents}</Contents></Event>')


def fixture(path, opening="", *, card=None, author="Tester", battle=None):
    summary = (f'<Summary dataVersion="4"><Property><Name>Battle comparison</Name><Author>{author}</Author>'
               '<StartAreaId>1</StartAreaId></Property></Summary>')
    menus = ('<MenuCards><MenuCard><Property><Name>Get card</Name></Property><Events>'
             + event('<Get type="Item" id="1" targets="Selected" number="1"/>')
             + '</Events></MenuCard><MenuCard><Property><Name>End</Name></Property><Events>'
             + event('<End complete="False"/>') + '</Events></MenuCard></MenuCards>')
    if battle is not None:
        opening = '<Start type="Battle" id="3"/>'
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", summary)
        archive.writestr("Area/01.xml", '<Area><Property><Id>1</Id></Property>'
                         + ("<Events>" + event(opening) + "</Events>" if opening else "") + menus + "</Area>")
        if card:
            archive.writestr("ItemCard/01.xml", card)
        if battle is not None:
            archive.writestr("Battle/03.xml", '<Battle><Property><Id>3</Id></Property>'
                             '<EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards>'
                             f'<Events>{battle}</Events></Battle>')
            archive.writestr("CastCard/01.xml", '<CastCard><Property><Id>1</Id><Name>Foe</Name>'
                             '<Level>1</Level><Life max="30">30</Life><Status><Bind duration="10"/></Status>'
                             '</Property></CastCard>')


def result(*commands):
    replies = engine_requests(*commands)
    assert all("result" in reply for reply in replies), replies
    return [reply["result"] for reply in replies]


def verify(root):
    path = root / "battle.wsn"
    start = dict(command="start", path=str(path), party_size=1)
    for label in ("-1", "Default"):
        fixture(path, branch(talk("3", "wrong"), talk(label, "outside")))
        first, = result(start)
        assert first["message"] == "outside", first
    fixture(path, branch(talk("3", "wrong")))
    first, = result(start)
    assert first["phase"] == "area", first

    fixture(path, battle=event(BRANCH, 5))
    first, = result(start)
    assert first["message"] == "battle 3", first

    # A real fatal effect during the starting event, then the normal round
    # detects the victory and enters its ignition.
    kill = ('<Branch type="RandomSelect"><CastRanges><CastRange>Enemy</CastRange></CastRanges>'
            '<Contents><ContentsLine><Start name="○"/>'
            '<Effect targetm="Selected" effecttype="None" resisttype="Unfail">'
            '<Motions><Motion type="Damage" damagetype="Max" value="1"/></Motions>'
            '</Effect></ContentsLine></Contents></Branch>')
    fixture(path, battle=event(kill, 5) + event(BRANCH, 1))
    opened, won = result(start, dict(command="start_battle_round"))
    assert won.get("battle_result") == "victory" and won["message"] == "battle 3", won

    # Foreign WSN cards don't map the local ID, they take the first child.
    host = root / "foreign.wsn"
    inn = root / "inn.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
        party=dict(money=0, backpack=[], members=[dict(name="Test", coupons={})]))), encoding="utf8")
    card = ('<ItemCard><Property><Id>1</Id><Name>Branch</Name><Target>None</Target>'
            '<UseLimit max="10">10</UseLimit></Property>'
            '<Events><Event><Contents>' + BRANCH + '</Contents></Event></Events></ItemCard>')
    fixture(path, card=card)
    fixture(host, author="Different")
    start = dict(command="start", path=str(path), inn_path=str(inn))
    use = dict(command="use_item", member_slot=0, item_index=0)
    _, _, compared, _, ended = result(start, dict(command="click", id=0), use,
                                        dict(command="choose", id=0), dict(command="click", id=1))
    assert compared["message"] == "default" and ended["inn_saved"], compared
    _, compared = result(dict(start, path=str(host)), use)
    assert compared["message"] == "other", compared


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        verify(Path(tmp))
    print("WSN Battle branch (area, active, victory and foreign card) passed.")
