"""Regression for real WSN event branch/assignment evaluation."""
from pathlib import Path
from tempfile import TemporaryDirectory
from xml.sax.saxutils import escape
from zipfile import ZipFile
import json

from engine_test_client import engine_requests


def branch(expression):
    return (f'<Branch type="Variant"><Expression>{escape(expression)}</Expression><Contents>'
            '<Talk type="Message" name="○"><Text>yes</Text></Talk>'
            '<Talk type="Message" name="×"><Text>no</Text></Talk>'
            '</Contents></Branch>')


def fixture(path, event, definitions="", card=None, author="Tester", menus=""):
    summary = ('<Summary dataVersion="4"><Property><Name>Common functions</Name>'
               f'<Author>{author}</Author><StartAreaId>1</StartAreaId></Property>'
               f'{definitions}</Summary>')
    events = (f'<Events><Event><Ignitions><Number>1</Number></Ignitions>'
              f'<Contents>{event}</Contents></Event></Events>') if event else ""
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", summary)
        archive.writestr("Area/01.xml", '<Area><Property><Id>1</Id><Name>Start</Name></Property>'
                         + events + menus + '</Area>')
        if card:
            archive.writestr("ItemCard/01.xml", card)


def result(*commands):
    replies = engine_requests(*commands)
    assert all("result" in reply for reply in replies), replies
    return [reply["result"] for reply in replies]


def verify(root):
    # Test functions through the event interpreter, including nested calls and
    # invalid assignments retaining the old value.
    valid = [
        'LEN("日本😀") = 3',
        'FIND("本", "日本本", 3) = 3',
        'LEFT("日本😀", 2) = "日本"',
        'RIGHT("日本😀", 2) = "本😀"',
        'MID("日本😀", 2, 1) = "本"',
        'VALUE(" -0.25 ") = -0.25',
        'DICE(3, 1) = 3',
        'LEN(RIGHT("冒険者", VALUE("2"))) = 2',
    ]
    for index, expression in enumerate(valid):
        path = root / f"common-{index}.wsn"
        fixture(path, branch(expression))
        first, = result(dict(command="start", path=str(path), party_size=1))
        assert first.get("message") == "yes", (expression, first)
    path = root / "assignment.wsn"
    definitions = ('<Variants><Variant defaulttype="String" defaultvalue="original">'
                   '<Name>text</Name></Variant></Variants>')
    fixture(path, '<ContentsLine><Set type="Variant" variant="text"><Expression>'
            'MID("日本😀", 2)</Expression></Set><Set type="Variant" variant="text">'
            '<Expression>VALUE("invalid")</Expression></Set>'
            + branch('VAR("text") = "本😀"') + '</ContentsLine>', definitions)
    first, = result(dict(command="start", path=str(path), party_size=1))
    assert first.get("message") == "yes", first


