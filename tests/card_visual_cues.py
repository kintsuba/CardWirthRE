"""Ordered, qualitative card cues; the old visual and numerical contracts stay intact."""
import base64
import json
import struct
from pathlib import Path
import tempfile
from zipfile import ZipFile

from script_wait import Client

CARDS = [
    ("Damage all", "Damage", "Unfail", "Horizontal", True),
    ("Heal all", "Heal", "Unfail", "None", True),
    ("Avoid all", "Damage", "Avoid", "Horizontal", True),
    ("Resist all", "Damage", "Resist", "Reverse", True),
    ("No effect", "NoEffect", "Unfail", "None", True),
    ("Drain", "Absorb", "Unfail", "Vertical", False),
]


# Generated non-musical test artwork, no third-party assets.
def test_art():
    width = height = 24
    pixels = b"".join(bytes((187,31,217)) if 2 <= x < 22 and 2 <= y < 22 else b"\0\0\0"
                      for y in range(height) for x in range(width))
    return b"BM" + struct.pack("<IHHI",54+len(pixels),0,0,54) + struct.pack("<IiiHHIIiiII",40,width,height,1,24,0,len(pixels),0,0,0,0) + pixels


def event(body, ignition=1):
    return f'<Events><Event><Ignitions><Number>{ignition}</Number></Ignitions><Contents><ContentsLine>{body}</ContentsLine></Contents></Event></Events>'


def make_fixture(path, *, battle=False, name="Card cue probe", dialogue=True):
    path.parent.mkdir(parents=True, exist_ok=True)
    damage = '<Effect targetm="Party" resisttype="Unfail" effecttype="None" visual="None"><Motions><Motion type="Damage" damagetype="Fixed" value="8"/></Motions></Effect>'
    grant = "".join(f'<Get type="Item" id="{i}" targets="Party"/>' for i in range(1, len(CARDS)+1))
    opening = damage + grant + ('<Start type="Battle" id="1"/>' if battle else '')
    with ZipFile(path, "w") as z:
        z.writestr("Summary.xml", f'<Summary dataVersion="4" wsnversion="4"><Property><Name>{name}</Name><Author>Test</Author><StartAreaId>1</StartAreaId></Property></Summary>')
        z.writestr("Area/01.xml", '<Area><Property><Id>1</Id><Name>Probe</Name></Property>' + event(opening) + '</Area>')
        z.writestr("Material/Probe.bmp", test_art())
        for i, (label, motion, check, visual, allrange) in enumerate(CARDS, 1):
            talk = event('<Talk type="Message"><Text>Card event</Text></Talk>') if dialogue and i == 1 else ""
            target = "Enemy" if battle and motion != "Heal" else "Party"
            art = "<ImagePath>Material/Probe.bmp</ImagePath>" if i == 1 else ""
            z.writestr(f"ItemCard/{i:02}.xml", f'<ItemCard><Property><Id>{i}</Id><Name>{label}</Name>{art}<Target allrange="{str(allrange)}">{target}</Target><EffectType>None</EffectType><ResistType>{check}</ResistType><SuccessRate>-5</SuccessRate><VisualEffect>{visual}</VisualEffect><UseLimit max="5">5</UseLimit></Property><Motions><Motion type="{motion}" element="All" damagetype="Fixed" value="4"/></Motions>{talk}</ItemCard>')
        if battle:
            z.writestr("Battle/01.xml", '<Battle><Property><Id>1</Id><Name>Probe</Name></Property><EnemyCards spreadtype="Auto">' + ''.join(f'<EnemyCard><Property><Id>{i}</Id></Property></EnemyCard>' for i in (1,2)) + '</EnemyCards></Battle>')
            for i in (1,2):
                z.writestr(f"CastCard/{i:02}.xml", f'<CastCard><Property><Id>{i}</Id><Name>Enemy {i}</Name><Level>1</Level><Life max="100">100</Life><Status><Bind duration="100"/></Status></Property></CastCard>')
    return path


def frames(view):
    return view.get("visual_events", [])


def cues(view):
    return [e for e in frames(view) if e["kind"] in ("card_use", "card_result")]


def results(view):
    return [e for e in cues(view) if e["kind"] == "card_result"]


def use(view, name):
    matches = [e for e in cues(view) if e["kind"] == "card_use"]
    assert len(matches) == 1 and matches[0]["card"]["name"] == name and matches[0]["card"]["kind"] == "item", view
    if name == CARDS[0][0]:
        assert base64.b64decode(matches[0]["card"]["image_base64"]) == test_art(), matches
    else:
        assert "image_base64" not in matches[0]["card"], matches
    assert matches[0]["actor"] == {"side": "party", "id": 0}, view
    return matches[0]


def verify(root):
    path = make_fixture(root / "field.wsn")
    inn = root / "inn.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7, name="Probe",
        party=dict(money=0, backpack=[], members=[dict(name=n, coupons={}, level=10) for n in ("First","Second")]),
        adventurers=[])), encoding="utf8")
    with Client() as c:
        first = c.result("start", path=str(path), inn_path=str(inn), visual_playback=True)
        assert not cues(first) and not frames(first), first
        started = c.result("use_item", member_slot=0, item_index=0)
        assert started["message"] == "Card event", started
        assert use(started, CARDS[0][0])["battle_id"] is None
        assert not results(started), started
        assert c.result("suspend")["phase"] == "suspended"
    with Client() as c:
        resumed = c.result("resume", inn_path=str(inn))
        assert not cues(resumed), resumed
        done = c.result("choose", id=0)
        assert [e["kind"] for e in frames(done)] == ["card_effect", "card_result"] * 2, done
        assert [(e["target"]["id"],e["outcome"],e["life"]) for e in results(done)] == [(0,"applied","damage"),(1,"applied","damage")], done
        for index, outcome, life in [(1,"applied","heal"),(2,"avoided",None),(3,"resisted","damage"),(4,"no_effect",None),(5,"applied","damage")]:
            extra = {"target_member_slot":1} if index == 5 else {}
            view = c.result("use_item", member_slot=0, item_index=index, **extra)
            use(view, CARDS[index][0]); rows = results(view)
            if index == 5:
                assert [(e["target"]["id"], e.get("life")) for e in rows] == [(1,"damage"),(0,"absorb")], view
            else:
                assert [(e["target"]["id"],e["outcome"],e.get("life")) for e in rows] == [(i,outcome,life) for i in (0,1)], view
            if index in (1,2,4):
                assert not any(e["kind"] == "card_effect" for e in frames(view)), view
            assert all("damage" not in e and "hp_recovered" not in e and "hp" not in e for e in cues(view)), view
    with Client() as c:
        first = c.result("start", path=str(path), party_size=2, member_levels=[10,10], visual_playback=False)
        assert "visual_events" not in first
        view = c.result("use_item", member_slot=0, item_index=0)
        assert "visual_events" not in view
    print("WSN card use, authored None/avoid/resist, damage/heal/absorb, multi-target order, resume and opt-out OK")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        verify(Path(temp))
