"""Lose SelectedCard removes a concrete header, not every card of its name."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from engine_test_client import engine_requests
from wsn_scenario import SUMMARY
from wsn_owned_scopes import talk


def grant(kind, id, scope):
    return f'<Get type="{kind}" id="{id}" targets="{scope}" number="1"/>'


def lose(kind, scope="SelectedCard", id=0):
    return f'<Lose type="{kind}" id="{id}" targets="{scope}" number="99"/>'


def branch(key, scope, yes, no, select=False):
    return (f'<Branch type="KeyCode" targetkc="{scope}" keyCode="{key}" selectcard="{select}">'
        f'<Contents><ContentsLine><Start name="○"/>{yes}</ContentsLine>'
        f'<ContentsLine><Start name="×"/>{no}</ContentsLine></Contents></Branch>')


def card(kind, id, events=""):
    return (f'<{kind}Card><Property><Id>{id}</Id><Name>同名札</Name>'
        f'<Description>{id}</Description><Level>1</Level><Target>None</Target>'
        f'<UseLimit max="10">10</UseLimit><KeyCodes>K{id}</KeyCodes></Property>'
        f'{events}<Motions><Motion type="NoEffect"/></Motions></{kind}Card>')


def fixture(path, kind, source, *, use_event="", menus="", battle=None):
    area = ('<Area><Property><Id>7</Id></Property><Events><Event><Ignitions><Number>1</Number>'
        '</Ignitions><Contents><ContentsLine>'+ source + '</ContentsLine></Contents></Event></Events>'
        + menus + '</Area>')
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", SUMMARY)
        archive.writestr("Area/01.xml", area)
        archive.writestr(f"{kind}Card/01.xml", card(kind, 1))
        archive.writestr(f"{kind}Card/02.xml", card(kind, 2, use_event))
        if battle:
            archive.writestr("Battle/01.xml", '<Battle><Property><Id>1</Id></Property><EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards><Events><Event><Ignitions><Number>5</Number></Ignitions><Contents><ContentsLine>'+ battle + '</ContentsLine></Contents></Event></Events></Battle>')
            archive.writestr("CastCard/01.xml", '<CastCard><Property><Id>1</Id><Name>敵</Name><Level>8</Level><Life max="100">100</Life></Property></CastCard>')
        archive.writestr("CastCard/02.xml", '<CastCard><Property><Id>2</Id><Name>同行者</Name><Level>8</Level><Life max="100">100</Life></Property></CastCard>')


def check(root):
    path = root / "loss.wsn"
    for kind in ("Skill", "Item", "Beast"):
        for scope in ("Selected", "Backpack"):
            first = grant(kind, 1, scope) + grant(kind, 2, scope)
            after = branch("K1", scope, branch("K2", scope, talk("wrong remaining"), talk("correct")), talk("wrong deleted"))
            wrong = "Item" if kind != "Item" else "Beast"
            source = first + branch("K2", scope,
                lose(wrong) + lose(kind) + lose(kind) + after, talk("failed selection"), True)
            fixture(path, kind, source)
            result, = engine_requests(dict(command="start", path=str(path), member_levels=[8]))
            assert result.get("result", {}).get("message") == "correct", (kind, scope, result)
            # Removing an earlier pocket header must rebase the selected later header.
            source = first + branch("K2", scope,
                lose(kind, scope, id=1) + lose(kind) +
                branch("K2", scope, talk("wrong remaining"), talk("correct")), talk("failed selection"), True)
            fixture(path, kind, source)
            result, = engine_requests(dict(command="start", path=str(path), member_levels=[8]))
            assert result.get("result", {}).get("message") == "correct", (kind, scope, result)
        # Selecting and deleting a card in a battle area leaves the other copy.
        battle = grant(kind, 1, "Selected") + grant(kind, 2, "Selected") + branch("K2", "Selected",
            lose(kind) + branch("K1", "Selected", branch("K2", "Selected", talk("wrong remaining"), talk("correct")), talk("wrong deleted")),
            talk("failed selection"), True)
        fixture(path, kind, '<Start type="Battle" id="1"/>', battle=battle)
        result, = engine_requests(dict(command="start", path=str(path), member_levels=[8]))
        assert result.get("result", {}).get("message") == "correct", (kind, result)
    # Self-deleting active card must not charge a different same-name card.
    for kind, command, index in (("Item", "use_item", "item_index"), ("Skill", "use_skill", "skill_index")):
        inn = root / (kind + ".json")
        inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
            party=dict(money=0, backpack=[], members=[dict(name="Test", level=8, coupons={})]))), encoding="utf8")
        events = '<Events><Event><Contents><ContentsLine>' + lose(kind) + talk("gone #c") + '</ContentsLine></Contents></Event></Events>'
        menus = '<MenuCards><MenuCard><Property><Name>帰る</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><End complete="False"/></Contents></Event></Events></MenuCard></MenuCards>'
        fixture(path, kind, grant(kind, 1, "Selected")+grant(kind, 2, "Selected"), use_event=events, menus=menus)
        replies = engine_requests(dict(command="start", path=str(path), inn_path=str(inn)),
            dict(command=command, member_slot=0, **{index:1}), dict(command="suspend"))
        assert "".join(span["text"] for span in replies[1]["result"]["spans"]) == "gone 同名札", (kind, replies)
        assert replies[2].get("result", {}).get("phase") == "suspended", (kind,replies)
        restored, area, ended = engine_requests(dict(command="resume", inn_path=str(inn)),
            dict(command="choose",id=0), dict(command="click",id=0))
        assert "".join(span["text"] for span in restored["result"]["spans"]) == "gone 同名札", restored
        assert ended["result"]["inn_saved"], ended
        saved = json.loads(inn.read_text(encoding="utf8"))
        pocket = saved["party"]["members"][0]["items" if kind == "Item" else "skills"]
        assert len(pocket)==1, (kind, pocket)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        check(Path(directory))
    print("WSN selected card loss and resume passed")