def verify_metadata(root):
    scene = ('<Steps><Step default="1"><Name>S</Name><Value>零</Value><Value>一</Value>'
             '<Value>二</Value></Step><Step default="0" spchars="True"><Name>expand</Name>'
             '<Value>%F%</Value></Step></Steps>'
             '<Flags><Flag default="True"><Name>F</Name><True>真</True><False>偽</False></Flag>'
             '<Flag default="False" spchars="True"><Name>expand</Name><True>$S$</True>'
             '<False>$S$</False></Flag></Flags>')
    valid = [
        'STEPTEXT("S") = "一"',
        'STEPTEXT("S", 2.9) = "二"',
        'STEPTEXT("S", -0.9) = "零"',
        'STEPMAX("S") = 2',
        'FLAGTEXT("F") = "真"',
        'FLAGTEXT("F", FALSE) = "偽"',
        'STEPTEXT("expand") = "真"',
        'FLAGTEXT("expand") = "一"',
    ]
    invalid = ['STEPTEXT("S", -1) = ""', 'STEPTEXT("S", 3) = ""',
               'FLAGTEXT("F", 1) = ""', 'STEPMAX("missing") = -1',
               'FLAGTEXT("missing") = ""', 'STEPTEXT("missing") = ""']
    for index, (expression, expected) in enumerate(
            [(x, "yes") for x in valid] + [(x, "no") for x in invalid]):
        path = root / f"metadata-{index}.wsn"
        fixture(path, branch(expression), scene)
        first, = result(dict(command="start", path=str(path), party_size=1))
        assert first.get("message") == expected, (expression, first)

    # A card-local label shadows the scene label. References to scene variables
    # are legal only when the card's original scenario identity matches.
    local = ('<Steps><Step default="0"><Name>S</Name><Value>局所</Value>'
             '</Step></Steps><Flags><Flag default="True" spchars="True">'
             '<Name>expand</Name><True>$S$</True><False>偽</False></Flag></Flags>')
    card = ('<ItemCard><Property><Id>1</Id><Name>Probe</Name><Target>None</Target>'
            '<UseLimit max="10">10</UseLimit></Property>' + local +
            '<Events><Event><Contents>' +
            branch('STEPTEXT("S") = "局所" AND STEPMAX("S") = 0 AND '
                   'FLAGTEXT("expand") = "局所" AND FLAGTEXT("F") = "真"') +
            '</Contents></Event></Events></ItemCard>')
    menu = ('<MenuCards><MenuCard><Property><Name>Get card</Name></Property><Events>'
            '<Event><Ignitions><Number>1</Number></Ignitions><Contents>'
            '<Get type="Item" id="1" targets="Selected"/></Contents></Event>'
            '</Events></MenuCard><MenuCard><Property><Name>End</Name></Property>'
            '<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>'
            '<End complete="False"/></Contents></Event></Events></MenuCard></MenuCards>')
    same = root / "metadata-local.wsn"
    foreign = root / "metadata-foreign.wsn"
    fixture(same, "", scene, card, menus=menu)
    fixture(foreign, "", scene, author="Other", menus=menu)
    inn = root / "metadata-inn.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
        party=dict(money=0, backpack=[], members=[dict(name="Test", coupons={})]))), encoding="utf8")
    start = dict(command="start", path=str(same), inn_path=str(inn))
    use = dict(command="use_item", member_slot=0, item_index=0)
    _, _, compared, _, ended = result(start, dict(command="click", id=0), use,
                                    dict(command="choose", id=0), dict(command="click", id=1))
    assert compared["message"] == "yes" and ended["inn_saved"], compared
    _, compared = result(dict(start, path=str(foreign)), use)
    assert compared.get("message") == "no", compared


