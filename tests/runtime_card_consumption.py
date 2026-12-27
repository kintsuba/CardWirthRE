"""Py-style deferred charges for automatic fighter cards and summons."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from wsn_card_move import event, line, result

CHOOSE = dict(command="choose", id=0)
SUSPEND = dict(command="suspend")
EXCHANGE = dict(command="set_battle_action", member_slot=0, hand_index=0)
ROUND = dict(command="start_battle_round")


def fixture(path, owner, kind, consume, mutation, uses):
    attr = "" if consume is None else f' consumecard="{consume}"'
    interruption = '' if consume == 'normal' else f'<Effect type="Break"{attr}/>'
    tag = kind + "Card"
    mutate = ""
    if mutation == "replace":
        mutate = (f'<Lose type="{kind}" id="1" targets="Selected" number="1"/>'
                  f'<Get type="{kind}" id="1" targets="Selected" number="1"/>')
    elif mutation == "preceding":
        mutate = f'<Lose type="{kind}" id="2" targets="Selected" number="1"/>'
    talk = '<Talk type="Message"><Text>Before break</Text></Talk>'
    if mutation:
        # Save after the mutation and resume with the new pocket layout.
        talk = mutate + talk
    local = ('<Variants><Variant defaulttype="Number" defaultvalue="0" initialize="None">'
             '<Name>Count</Name></Variant></Variants>')
    local_set = '<Set type="Variant" variant="Count"><Expression>VAR("Count") + 1</Expression></Set>'
    card = (f'<{tag}><Property><Id>1</Id><Name>Probe</Name><Description>active</Description>'
            '<Level>1</Level><Target>None</Target><EffectType>None</EffectType><ResistType>Unfail</ResistType>'
            f'<UseLimit max="{uses}">{uses}</UseLimit><Attachment>True</Attachment></Property>'
            + local + event(line(local_set + talk + interruption))
            + f'</{tag}>')
    other = card.replace('<Id>1</Id>', '<Id>2</Id>').replace('active</Description>', 'earlier</Description>')
    # The preceding item cannot be selected automatically; it remains a real pocket entry.
    other = other.split('<Variants>')[0] + f'</{tag}>'
    opening = ""
    if owner == "Party":
        opening += '<Get type="Beast" id="1" targets="Selected" number="1"/>'
    if owner == "Companion":
        opening += '<Get type="Cast" id="2" startaction="Now"/>'
    opening += '<Start type="Battle" id="1"/>'
    def pocket():
        links = ([2, 1] if mutation == "preceding" else [1])
        return f'<{tag}s>' + ''.join(f'<{tag}><Property><LinkId>{i}</LinkId></Property></{tag}>' for i in links) + f'</{tag}s>'
    cast = '<CastCard><Property><Id>{id}</Id><Name>Fighter</Name><Level>8</Level><Life max="9999">9999</Life>{status}</Property>{pocket}</CastCard>'
    enemy = cast.format(id=1, status='<Status><FaceUp duration="50"/>' + ('<Bind duration="50"/>' if owner != "Enemy" else '') + '</Status>',
                        pocket=pocket() if owner == "Enemy" else "")
    companion = cast.format(id=2, status="", pocket=pocket())
    pre = ""
    if kind == "Skill":
        scope = "Enemy" if owner == "Enemy" else "Npc"
        pre = event(line(f'<Branch type="RandomSelect"><CastRanges><CastRange>{scope}</CastRange></CastRanges></Branch>'
                         '<Effect name="○" targetm="Selected" effecttype="None" resisttype="Unfail"><Motions>'
                         '<Motion type="DealSkillCard" element="All"/></Motions></Effect>'), 5)
    battle = '<Battle><Property><Id>1</Id><Name>Battle</Name></Property><EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards>' + pre + '</Battle>'
    with ZipFile(path, "w") as z:
        z.writestr("Summary.xml", '<Summary dataVersion="4" wsnversion="4"><Property><Name>Runtime charge</Name><Author>Test</Author><StartAreaId>1</StartAreaId></Property></Summary>')
        z.writestr("Area/01.xml", '<Area><Property><Id>1</Id></Property>' + event(line(opening)) + '</Area>')
        z.writestr("Battle/01.xml", battle)
        z.writestr("CastCard/01.xml", enemy)
        if owner == "Companion":
            z.writestr("CastCard/02.xml", companion)
        z.writestr(f"{tag}/01.xml", card)
        z.writestr(f"{tag}/02.xml", other)


def pocket(saved, owner, kind):
    checkpoint = saved["next_checkpoint"]
    if owner == "Enemy":
        return checkpoint["battle"]["battle"]["enemies"]["0"][kind.lower()+"s"]
    if owner == "Companion":
        return checkpoint["fighters"]["companions"][0][kind.lower()+"s"]
    return checkpoint["fighters"]["party_beasts"]["0"]


def verify_target_event(root, owner, kind):
    root.mkdir()
    path = root / "test.wsn"
    inn = root / "inn.json"
    fixture(path, owner, kind, "normal", "", 2)
    with ZipFile(path) as archive:
        records = {name:archive.read(name).decode("utf8") for name in archive.namelist()}
    tag = kind + "Card"
    filename = f"{tag}/01.xml"
    records[filename] = records[filename].replace("<Target>None</Target>", "<Target>Enemy</Target>").replace(
        f"</{tag}>", '<Motions><Motion type="Damage" element="All" damagetype="Fixed" value="1"/></Motions>' + f"</{tag}>")
    ignition = ('<Events><Event><Ignitions><KeyCodes>Probe</KeyCodes></Ignitions><Contents>'
                '<ContentsLine><Talk type="Message"><Text>Target event</Text></Talk>'
                '<Effect type="Break" consumecard="False"/></ContentsLine></Contents></Event></Events>')
    records["Battle/01.xml"] = records["Battle/01.xml"].replace("</EnemyCard>", ignition + "</EnemyCard>")
    with ZipFile(path, "w") as archive:
        for name, xml in records.items():
            archive.writestr(name, xml)
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7, name="Test",
        party=dict(money=0, backpack=[], members=[dict(name="Test", level=8, coupons={})]))), encoding="utf8")
    resume = dict(command="resume", inn_path=str(inn))
    _, _, pending, target, stopped = result(dict(command="start", path=str(path), inn_path=str(inn)), EXCHANGE, ROUND, CHOOSE, SUSPEND)
    assert pending.get("message") == "Before break", pending
    assert target.get("message") == "Target event" and stopped["phase"] == "suspended", (target, stopped)
    saved = json.loads(inn.read_text(encoding="utf8"))
    assert saved["next_checkpoint"]["version"] == 7
    activation = saved["next_checkpoint"]["battle"]["activation"]
    assert activation["global_checked"] and "wsn_local" not in activation, activation
    restored, final, stopped = result(resume, CHOOSE, SUSPEND)
    assert restored["message"] == "Target event" and final["battle_round"] == 2, (restored, final)
    assert final["battle"]["enemies"][0]["hp"] == 9999
    cards = pocket(json.loads(inn.read_text(encoding="utf8")), owner, kind)
    assert cards[0]["uses"] == 2 and cards[0]["variables"]["variants"]["Count"]["Number"] == 1, cards
    print(owner, kind, "target-event break after card-local scope closed", flush=True)


def verify(root, owner, kind, consume, mutation="", *, legacy=False, uses=2):
    root.mkdir()
    path = root / "test.wsn"
    inn = root / "inn.json"
    fixture(path, owner, kind, consume, mutation, uses)
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7, name="Test",
        party=dict(money=0, backpack=[], members=[dict(name="Test", level=8, coupons={})]))), encoding="utf8")
    start = dict(command="start", path=str(path), inn_path=str(inn))
    resume = dict(command="resume", inn_path=str(inn))
    ready, stopped = result(start, SUSPEND)
    before = json.loads(inn.read_text(encoding="utf8"))
    initial = (ready["battle"]["enemies"][0]["owned_cards"][-1]["remaining_uses"]
               if owner == "Enemy" else pocket(before, owner, kind)[-1]["uses"])
    assert initial >= 1
    _, _, pending, stopped = result(resume, EXCHANGE, ROUND, SUSPEND)
    assert pending.get("message") == "Before break", (owner, kind, pending)
    assert stopped["phase"] == "suspended", stopped
    saved = json.loads(inn.read_text(encoding="utf8"))
    charge = saved["next_checkpoint"]["battle"]["activation"].get("runtime_charge")
    if mutation == "replace":
        assert charge is None, charge
    else:
        assert charge == {"pocket": kind, "index": 0}, charge
    cards = pocket(saved, owner, kind)
    assert cards[-1]["uses"] == initial, cards
    assert (saved["next_checkpoint"]["version"] == 7) == (mutation != "replace")
    if legacy:
        from engine_test_client import engine_requests
        original = inn.read_bytes()
        # A v7 save cannot be relabelled as an older save: the old engine
        # would silently ignore the pending charge and fail to spend it.
        saved["next_checkpoint"]["version"] = 2
        inn.write_text(json.dumps(saved), encoding="utf8")
        altered = inn.read_bytes()
        assert "error" in engine_requests(resume)[0]
        assert inn.read_bytes() == altered
        saved["next_checkpoint"]["version"] = 7
        saved["next_checkpoint"]["battle"]["activation"]["runtime_charge"]["index"] = 999
        inn.write_text(json.dumps(saved), encoding="utf8")
        altered = inn.read_bytes()
        assert "error" in engine_requests(resume)[0]
        assert inn.read_bytes() == altered
        saved = json.loads(original)
        cards = pocket(saved, owner, kind)
        # Old builds wrote the already-consumed count and no pending charge.
        saved["next_checkpoint"]["battle"]["activation"].pop("runtime_charge")
        saved["next_checkpoint"]["version"] = 2
        cards[-1]["uses"] -= 1
        inn.write_text(json.dumps(saved), encoding="utf8")
    if mutation == "replace":
        restored, stopped = result(resume, SUSPEND)
        assert restored["message"] == "Before break" and stopped["phase"] == "suspended", (restored, stopped)
    restored, finished, stopped = result(resume, CHOOSE, SUSPEND)
    assert restored.get("message") == "Before break", restored
    assert finished["phase"] == "battle" and finished["battle_round"] == 2, finished
    assert stopped["phase"] == "suspended", stopped
    action = [a for a in finished["battle_actions"] if a["card"]["name"] == "Probe"]
    assert len(action) == 1, action
    if consume != "normal":
        assert action[0]["effect"] == "interrupted", action
    else:
        assert action[0].get("effect") != "interrupted", action
    final = pocket(json.loads(inn.read_text(encoding="utf8")), owner, kind)
    expected = initial - int((consume is not False and mutation != "replace") or legacy)
    assert [c["uses"] for c in final] == ([] if kind == "Beast" and expected == 0 else [expected]), (owner, kind, consume, mutation, final)
    if final and not mutation and not legacy:
        assert final[0]["variables"]["variants"]["Count"]["Number"] == 1, final
    print(owner, kind, consume, mutation or "unchanged", initial, "->", expected, flush=True)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        root = Path(directory)
        owners = [(owner, kind) for owner in ("Enemy", "Companion") for kind in ("Item", "Skill", "Beast")]
        owners += [("Party", "Beast")]
        for owner, kind in owners:
            for consume in (False, True, None):
                verify(root / f"{owner}-{kind}-{consume}", owner, kind, consume)
        for owner, kind in (("Enemy", "Item"), ("Companion", "Item"), ("Enemy", "Skill"), ("Party", "Beast")):
            verify(root / f"{owner}-{kind}-replace", owner, kind, True, "replace")
        verify(root / "preceding", "Enemy", "Item", True, "preceding")
        verify(root / "legacy", "Enemy", "Item", True, legacy=True)
        for owner, kind in owners:
            verify(root / f"{owner}-{kind}-normal", owner, kind, "normal")
        for owner, kind in (("Enemy", "Item"), ("Companion", "Item"), ("Party", "Beast"), ("Enemy", "Beast")):
            for consume in (True, False):
                verify(root / f"{owner}-{kind}-last-{consume}", owner, kind, consume, uses=1)

        verify_target_event(root / "target-companion", "Companion", "Item")
        verify_target_event(root / "target-party", "Party", "Beast")
