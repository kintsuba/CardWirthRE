"""WSN Branch/Status enhancement signs, inverse predicate and target selection."""
import json
from pathlib import Path
import tempfile
from zipfile import ZipFile
from engine_test_client import engine_requests


def line(contents):
    return f"<ContentsLine>{contents}</ContentsLine>"


def select(slot, contents):
    return ('<Branch type="Select" method="Valued"><Coupons>'
            f'<Coupon value="1">＿{"１２３"[slot - 1]}</Coupon></Coupons>'
            "<Contents>" + line('<Start name="○"/>' + contents) + "</Contents></Branch>")


def branch(scope, status, invert):
    return (f'<Branch type="Status" targetm="{scope}" status="{status}" invert="{str(invert)}">'
            '<Contents><Talk type="Message" name="○"><Text>yes [#m]</Text></Talk>'
            '<Talk type="Message" name="×"><Text>no [#m]</Text></Talk></Contents></Branch>')


def enhance(suffix, value):
    return ('<Effect targetm="Selected" resisttype="Unfail" effecttype="None">'
            f'<Motions><Motion type="Enhance{suffix}" duration="10" value="{value}"/></Motions>'
            '</Effect>')


def fixture(path, opening, *, battle=False):
    def event(contents, number):
        return (f'<Events><Event><Ignitions><Number>{number}</Number></Ignitions>'
                f'<Contents>{contents}</Contents></Event></Events>')
    summary = ('<Summary dataVersion="4"><Property><Name>Status</Name><Author>Test</Author>'
               '<StartAreaId>1</StartAreaId></Property></Summary>')
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", summary)
        archive.writestr("Area/01.xml", '<Area><Property><Id>1</Id></Property>'
                         + event('<Start type="Battle" id="1"/>' if battle else opening, 1)
                         + '</Area>')
        if battle:
            archive.writestr("Battle/01.xml", '<Battle><Property><Id>1</Id></Property>'
                             '<EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards>'
                             + event(opening, 5) + '</Battle>')
            archive.writestr("CastCard/01.xml", '<CastCard><Property><Id>1</Id><Name>Foe</Name>'
                             '<Level>1</Level><Life max="30">30</Life></Property></CastCard>')


def verify(root):
    path = root / "test.wsn"
    inn = root / "inn.json"
    members = [dict(name=n, level=10, coupons={}) for n in ("First", "Second", "Third")]
    def start(opening, expect, *, battle=False, reversed_party=False):
        inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
            party=dict(money=0, backpack=[], members=[
                dict(member, coupons={"：Ｒ": 0}) if reversed_party else member
                for member in members]))), encoding="utf8")
        fixture(path, opening, battle=battle)
        reply, = engine_requests(dict(command="start", path=str(path), inn_path=str(inn)))
        assert "result" in reply, reply
        got = reply["result"]["message"]
        if expect.endswith("["):
            assert got.startswith(expect), (got, expect)
        else:
            assert got == expect, (got, expect)

    # Exercise both area and battle execution paths for the signed effects.
    for battle in (False, True):
        for suffix in ("Action", "Avoid", "Resist", "Defense"):
            for prefix, value in (("Up", 3), ("Down", -3), ("Up", -3), ("Down", 3), ("Up", 0), ("Down", 0)):
                status = prefix + suffix
                expected = value != 0 and ((value > 0) == (prefix == "Up"))
                for invert in (False, True):
                    yes = expected != invert
                    start(select(1, enhance(suffix, value) + branch("Selected", status, invert)),
                          ("yes" if yes else "no") + " [First]", battle=battle)

        # Existential inversion: first nonmatching member selected; universal
        # inversion: first original match selected on failure.
        start(select(2, enhance("Action", 4) + branch("Random", "UpAction", False)), "yes [Second]", battle=battle)
        start(select(2, enhance("Action", 4) + branch("Random", "UpAction", True)), "yes [First]", battle=battle)
        start(select(2, enhance("Action", 4) + branch("Party", "UpAction", False)), "no [First]", battle=battle)
        start(select(2, enhance("Action", 4) + select(3, branch("Party", "UpAction", True))), "no [Second]", battle=battle)
        start(select(3, branch("Party", "UpAction", True)), "yes [Third]", battle=battle)
        start(select(3, branch("Random", "UpAction", False)), "no [Third]", battle=battle)
        start(select(3, branch("Selected", "Alive", True)), "no [Third]", battle=battle)
        start(select(3, branch("Selected", "Alive", False)), "yes [Third]", battle=battle)
        for scope in ("Random", "Party", "Selected"):
            start(branch(scope, "Alive", True), "no [", battle=battle, reversed_party=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        verify(Path(tmp))
    print("WSN status signs, inversion and target selection passed.")