def verify_names(root):
    path = root / "ordered-names.wsn"
    read_path = root / "ordered-names-read.wsn"
    inn = root / "ordered-names-inn.json"
    # A legacy RE save imported from a different engine contains source ordering
    # (including duplicate title names), but no new order metadata yet.
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
        gossips=["Z rumor", "A rumor"],
        party=dict(money=0, backpack=[], members=[dict(name="Test",
            coupons={"A": 2, "Z": 0, "個人資産123sp": 0},
            source_profile=dict(original_coupons=[["Z", 0], ["A", 1], ["A", 2],
                                                  ["個人資産123sp", 0]]))]))),
        encoding="utf8")
    initial = ('COUPONTEXT(1, 1) = "Z" AND FINDCOUPON(1,"A",3) = 3 AND '
               'VALUE(MID(COUPONTEXT(1, FINDCOUPON(1, "個人資産*sp")),5,3)) = 123 AND '
               'FINDCOUPON(1,"A",0) = 0 AND COUPONTEXT(0,1) = "" AND '
               'FINDCOUPON(99,"*") = 0 AND COUPONTEXT(1,99) = "" AND '
               'FINDGOSSIP("* rumor") = 1 AND GOSSIPTEXT(1) = "Z rumor" AND '
               'FINDGOSSIP("A*",2) = 2 AND FINDGOSSIP("Z*",2) = 0 AND GOSSIPTEXT(0) = ""')
    fixture(read_path, branch(initial))
    first, = result(dict(command="start", path=str(read_path), inn_path=str(inn)))
    assert first.get("message") == "yes", first

    mutation = (
        '<Get type="Coupon" targets="Party" coupon="A" value="5"/>'
        '<Lose type="Coupon" targets="Party" coupon="Z"/>'
        '<Get type="Coupon" targets="Party" coupon="New" value="7"/>'
        '<Get type="Gossip" gossip="Z rumor"/>'
        '<Lose type="Gossip" gossip="Z rumor"/>'
        '<Get type="Gossip" gossip="Z rumor"/>'
        '<Get type="Gossip" gossip="M rumor"/>'
    )
    final = ('COUPONTEXT(1,1) = "個人資産123sp" AND COUPONTEXT(1,2) = "A" AND '
             'COUPONTEXT(1,3) = "New" AND FINDCOUPON(1,"A",3) = 0 AND '
             'COUPONVALUE(1,"A") = 5 AND GOSSIPTEXT(1) = "A rumor" AND '
             'FINDGOSSIP("[ZM]*") = 2 AND GOSSIPTEXT(3) = "M rumor"')
    end = ('<MenuCards><MenuCard><Property><Name>End</Name></Property><Events>'
           '<Event><Ignitions><Number>1</Number></Ignitions><Contents>'
           '<End complete="False"/></Contents></Event></Events></MenuCard></MenuCards>')
    fixture(path, '<ContentsLine>' + mutation + branch(final) + '</ContentsLine>', menus=end)
    opened, _, finished = result(dict(command="start", path=str(path), inn_path=str(inn)),
                                 dict(command="choose", id=0), dict(command="click", id=0))
    assert opened.get("message") == "yes" and finished.get("inn_saved"), (opened, finished)
    saved = json.loads(inn.read_text(encoding="utf8"))
    # A and New give 12 points. Returning at level 4 appends the growth coupons.
    assert saved["party"]["members"][0]["coupon_order"] == [
        "個人資産123sp", "A", "New", "＠レベル原点", "＠ＥＰ", "＠レベル上限",
    ], saved
    assert saved["gossips"] == ["A rumor", "Z rumor", "M rumor"], saved
    fixture(read_path, branch(final))
    first, = result(dict(command="start", path=str(read_path), inn_path=str(inn)))
    assert first.get("message") == "yes", first

    # An authored WSN companion keeps its XML title order, not alphabetic order.
    cast_path = root / "cast-names.wsn"
    cast_expression = ('COUPONTEXT(2,1) = "Z" AND COUPONTEXT(2,2) = "A" AND '
                       'FINDCOUPON(2,"A*") = 2')
    cast_menu = ('<MenuCards><MenuCard><Property><Name>Check</Name></Property><Events>'
                 '<Event><Ignitions><Number>1</Number></Ignitions><Contents>' +
                 branch(cast_expression) +
                 '</Contents></Event></Events></MenuCard></MenuCards>')
    fixture(cast_path, '<ContentsLine><Get type="Cast" id="2"/>' +
            branch(cast_expression) + '</ContentsLine>', menus=cast_menu)
    with ZipFile(cast_path, "a") as archive:
        archive.writestr("CastCard/02.xml", '<CastCard><Property><Id>2</Id>'
                         '<Name>Friend</Name><Level>1</Level><Life max="10">10</Life>'
                         '<Coupons><Coupon value="0">Z</Coupon><Coupon value="0">A</Coupon>'
                         '</Coupons></Property></CastCard>')
    first, _, _ = result(dict(command="start", path=str(cast_path), inn_path=str(inn)),
                         dict(command="choose", id=0), dict(command="suspend"))
    assert first.get("message") == "yes", first
    _, reopened = result(dict(command="resume", inn_path=str(inn)), dict(command="click", id=0))
    assert reopened.get("message") == "yes", reopened


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        verify(Path(tmp))
        verify_metadata(Path(tmp))
        verify_names(Path(tmp))
    print("WSN common text, numeric, dice, step, flag and ordered name functions passed.")
