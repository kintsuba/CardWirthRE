"""WSN environment changes through area, battle, and suspend/resume."""
from pathlib import Path
import json
import tempfile
from zipfile import ZipFile
from engine_test_client import engine_requests


def command(name, **fields):
    return dict(command=name, **fields)


def results(*commands):
    replies = engine_requests(*commands)
    assert all("result" in reply for reply in replies), replies
    return [reply["result"] for reply in replies]


def event(ignition, content):
    return (f'<Event><Ignitions><Number>{ignition}</Number></Ignitions>'
            f'<Contents><ContentsLine>{content}</ContentsLine></Contents></Event>')


def menu(name, content):
    return f'<MenuCard><Property><Name>{name}</Name></Property><Events>{event(1, content)}</Events></MenuCard>'


def summary(initial=""):
    return (f'<Summary dataVersion="5"><Property><Name>Environment tests</Name><Author>Tester</Author>'
            f'<StartAreaId>1</StartAreaId>{initial}</Property>'
            '<Flags><Flag default="True"><Name>Visible</Name><True>Y</True><False>N</False></Flag></Flags></Summary>')


def area(id, menus="", opening=""):
    return f'<Area><Property><Id>{id}</Id><Name>Area</Name></Property><Events>{opening}</Events><MenuCards>{menus}</MenuCards></Area>'


def check_area(root):
    path = root / "environment.wsn"
    default_off = '<PartyEnvironment><Backpack>Disable</Backpack></PartyEnvironment>'
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", summary(default_off))
        archive.writestr("Area/01.xml", area(1,
            menu("Enable", '<Change type="Environment" backpack="Enable"/>') +
            menu("Disable and move", '<Change type="Environment" backpack="Disable"/>'
                 '<Change type="Area" id="2"/>') +
            menu("Leave", '<End complete="False"/>')))
        archive.writestr("Area/02.xml", area(2,
            menu("Set unrelated", '<Change type="Environment" gameover="NotSet" runaway="Disable"/>') +
            menu("Enable", '<Change type="Environment" backpack="Enable" runaway="NotSet"/>') +
            menu("Leave", '<End complete="False"/>')))

    inn = root / "inn.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
        party=dict(money=0, backpack=[], members=[dict(name="Test", coupons={}, level=10)]))), encoding="utf8")
    start = command("start", path=str(path), inn_path=str(inn))
    resume = command("resume", inn_path=str(inn))
    inv = command("adventure_inventory")
    equip = command("equip_skill", member_slot=0, backpack_index=0)
    opened, blocked, move_blocked, enabled, accessed, paused_enabled = engine_requests(
        start, inv, equip, command("click", id=0), inv, command("suspend"))
    assert opened["result"]["restrictions"]["backpack"] is True, opened
    assert "disabled backpack access" in blocked["error"] and "disabled backpack access" in move_blocked["error"], (blocked, move_blocked)
    assert enabled["result"]["restrictions"]["backpack"] is False and "backpack" in accessed["result"], (enabled, accessed)
    assert paused_enabled["result"]["phase"] == "suspended", paused_enabled
    restored_enabled, accessed2, moved, still_blocked, paused = engine_requests(
        resume, inv, command("click", id=1), inv, command("suspend"))
    assert restored_enabled["result"]["restrictions"]["backpack"] is False and "backpack" in accessed2["result"], (restored_enabled, accessed2)
    assert moved["result"]["restrictions"]["backpack"] is True and "disabled backpack access" in still_blocked["error"], (moved, still_blocked)
    assert paused["result"]["phase"] == "suspended", paused
    restored, unchanged, blocked, enabled, inventory, done = engine_requests(
        resume, command("click", id=0), inv, command("click", id=1), inv, command("click", id=2))
    assert restored["result"]["restrictions"]["backpack"] is True, restored
    assert unchanged["result"]["restrictions"]["backpack"] is True and "disabled backpack access" in blocked["error"], (unchanged, blocked)
    assert enabled["result"]["restrictions"]["backpack"] is False and "backpack" in inventory["result"], (enabled, inventory)
    assert done["result"]["finished"] and done["result"]["inn_saved"], done
    reset, = results(start)
    assert reset["restrictions"]["backpack"] is True, reset


def check_battle(root):
    def fight(name, initial, opening, round_end):
        path = root / (name + ".wsn")
        with ZipFile(path, "w") as archive:
            archive.writestr("Summary.xml", summary(initial))
            archive.writestr("Area/01.xml", area(1, opening=event(1, '<Start type="Battle" id="1"/>')))
            archive.writestr("Battle/01.xml", '<Battle><Property><Id>1</Id><Name>Battle</Name>'
                '<RunAway>True</RunAway></Property><EnemyCards><EnemyCard><Property><Id>1</Id>'
                '<Flag>Visible</Flag></Property></EnemyCard></EnemyCards>'
                f'<Events>{event(5, opening)}{event(6, round_end)}'
                + event(2, '<Talk type="Message"><Text>escaped</Text></Talk>') + '</Events></Battle>')
            archive.writestr("CastCard/01.xml", '<CastCard><Property><Id>1</Id><Name>Enemy</Name>'
                '<Level>1</Level><Life max="50">50</Life><Status><Bind duration="20"/>'
                '</Status></Property></CastCard>')
        return path

    enable = '<Change type="Environment" gameover="Enable" runaway="Enable" backpack="Enable"/>'
    disable = '<Change type="Environment" gameover="Disable" runaway="Disable" backpack="Disable"/>'
    damage = '<Effect targetm="Party" effecttype="None" resisttype="Unfail"><Motions><Motion type="Damage" damagetype="Max" value="0"/></Motions></Effect>'
    setup = '<PartyEnvironment><GameOver>Disable</GameOver><RunAway>Disable</RunAway><Backpack>Disable</Backpack></PartyEnvironment>'
    path = fight("enable-battle", setup, enable, damage)
    ready, defeated = results(command("start", path=str(path), member_levels=[3]), command("start_battle_round"))
    assert ready["can_escape"] is True and ready["restrictions"]["backpack"] is False, ready
    assert defeated["phase"] == "battle_defeat", defeated

    path = fight("disable-battle", "", disable, damage)
    inn = root / "battle-inn.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=7,
        party=dict(money=0,backpack=[],members=[dict(name="Test",coupons={},level=3)]))),encoding="utf8")
    ready, denied, round2, paused = engine_requests(command("start", path=str(path), inn_path=str(inn)),
        command("escape_battle"), command("start_battle_round"), command("suspend"))
    assert ready["result"]["can_escape"] is False and ready["result"]["restrictions"]["backpack"] is True, ready
    assert "escape is disabled" in denied["error"], denied
    assert round2["result"]["phase"] == "battle" and round2["result"]["battle_round"] == 2, round2
    assert paused["result"]["phase"] == "suspended", paused
    restored, denied2, round3 = engine_requests(command("resume", inn_path=str(inn)),
        command("escape_battle"), command("start_battle_round"))
    assert restored["result"]["can_escape"] is False and restored["result"]["restrictions"]["backpack"] is True, restored
    assert "escape is disabled" in denied2["error"] and round3["result"]["phase"] == "battle", (denied2, round3)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        check_area(root)
        check_battle(root)
    print("WSN environment changes, restrictions, transitions and fresh-process resume passed.")
