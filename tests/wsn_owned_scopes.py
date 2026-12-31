"""WSN grants and ownership branches must consider individual and shared pockets."""
from pathlib import Path
import json
import tempfile
from zipfile import ZipFile

from engine_test_client import engine_requests
from wsn_scenario import SUMMARY


def grant(kind, scope, quantity=1):
    return f'<Get type="{kind}" id="1" targets="{scope}" number="{quantity}"/>'


def branch(kind, scope, quantity, yes, no, invert=False):
    return (f'<Branch type="{kind}" id="1" targets="{scope}" number="{quantity}" invert="{invert}">'
            f'<Contents>{talk(yes, "○")}{talk(no, "×")}</Contents></Branch>')


def talk(message, name=""):
    return f'<Talk type="Message" name="{name}"><Text>{message}</Text></Talk>'


def fixture(path, contents, kind="Skill", battle=None):
    card = (f'<{kind}Card><Property><Id>1</Id><Name>検証札</Name><Description>同一性</Description>'
            '<Level>1</Level><Target>None</Target><UseLimit>0</UseLimit>'
            f'<KeyCodes>K</KeyCodes></Property><Motions><Motion type="NoEffect"/></Motions></{kind}Card>')
    area = ('<Area><Property><Id>7</Id><Name>検証</Name></Property>'
            '<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>'
            + contents + '</ContentsLine></Contents></Event></Events></Area>')
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", SUMMARY)
        archive.writestr("Area/01.xml", area)
        archive.writestr(f"{kind}Card/01.xml", card)
        if battle:
            archive.writestr("Battle/01.xml", '<Battle><Property><Id>1</Id><Name>戦闘</Name></Property><EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards>'
                '<Events><Event><Ignitions><Number>5</Number></Ignitions><Contents><ContentsLine>'
                + battle + '</ContentsLine></Contents></Event></Events></Battle>')
            archive.writestr("CastCard/01.xml", '<CastCard><Property><Id>1</Id><Name>敵</Name><Level>1</Level><Life max="100">100</Life></Property></CastCard>')
        archive.writestr("CastCard/02.xml", '<CastCard><Property><Id>2</Id><Name>同行者</Name><Level>1</Level><Life max="100">100</Life></Property></CastCard>')


def check_skills(root):
    path = root / "skills.wsn"
    cases = [
        # Reboot GetContent maps Field and PartyAndBackpack to Backpack for
        # grants; the possession branch still searches the requested scope.
        (grant("Skill", "Field", 4) + branch("Skill", "Party", 3, "yes", "no"), "no"),
        (grant("Skill", "Field", 4) + branch("Skill", "Backpack", 6, "yes", "no"), "no"),
        (grant("Skill", "Field", 4) + branch("Skill", "Backpack", 4, "yes", "no"), "yes"),
        (grant("Skill", "PartyAndBackpack", 1) + branch("Skill", "PartyAndBackpack", 3, "yes", "no"), "no"),
        (grant("Skill", "PartyAndBackpack", 1) + branch("Skill", "PartyAndBackpack", 1, "yes", "no"), "yes"),
        (grant("Skill", "PartyAndBackpack", 1) + branch("Skill", "Field", 2, "yes", "no"), "no"),
        (grant("Skill", "Selected") + branch("Skill", "Random", 1, "yes", "no"), "yes"),
        (grant("Skill", "Backpack") + branch("Skill", "Backpack", 1, "yes", "no"), "yes"),
        ('<Get type="Cast" id="2"/>' + grant("Skill", "Npc") + branch("Skill", "Npc", 1, "yes", "no"), "yes"),
        ('<Get type="Cast" id="2"/>' + grant("Skill", "Npc") + branch("Skill", "Field", 1, "yes", "no"), "no"),
    ]
    for source, expected in cases:
        fixture(path, source)
        reply, = engine_requests(dict(command="start", path=str(path), member_levels=[1, 1]))
        assert reply.get("result", {}).get("message") == expected, (source, reply)
    fixture(path, '<Start type="Battle" id="1"/>',
        battle=grant("Skill", "Field", 1) + branch("Skill", "Enemy", 1, "yes", "no"))
    result, = engine_requests(dict(command="start", path=str(path), member_levels=[1]))
    assert result.get("result", {}).get("message") == "no", result
    fixture(path, '<Start type="Battle" id="1"/>',
        battle=grant("Skill", "Enemy", 1) + branch("Skill", "Enemy", 1, "yes", "no"))
    result, = engine_requests(dict(command="start", path=str(path), member_levels=[1]))
    assert result.get("result", {}).get("message") == "yes", result


def check_beasts(root):
    path = root / "beasts.wsn"
    for source, expected in [
        (grant("Beast", "Field", 2) + branch("Beast", "Party", 1, "yes", "no"), "yes"),
        (grant("Beast", "Field", 2) + branch("Beast", "Backpack", 4, "yes", "no"), "yes"),
        (grant("Beast", "PartyAndBackpack") + branch("Beast", "PartyAndBackpack", 3, "yes", "no"), "yes"),
        (grant("Beast", "Backpack") + branch("Beast", "Backpack", 1, "yes", "no", invert=True), "no"),
        (branch("Beast", "Backpack", 1, "yes", "no", invert=True), "yes"),
        (grant("Beast", "Random") + branch("Beast", "Random", 1, "yes", "no"), "yes"),
        (grant("Beast", "Selected") + branch("Beast", "Selected", 1, "yes", "no", invert=True), "no"),
        ('<Get type="Cast" id="2"/>' + grant("Beast", "Npc") + branch("Beast", "Npc", 1, "yes", "no"), "yes"),
        ('<Get type="Cast" id="2"/>' + grant("Beast", "Npc") + branch("Beast", "Field", 1, "yes", "no"), "no"),
    ]:
        fixture(path, source, kind="Beast")
        reply, = engine_requests(dict(command="start", path=str(path), member_levels=[1, 1]))
        assert reply.get("result", {}).get("message") == expected, (source, reply)
    fixture(path, '<Start type="Battle" id="1"/>', kind="Beast",
        battle=grant("Beast", "Field", 1) + branch("Beast", "Enemy", 1, "yes", "no"))
    result, = engine_requests(dict(command="start", path=str(path), member_levels=[1]))
    assert result.get("result", {}).get("message") == "yes", result
    # Multiple granted WSN attachments must remain individual save entries.
    inn = root / "beast-inn.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
        party=dict(money=0, backpack=[], members=[dict(name="Test", level=1, coupons={})]))), encoding="utf8")
    fixture(path, grant("Beast", "Backpack", 2) + '<End complete="False"/>', kind="Beast")
    result, = engine_requests(dict(command="start", path=str(path), inn_path=str(inn)))
    assert result.get("result", {}).get("inn_saved"), result
    fixture(path, branch("Beast", "Backpack", 2, "yes", "no"), kind="Beast")
    result, = engine_requests(dict(command="start", path=str(path), inn_path=str(inn)))
    assert result.get("result", {}).get("message") == "yes", result


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check_skills(Path(directory))
        check_beasts(Path(directory))
    print("WSN ownership scopes and skill/beast grant tests passed")
