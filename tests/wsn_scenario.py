"""Run the same WSN through the protocol as a folder and as a compressed archive."""

import argparse
from decimal import Decimal
import json
import math
from pathlib import Path
import struct
import tempfile
import wave
from zipfile import ZIP_DEFLATED, ZipFile

from engine_test_client import engine_requests


ART = (b"BM" + struct.pack("<IHHI", 58, 0, 0, 54)
       + struct.pack("<IiiHHIIiiII", 40, 1, 1, 1, 24, 0, 4, 0, 0, 0, 0) + b"\x28\x44\x66\x00")
SUMMARY = f"""<Summary dataVersion="2"><Property>
<Name>風待ちの塔</Name><Author>検証係</Author>
<Description>依頼です。\n来たれ冒険者。</Description>
<ImagePath>Material/塔.bmp</ImagePath><Level min="1" max="3"/><StartAreaId>7</StartAreaId>
</Property><Flags><Flag default="False"><Name>開門</Name><True>開</True><False>閉</False></Flag></Flags>
<Steps><Step default="0"><Name>段階</Name><Value>最初</Value><Value>到着</Value></Step>
<Step default="0"><Name>回数</Name>{"<Value/>" * 64}</Step></Steps>
<Variants><Variant defaulttype="Number" defaultvalue="2"><Name>進度</Name></Variant></Variants></Summary>"""
OPENING = """<Area><Property><Id>7</Id><Name>塔の入口</Name></Property>
<BgImages><BgImage mask="False"><ImagePath>Material/塔.bmp</ImagePath>
<Location left="0" top="0"/><Size width="632" height="420"/></BgImage></BgImages>
<MenuCards><MenuCard><Property><Name>門</Name><Flag>開門</Flag>
<ImagePath>Material/塔.bmp</ImagePath><Description>塔の門です。</Description></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
<Change type="Area" id="8"/></Contents></Event></Events></MenuCard></MenuCards>
<Events>
<Event><Ignitions><Number>2</Number></Ignitions><Contents><End type="BadEnd"/></Contents></Event>
<Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
<Start/><Talk type="Message"><Text>門はまだ%開門%じています。</Text></Talk>
<Call type="Package" call="3"/>
</ContentsLine></Contents></Event></Events></Area>"""
DESTINATION = """<Area><Property><Id>8</Id><Name>塔の中</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
<Branch type="Variant"><Expression>VAR("進度") = 3</Expression><Contents>
<Talk type="Message" name="○"><Text>%開門%いた門の奥へ入りました。</Text><Contents>
<Effect name="未対応の効果"/><End name="帰宿する" complete="True"/>
<Change type="Area" name="奥を探索する" id="9"/>
<Check type="Step" name="未到着" step="段階" value="0" comparison="="/>
<Check type="Step" name="到着済み" step="段階" value="1" comparison="="/>
<Check type="Step" name="回数を確認" step="回数" value="60" comparison="="/>
</Contents></Talk>
<End name="×" complete="False"/>
</Contents></Branch></Contents></Event></Events></Area>"""
PACKAGE = """<Package><Property><Id>3</Id><Name>開門</Name></Property>
<Events><Event><Contents><ContentsLine>
<Start/><Set type="Step" step="段階" value="1"/>
<Set type="Variant" variant="進度"><Expression>VAR("進度") + 1</Expression></Set>
<Set type="Variant" step="回数"><Expression>VAR("進度") * 20</Expression></Set>
<Set type="Variant" flag="開門"><Expression>VAR("進度") = 3</Expression></Set>
</ContentsLine></Contents></Event></Events></Package>"""


EXPLORATION = r"""<Area><Property><Id>9</Id><Name>塔の奥</Name></Property>
<BgImages><BgImage><ImagePath>Material/塔.bmp</ImagePath>
<Location left="0" top="0"/><Size width="632" height="420"/></BgImage></BgImages>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
<Branch type="PartyNumber" value="2"><Contents>
<Branch type="Select" name="○" method="Manual" targetall="True"><Contents>
<Talk type="Message" name="○"><Text>冒険者を選びました。</Text></Talk>
<End name="×" complete="False"/>
</Contents></Branch>
<Branch type="Level" name="×" average="False" value="2"><Contents>
<ContentsLine>
<Get type="Coupon" name="○" targets="Selected" coupon="：探索中" value="0"/>
<Get type="Coupon" targets="Selected" coupon="塔の探索者" value="5"/>
<Get type="Coupon" targets="CouponHolder" holdingcoupon="塔の探索者" coupon="塔の発見者" value="1"/>
<Set type="StepDown" step="段階"/>
<Branch type="MultiStep" step="段階"><Contents>
<ContentsLine>
<Set type="StepUp" name="0" step="段階"/>
<Change type="BgImage"><BgImages><BgImage cellname="塔の奥"><ImagePath>Material/奥.bmp</ImagePath>
<Flag>開門</Flag>
<Location left="0" top="0"/><Size width="632" height="420"/></BgImage>
<ColorCell><BlendMode>Normal</BlendMode><Color r="20" g="40" b="60" a="128"/>
<Gradient direction="TopToBottom"><EndColor r="80" g="100" b="120"/></Gradient>
<Flag>開門</Flag><Location left="4" top="5"/><Size width="32" height="64"/><Layer>201</Layer>
</ColorCell>
<TextCell cellname="一閃"><Text>一閃\n続き</Text>
<Font size="999" bold="true" underline="true">游明朝 Demibold</Font>
<Vertical>True</Vertical><Antialias>True</Antialias><Color r="255" g="240" b="220" a="200"/>
<Bordering type="Outline" width="2"><Color r="12" g="34" b="56" a="128"/></Bordering>
<Flag>開門</Flag><Location left="55" top="-417"/><Size width="890" height="813"/><Layer>201</Layer>
</TextCell></BgImages></Change>
<Reverse type="Flag" flag="開門"/><Redisplay/>
<Get type="Money" value="50"/>
<Effect targetm="Party" resisttype="Unfail" effecttype="None" sound="足音.wav" visual="Vertical">
<Motions><Motion type="NoEffect" element="All"/></Motions></Effect>
<Branch type="Coupon" targets="Selected" coupon="：探索中"><Contents>
<ContentsLine>
<Talk type="Dialog" name="○" targetm="Selected"><Dialogs>
<Dialog><RequiredCoupons>：探索中\n塔の探索者</RequiredCoupons><Text>&amp;O見つけた。\n$段階$。</Text></Dialog>
<Dialog><Text>まだだ。</Text></Dialog>
</Dialogs></Talk>
<Lose type="Coupon" targets="Selected" coupon="：探索中"/>
<Branch type="Coupon" targets="Selected" coupon="：探索中"><Contents>
<End name="○" complete="False"/>
<ContentsLine>
<Reverse type="Flag" name="×" flag="開門"/><Redisplay/>
<Effect targetm="Selected" resisttype="Unfail" effecttype="None">
<Motions><Motion type="Bind" duration="1"/></Motions></Effect>
<Branch type="Status" targetm="Selected" status="Bind"><Contents>
<Branch type="Ability" name="○" targetm="Selected" physical="Int" mental="Uncheerful" value="1"><Contents>
<End name="○" complete="False"/>
<ContentsLine>
<Talk type="Message" name="×" path="Material/奥.bmp"><Text>門番です。</Text></Talk>
<Elapse type="Time"/>
<Branch type="Status" targetm="Selected" status="Bind"><Contents>
<End name="○" complete="False"/>
<ContentsLine>
<Talk type="Message" name="×"><Text>通れます。</Text></Talk>
<Lose type="Money" value="10"/><End complete="True"/>
</ContentsLine>
</Contents></Branch>
</ContentsLine>
</Contents></Branch>
<End name="×" complete="False"/>
</Contents></Branch>
</ContentsLine>
</Contents></Branch>
</ContentsLine>
<End name="×" complete="False"/>
</Contents></Branch>
</ContentsLine>
<End name="Default" complete="False"/>
</Contents></Branch>
</ContentsLine>
<End name="×" complete="False"/>
</Contents></Branch>
</Contents></Branch>
</ContentsLine></Contents></Event></Events></Area>"""
INNER_ART = ART[:-4] + b"\x83\x44\x66\x00"


FILES = {
    "Summary.xml": SUMMARY.encode(),
    "Area/01.xml": OPENING.encode(),
    "Area/01_copy.xml": OPENING.encode(),
    "Area/02.xml": DESTINATION.replace("%開門%いた門の奥へ入りました。", "重複した古いエリア").encode(),
    "Area/02_current.xml": DESTINATION.encode(),
    "Area/03.xml": EXPLORATION.encode(),
    "Package/01.xml": PACKAGE.encode(),
    "Material/塔.bmp": ART,
    "Material/奥.bmp": INNER_ART,
}


def archive_fixture(archive):
    archive.parent.mkdir(parents=True, exist_ok=True)
    with ZipFile(archive, "w", ZIP_DEFLATED) as wsn:
        for name, content in FILES.items():
            wsn.writestr(f"nested/{name}", content)


def fixtures(root):
    folder = root / "unpacked"
    for name, content in FILES.items():
        path = folder / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
    archive = root / "package.wsn"
    archive_fixture(archive)
    return folder / "Summary.xml", archive


def check(root):
    sources = fixtures(root)
    broken = root / "invalid.wsn"
    broken.write_bytes(b"invalid archive")
    catalog, = engine_requests(dict(command="list", directory=str(root)))
    works = {Path(work["path"]): work for work in catalog["result"]["scenarios"]}
    assert set(works) == {*sources, broken}
    assert "error" in works[broken]
    for source in sources:
        assert works[source] == dict(path=str(source), title="風待ちの塔", start_area=7, format="WSN",
                                     description="依頼です。\n来たれ冒険者。", author="検証係",
                                     level_min=1, level_max=3, has_image=True)
        save = root / f"{source.stem}.json"
        poster, preview, opening, veranda, hall, unsupported, end = engine_requests(
            dict(command="scenario_image", path=str(source)),
            dict(command="preview", path=str(source)),
            dict(command="start", path=str(source), inn_path=str(save)),
            dict(command="choose", id=0),
            dict(command="click", id=0),
            dict(command="choose", id=0),
            dict(command="choose", id=1),
        )
        assert poster["result"]["image"] == list(ART)
        for reply in (preview, opening):
            assert reply["result"]["message"] == "門はまだ閉じています。"
            assert reply["result"]["background_layers"][0]["image_bytes"] == list(ART)
        assert veranda["result"]["cards"] == [
            dict(id=0, label="門", layer=100, description="塔の門です。", image_path="Material/塔.bmp", image=list(ART))
        ]
        assert hall["result"]["message"] == "開いた門の奥へ入りました。"
        assert hall["result"]["spans"] == [{"text": "開いた門の奥へ入りました。", "color": "white"}]
        assert "到着済み" in [choice["label"] for choice in hall["result"]["choices"]]
        assert "未到着" not in [choice["label"] for choice in hall["result"]["choices"]]
        assert "回数を確認" in [choice["label"] for choice in hall["result"]["choices"]]
        assert "unsupported WSN content Effect" in unsupported["error"]
        assert end["result"]["inn_saved"]
        assert json.loads(save.read_bytes())["completion_stamps"] == ["風待ちの塔"]

        explore_save = root / f"{source.stem}-exploration.json"
        start = dict(command="start", path=str(source), inn_path=str(explore_save), member_levels=[2],
                     visual_playback=True)
        approach = (
            dict(command="choose", id=0),
            dict(command="click", id=0),
            dict(command="choose", id=2),
        )
        *_, dialogue, guard, passage, end = engine_requests(
            start, *approach, *([dict(command="choose", id=0)] * 3),
        )
        result = dialogue["result"]
        assert result["speaker_slot"] == 0
        assert [event for event in result["visual_events"] if event["kind"] == "card_effect"] == [
            dict(kind="card_effect", style="vertical", outcome="no_effect",
                 target=dict(side="party", id=0))
        ], result
        assert not [event for event in guard["result"]["visual_events"] if event["kind"] == "card_effect"]
        if source.suffix == ".xml":
            legacy_inn = str(root / f"{source.stem}-legacy-visual.json")
            legacy_start = dict(start, inn_path=legacy_inn, visual_playback=False)
            *_, suspended = engine_requests(legacy_start, *approach[:-1], dict(command="suspend"))
            assert suspended["result"]["phase"] == "suspended", suspended
            saved = Path(legacy_inn).read_bytes()
            restored, future = engine_requests(
                dict(command="resume", inn_path=legacy_inn, visual_playback=True), approach[-1],
            )
            assert not restored["result"].get("visual_events")
            assert future["result"]["visual_events"] == result["visual_events"]
            assert Path(legacy_inn).read_bytes() == saved
        assert result["spans"] == [{"text": "見つけた。\n到着。", "color": "orange"}]
        assert result["sounds"] == ["足音.wav"]
        assert [layer["image_bytes"] for layer in result["background_layers"]] == [list(ART)]
        layers = guard["result"]["background_layers"]
        assert [layer["kind"] for layer in layers] == ["embedded_image", "embedded_image", "color", "text"]
        assert layers[1]["image_bytes"] == list(INNER_ART)
        assert layers[2] == dict(kind="color", blend=0, gradient=2, rgba=[20, 40, 60, 128],
                                  end_rgba=[80, 100, 120, 255], x=4, y=5, width=32, height=64,
                                  mask=False, foreground=True, layer=201)
        assert layers[3] == dict(kind="text", text="一閃\n続き", font="游明朝 Demibold",
                                 font_size=999, style=0x35, rgba=[255, 240, 220, 200], antialias=True,
                                 border=dict(kind=0, width=2, rgba=[12, 34, 56, 128]),
                                 x=55, y=-417, width=890, height=813, mask=False, foreground=True, layer=201), layers[3]
        assert guard["result"]["portrait_image"] == list(INNER_ART)
        assert passage["result"]["message"] == "通れます。"
        assert end["result"]["inn_saved"] and end["result"]["money"] == 40
        saved = json.loads(explore_save.read_bytes())
        assert saved["completion_stamps"] == ["風待ちの塔"]
        assert saved["party"]["members"][0]["coupons"] == {"塔の探索者": 5, "塔の発見者": 1, "＠レベル原点":3, "＠ＥＰ":10, "＠レベル上限":10}

        refused_save = root / f"{source.stem}-refused.json"
        *_, refused = engine_requests(start | dict(inn_path=str(refused_save), member_levels=[1]), *approach)
        assert refused["result"]["inn_saved"] and refused["result"]["money"] == 0
        assert not json.loads(refused_save.read_bytes()).get("completion_stamps")

        *_, selection, chosen = engine_requests(
            start | dict(inn_path=str(root / f"{source.stem}-party.json"), member_levels=[2, 2]),
            *approach, dict(command="choose", id=1),
        )
        assert selection["result"]["phase"] == "member_selection"
        assert [choice["id"] for choice in selection["result"]["choices"]] == [0, 1, 2]
        assert chosen["result"]["message"] == "冒険者を選びました。"



def check_cp932_archive(root):
    path = root / "cp932.wsn"
    names = {}
    with ZipFile(path, "w", ZIP_DEFLATED) as archive:
        for index, (name, data) in enumerate((
            ("Summary.xml", SUMMARY),
            ("Area/01_表.xml", OPENING),
            ("Material/塔.bmp", ART),
        )):
            raw = f"表の塔/{name}".encode("cp932")
            placeholder = f"entry{index}".ljust(len(raw), "_")
            names[placeholder.encode("ascii")] = raw
            archive.writestr(placeholder, data)

    # Substitute equal-length names in each local and central header.
    data = path.read_bytes()
    for placeholder, raw in names.items():
        assert data.count(placeholder) == 2
        data = data.replace(placeholder, raw)
    path.write_bytes(data)

    poster, opening = engine_requests(
        dict(command="scenario_image", path=str(path)),
        dict(command="start", path=str(path)),
    )
    assert poster["result"]["image"] == list(ART)
    assert opening["result"]["message"] == "門はまだ閉じています。"
    assert opening["result"]["background_layers"][0]["image_bytes"] == list(ART)


def check_rated_selection(root):
    area = """<Area><Property><Id>7</Id><Name>談話室</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
<Branch type="Select" method="Valued" targetall="False" initialValue="1">
<Coupons><Coupon value="6">＿１</Coupon><Coupon value="-8">処理済</Coupon>
<Coupon value="2">＿２</Coupon></Coupons><Contents>
<Branch type="Select" name="○" method="Valued"><Contents>
<End name="○" complete="False"/>
<Talk type="Dialog" targetm="Selected" name="×"><Dialogs>
<Dialog><Text>前の選択を引き継いだ。</Text></Dialog>
</Dialogs></Talk>
</Contents></Branch>
<End name="×" complete="False"/>
</Contents></Branch>
</Contents></Event></Events></Area>"""
    path = root / "rated.wsn"
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", SUMMARY.encode())
        archive.writestr("Area/01.xml", area.encode())
    save = root / "rated-inn.json"
    start = dict(command="start", path=str(path), inn_path=str(save))
    for coupons, expected in (([[], []], 0), ([["処理済"], []], 1)):
        members = [dict(level=2, coupons=dict.fromkeys(names, 0)) for names in coupons]
        inn = dict(format="reiwa-cardwirth-inn", version=7,
                   party=dict(money=0, members=members, backpack=[]))
        save.write_text(json.dumps(inn), encoding="utf-8")
        reply, = engine_requests(start)
        assert reply["result"].get("speaker_slot") == expected, reply
        assert reply["result"]["message"] == "前の選択を引き継いだ。"


def check_coupon_branches(root):
    def talk(label, name="", speaker=False):
        if speaker:
            return (f'<Talk type="Dialog" targetm="Selected" name="{name}"><Dialogs>'
                    f'<Dialog><Text>{label}</Text></Dialog></Dialogs></Talk>')
        return f'<Talk type="Message" name="{name}"><Text>{label}</Text></Talk>'

    def branch(attrs, success=None, failure=None, coupons=""):
        return (f'<Branch type="Coupon" {attrs}>{coupons}<Contents>'
                f'{success or talk("○", "○")}{failure or talk("×", "×")}</Contents></Branch>')

    def select(content):
        return ('<Branch type="Select" method="Valued"><Coupons><Coupon value="1">＿２</Coupon>'
                f'</Coupons><Contents><Start name="○"><Contents>{content}</Contents></Start>'
                '</Contents></Branch>')

    def then(setup, content):
        return f'<ContentsLine>{setup}{content}</ContentsLine>'

    def check(kind, name, attrs="", expression="", result="確認済み"):
        value = f"<Expression>{expression}</Expression>" if expression else ""
        return (f'<ContentsLine><Check type="{kind}" name="{name}" {attrs}>{value}</Check>'
                f'{talk(result, speaker=True)}</ContentsLine>')

    join = '<Get type="Cast" id="1"/>'
    reverse = '<Get type="Coupon" targets="Party" coupon="：Ｒ" value="0"/>'
    cases = [
        (branch('targets="Random" coupon="甲" matchingtype="And"',
                coupons="<Coupons><Coupon>乙</Coupon></Coupons>"), "×", None),
        (branch('targets="Random" coupon="甲" matchingtype="And" invert="True"',
                talk("○", "○", True), coupons="<Coupons><Coupon>乙</Coupon></Coupons>"), "○", 0),
        (branch('targets="Random" coupon="甲" matchingtype="And" spchars="True"',
                talk("○", "○", True), coupons="<Coupons><Coupon>%開門%</Coupon></Coupons>"), "○", 0),
        (branch('targets="Party" coupon="甲"', failure=talk("×", "×", True)), "×", 1),
        (select(branch('targets="Party" coupon="共通"',
                       branch('name="○" targets="Random" coupon="印#m" spchars="True"'))), "×", None),
        (select('<Branch type="MultiCoupon" targets="Party"><Contents>'
                f'{talk("甲", "甲")}{talk("既定", speaker=True)}</Contents></Branch>'), "既定", 1),
        # A boolean child sees the decisive member. False checks fall through in file order.
        (select(branch('targets="Random" coupon="甲"',
                       check("Flag", "○", 'flag="開門"', result="旗が閉じている")
                       + check("Step", "○", 'step="段階" value="1" comparison="="', result="値が異なる")
                       + check("Variant", "○", expression='SELECTED() = 1 AND VAR("進度") = 2')
                       + talk("後続", "○"))), "確認済み", 0),
        # MultiCoupon checks the child before testing its name. An early default is a fallback.
        (select('<Branch type="MultiCoupon" targets="Random" spchars="True"><Contents>'
                + talk("早い既定") + check("Flag", "乙", 'flag="開門"', result="未成立")
                + check("Variant", "印#m", expression="SELECTED() = 2")
                + talk("後続", "甲") + '</Contents></Branch>'), "確認済み", 1),
        (select(branch('targets="Random" coupon="＠ＭＰ３"', talk("○", "○", True))), "○", 1),
        (then(join, branch('targets="Field" coupon="同行者の印"')), "×", None),
        (then(join, branch('targets="Npc" coupon="同行者の印"',
                           branch('name="○" targets="Selected" coupon="#mの印" spchars="True"'))),
         "○", None),
        (then(join, branch('targets="Npc" coupon="同行者の印"',
                           '<ContentsLine><Start name="○"/><Lose type="Cast" id="1"/>'
                           + branch('targets="Selected" coupon="共通"') + '</ContentsLine>')),
         "○", None),
        (branch('targets="Npc" coupon="甲" invert="True"'), "×", None),
        (then(reverse, branch('targets="Party" coupon="甲"')), "○", None),
        (select('<Get type="Coupon" targets="Selected" coupon="：Ｒ" value="0"><Contents>'
                + branch('targets="Party" coupon="甲"') + '</Contents></Get>'), "○", None),
    ]
    members = [
        dict(name="甲子", coupons={"甲": 0, "共通": 0, "閉": 0, "印甲子": 0}),
        dict(name="乙子", coupons={"乙": 0, "共通": 0, "印乙子": 0}),
    ]
    path = root / "coupons.wsn"
    save = root / "coupon-inn.json"
    save.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
                                   party=dict(money=0, members=members, backpack=[]))), encoding="utf-8")
    for content, expected, speaker in cases:
        area = f"""<Area><Property><Id>7</Id><Name>称号</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
{content}</Contents></Event></Events></Area>"""
        cast = """<CastCard><Property><Id>1</Id><Name>同行者</Name><Level>1</Level>
<Life max="10">10</Life><Coupons><Coupon value="0">同行者の印</Coupon></Coupons>
</Property></CastCard>"""
        with ZipFile(path, "w") as archive:
            archive.writestr("Summary.xml", SUMMARY)
            archive.writestr("Area/01.xml", area)
            archive.writestr("CastCard/01.xml", cast)
        reply, = engine_requests(dict(command="start", path=str(path), inn_path=str(save)))
        assert "result" in reply, (content, reply)
        result = reply["result"]
        assert result["message"] == expected, (content, reply)
        if speaker is not None:
            assert result["speaker_slot"] == speaker, reply


def check_keycode_branches(root):
    def talk(label, name=""):
        return f'<Talk type="Message" name="{name}"><Text>{label}</Text></Talk>'

    def branch(attrs, yes=None, no=None, *, name=""):
        return (f'<Branch type="KeyCode" name="{name}" {attrs}><Contents>'
                f'{yes or talk("○", "○")}{no or talk("×", "×")}</Contents></Branch>')

    def grant(kind, card, target="Selected"):
        return f'<Get type="{kind}" id="{card}" targets="{target}"/>'

    def select(slot, contents):
        return (f'<Branch type="Select" method="Valued"><Coupons><Coupon value="1">＿{slot}</Coupon>'
                f'</Coupons><Contents><ContentsLine><Start name="○"/>{contents}</ContentsLine>'
                '</Contents></Branch>')

    def event(contents, number="", key=""):
        return (f'<Event><Ignitions><Number>{number}</Number><KeyCodes>{key}</KeyCodes></Ignitions>'
                f'<Contents><ContentsLine>{contents}</ContentsLine></Contents></Event>')

    def card(kind, number, label, codes="", extras="", uses=10):
        return (f'<{kind}Card dataVersion="0"><Property><Id>{number}</Id><Name>{label}</Name>'
                f'<Target>None</Target><Level>1</Level><UseLimit max="{uses}">{uses}</UseLimit>'
                f'<KeyCodes>{codes}</KeyCodes>{extras}</Property><Motions><Motion type="NoEffect"/>'
                f'</Motions></{kind}Card>')

    def run(content, requests=(), *, legacy=False, extra_events="", battle=None):
        path = root / "keycode.wsn"
        save = root / "keycode-inn.json"
        members = [dict(name="甲子", level=8, coupons={}), dict(name="乙子", level=8, coupons={})]
        save.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
                                       party=dict(money=0, members=members, backpack=[]))), encoding="utf-8")
        area = (f'<Area><Property><Id>7</Id><Name>キーコード</Name></Property>'
                f'<Events>{event(content, number="1")}{extra_events}</Events></Area>')
        with ZipFile(path, "w") as archive:
            archive.writestr("Summary.xml", SUMMARY.replace('dataVersion="2"', f'dataVersion="{0 if legacy else 5}"'))
            archive.writestr("Area/01.xml", area)
            archive.writestr("ItemCard/01.xml", card("Item", 1, "キーコード付き", r"壱\n弐\n参\n肆\n伍\nX", uses=1))
            archive.writestr("ItemCard/02.xml", card("Item", 2, "キーコードなし"))
            archive.writestr("SkillCard/01.xml", card("Skill", 1, "技能", "X"))
            archive.writestr("BeastCard/01.xml", card("Beast", 1, "召喚獣", "X", "<Attachment>True</Attachment>"))
            if battle:
                archive.writestr("Battle/01.xml", battle)
                archive.writestr("CastCard/01.xml", """<CastCard><Property><Id>1</Id><Name>敵</Name>
<Life max="100">100</Life><Level>1</Level><Status><Bind duration="10"/></Status></Property></CastCard>""")
        replies = engine_requests(dict(command="start", path=str(path), inn_path=str(save)), *requests)
        assert all("result" in reply for reply in replies), (content, replies)
        return [reply["result"] for reply in replies]

    both = grant("Item", 1) + grant("Item", 2)
    selected = 'targetkc="Selected" keyCode="X"'
    picked = 'targetkc="SelectedCard"'
    selected_name = talk("○ #c", "○")
    has_not = ' condition="HasNot" selectcard="True"'
    keep_selected = branch(f'{picked} keyCode="キーコード付き"', talk("○ #m #c", "○"), name="×")
    find_missing = branch('targetkc="PartyAndBackpack" keyCode="未登録" selectcard="True"',
                          no=keep_selected, name="○")
    cases = [
        (select("１", grant("Item", 1) + grant("Item", 2)
                + branch(selected + ' selectcard="True"', find_missing)), "○ 甲子 キーコード付き"),
        (select("１", both + branch(selected + has_not,
            branch(f'{picked} keyCode="キーコードなし" effectCardType="Item"', selected_name, name="○"))), "○ キーコードなし"),
        (select("１", both + branch(selected + ' invert="True"')), "×"),
        (select("１", branch(selected + has_not)), "×"),
        (select("１", branch(selected + ' invert="True"')), "○"),
        (select("１", grant("Item", 1) + select("２",
            branch('targetkc="Random" keyCode="X" invert="True"', talk("○ #m", "○")))), "○ 乙子"),
        (select("１", grant("Item", 1) + grant("Item", 2, "Backpack") + select("２",
            branch('targetkc="PartyAndBackpack" keyCode="X" selectcard="True"', talk("○ #m #c", "○")))), "○ 甲子 キーコード付き"),
        (select("２", grant("Item", 2, "Backpack") +
            branch('targetkc="PartyAndBackpack" keyCode="X"' + has_not, talk("○ #m #c", "○"))), "○ 乙子 キーコードなし"),
        (select("１", grant("Beast", 1) + grant("Item", 1) + grant("Skill", 1) +
            branch(selected + ' selectcard="True"', selected_name)), "○ 技能"),
        (select("１", grant("Beast", 1) + grant("Item", 1) + grant("Skill", 1) +
            branch(selected + ' effectCardType="All" skill="False" selectcard="True"', selected_name)), "○ キーコード付き"),
        (select("１", grant("Beast", 1) + grant("Item", 1) + grant("Skill", 1) +
            branch(selected + ' effectCardType="Skill" skill="False" beast="True" selectcard="True"', selected_name)), "○ 召喚獣"),
    ]
    for content, expected in cases:
        result, = run(content)
        assert "".join(span["text"] for span in result["spans"]) == expected, (content, result)

    # Keep the sixth-code search, the automatic card-name keycode, and ignition independent.
    for key, ignitions in (("X", ["X"]), ("キーコード付き", ["キーコード付き"]), ("無関係", [])):
        extra_events = event(talk("発火 " + key), key=key)
        search = branch(f'targetkc="Selected" keyCode="{key}" effectCardType="Item"')
        results = run(select("１", grant("Item", 1) + search), (
            dict(command="choose", id=0),
            dict(command="use_item", member_slot=0, item_index=0),
        ), legacy=True, extra_events=extra_events)
        assert results[0]["message"] == ("○" if ignitions else "×"), results
        assert [entry["message"].removeprefix("発火 ") for entry in results[1:]
                if entry["phase"] == "message"] == ignitions, results

    just_hand = 'skill="False" item="False" beast="False" hand="True"'
    hand = branch(f'targetkc="Selected" keyCode="X" {just_hand}' + has_not,
        branch(f'{picked} keyCode="手札の交換" {just_hand}', selected_name, name="○"))
    used = branch(f'targetkc="Selected" keyCode="X" {just_hand} selectcard="True"', selected_name)
    # Spending the only item removes it from the hand and pocket before the round-end event.
    battle = f"""<Battle><Property><Id>1</Id><Name>手札</Name></Property>
<EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards>
<Events>{event(select("１", used), number="6")}</Events></Battle>"""
    results = run(select("１", grant("Item", 1) + '<Start type="Battle" id="1"/>'), (
        dict(command="set_battle_action", member_slot=0, hand_index=1),
        dict(command="set_battle_action", member_slot=1, hand_index=0),
        dict(command="start_battle_round"),
    ), battle=battle)
    assert results[-1]["message"] == "○ #c", results
    assert results[-1]["spans"] == [{"text": "○ キーコード付き", "color": "white"}], results

    battle = battle.replace(event(select("１", used), number="6"), event(select("１", hand), number="6"))
    results = run(select("１", grant("Item", 1) + '<Start type="Battle" id="1"/>'), (
        dict(command="set_battle_action", member_slot=0, hand_index=0),
        dict(command="set_battle_action", member_slot=1, hand_index=0),
        dict(command="start_battle_round"),
    ), battle=battle)
    assert results[-1]["spans"] == [{"text": "○ カード交換", "color": "white"}], results


def check_background_variables(root):
    modes = ("<UpdateType>Variables</UpdateType>", "", "<UpdateType>Fixed</UpdateType>",
             "<UpdateType>All</UpdateType>")
    cells = "".join(f"""<TextCell><Text>#m / @info@ / @進度@ / %開門% / $段階$ / @未定義@</Text>
{mode}<Location left="0" top="{i * 20}"/><Size width="480" height="20"/></TextCell>"""
                    for i, mode in enumerate(modes))
    summary = SUMMARY.replace("</Variants>", """<Variant defaulttype="String"
defaultvalue="準備中"><Name>info</Name></Variant></Variants>""")
    area = f"""<Area><Property><Id>7</Id></Property>
<MenuCards><MenuCard><Property><Name>前進</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
<Branch type="Select" method="Valued"><Coupons><Coupon value="1">＿２</Coupon></Coupons><Contents>
<ContentsLine><Start name="○"/>
<Set type="Variant" variant="info"><Expression>"Progress:[#..]1/3"</Expression></Set>
<Call type="Package" call="3"/><Get type="Item" id="1" targets="Selected"/><Redisplay/>
</ContentsLine><End name="×" complete="False"/>
</Contents></Branch></Contents></Event></Events></MenuCard></MenuCards>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
<Branch type="Select" method="Valued"><Coupons><Coupon value="1">＿１</Coupon></Coupons><Contents>
<ContentsLine><Start name="○"/><Change type="BgImage"><BgImages>{cells}</BgImages></Change>
<Set type="Variant" variant="info"><Expression>"Progress:[...]0/3"</Expression></Set>
</ContentsLine><End name="×" complete="False"/>
</Contents></Branch>
</Contents></Event></Events></Area>"""
    card = """<ItemCard><Property><Id>1</Id><Name>カード内変数</Name><Target>None</Target>
<UseLimit max="2">2</UseLimit></Property>
<Variants><Variant defaulttype="Number" defaultvalue="99"><Name>進度</Name></Variant></Variants>
<Events><Event><Contents><ContentsLine><Redisplay/><Talk type="Message"><Text>カード内 @進度@</Text></Talk>
</ContentsLine></Contents></Event></Events></ItemCard>"""
    path = root / "background-variables.wsn"
    with ZipFile(path, "w", ZIP_DEFLATED) as archive:
        archive.writestr("Summary.xml", summary)
        archive.writestr("Area/01.xml", area)
        archive.writestr("Package/03.xml", PACKAGE)
        archive.writestr("ItemCard/01.xml", card)
    inn = root / "background-variables.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7, party=dict(
        money=0, backpack=[], members=[dict(name=name, coupons={}) for name in ("リサ", "ロアン")],
    ))), encoding="utf-8")
    arrival, advanced, used = engine_requests(
        dict(command="start", path=str(path), inn_path=str(inn)),
        dict(command="click", id=0), dict(command="use_item", member_slot=1, item_index=0),
    )
    initial = "Progress:[...]0/3 / 2 / 閉 / 最初 / @未定義@"
    updated = "Progress:[#..]1/3 / 3 / 開 / 到着 / @未定義@"
    fixed = "準備中 / 2 / 閉 / 最初 / @未定義@"
    assert [cell["text"] for cell in arrival["result"]["background_layers"]] == [
        f"リサ / {initial}", f"リサ / {initial}", f"リサ / {fixed}", f"リサ / {initial}"
    ]
    expected = [f"リサ / {updated}", f"リサ / {updated}", f"リサ / {fixed}", f"ロアン / {updated}"]
    assert [cell["text"] for cell in advanced["result"]["background_layers"]] == expected
    assert used["result"]["message"] == "カード内 99", used
    assert [cell["text"] for cell in used["result"]["background_layers"]] == expected


def check_common_minimum():
    scenario = (Path(__file__).resolve().parents[1] / "clients" / "Scenario" / "検証用"
                / "イベントと画面" / "WSN コモン式のMIN" / "Summary.xml")
    click = dict(command="click", id=0)
    replies = engine_requests(dict(command="start", path=str(scenario)), click, click, click)
    assert [reply["result"]["background_layers"][0]["text"] for reply in replies] == [
        "998 / 998 / 上限未満",
        "999 / 999 / 上限未満",
        "1000 / 1000 / 上限到達",
        "1000 / 1000 / 上限到達",
    ]


def check_expression_compatibility(root):
    title = "WSN コモン式の互換性"
    scenario = (Path(__file__).resolve().parents[1] / "clients" / "Scenario" / "検証用"
                / "イベントと画面" / title / "Summary.xml")
    inn = root / "expression-inn.json"
    inn.write_text(json.dumps({
        "format": "reiwa-cardwirth-inn",
        "version": 7,
        "name": "検証宿",
        "party": {
            "name": "観測隊", "money": 50, "backpack": [],
            "members": [{"name": "リサ", "level": 3, "coupons": {"検証": 2}}],
        },
        "wsn_scenario_variables": {
            title: {"検証係": {"variants": {"旧値": {"Number": 0.625}}}},
        },
    }, ensure_ascii=False), encoding="utf-8")

    def click(card):
        return dict(command="click", id=card)

    def run(*requests):
        replies = engine_requests(*requests)
        assert all("result" in reply for reply in replies), replies
        return [reply["result"] for reply in replies]

    start = dict(command="start", path=str(scenario), inn_path=str(inn))
    resume = dict(command="resume", inn_path=str(inn))
    proceed = dict(command="choose", id=0)
    first = run(start, click(1), proceed, click(0), proceed, click(2), proceed,
                click(4), proceed, click(3), click(4), proceed,
                dict(command="equip_item", member_slot=0, backpack_index=0),
                dict(command="use_item", member_slot=0, item_index=0), proceed,
                dict(command="suspend"))
    assert first[1]["message"].startswith('0.625 / 0 / LIST("初期値", LIST(TRUE))')
    assert first[3]["message"] == "十進分岐は真。1.2345679 / 1.23 / -0 / 99 / 1 / 0 / 未設定", first[3]
    assert first[5]["message"] == "検証宿 / 観測隊 / 50 / 1 / リサ / 1 / 3 / 2 / 1 /  / 0 / -1 / -1", first[5]
    assert first[5]["choices"] == [dict(id=0, label="所持金を確認")]
    assert first[7]["message"] == "カードなし  / 0 / -1", first[7]
    assert first[10]["message"] == "観測薬 / 2 / 1 / 72 / -1 / 4 / 観測 /  / 1 / 2 / 0", first[10]
    assert first[13]["message"] == "観測薬 / 4", first[13]
    assert first[-1]["phase"] == "suspended"

    # Keep the historical JSON Number shape, with no binary conversion on save.
    expected_third = {"Number": Decimal("0.3333333333333333333333333333")}
    checkpoint = inn.read_text(encoding="utf-8")
    saved = json.loads(checkpoint, parse_float=Decimal)
    assert saved["next_checkpoint"]["variants"]["三分の一"] == expected_third
    assert '"旧値":{"Number":0.625}' in checkpoint
    inn.write_text(checkpoint.replace('"旧値":{"Number":0.625}', '"旧値":{"Number":6.25e-1}'),
                   encoding="utf-8")
    resumed = run(resume, click(1), proceed, click(6))
    expected = '0.625 / 0.3 / LIST(0.3, LIST("A""B", TRUE), -4) / LIST("28桁\n", "A""B", TRUE, -4) / CARDINFO(-1, 1)'
    assert resumed[1]["message"] == expected, resumed[1]
    assert resumed[-1]["inn_saved"]
    saved = json.loads(inn.read_text(encoding="utf-8"), parse_float=Decimal)
    assert saved["wsn_scenario_variables"][title]["検証係"]["variants"]["三分の一"] == expected_third

    reopened = run(start, click(1), proceed, click(5),
                   dict(command="set_battle_action", member_slot=0, hand_index=0),
                   dict(command="start_battle_round"))
    assert reopened[1]["message"] == expected
    assert reopened[-1]["message"] == "1 / 2 / 番兵 / 2 / 2 / 0 / 0", reopened[-1]


def check_dialogue_columns():
    scenario = (Path(__file__).resolve().parents[1] / "clients" / "Scenario" / "検証用"
                / "イベントと画面" / "WSN 会話の列数" / "Summary.xml")
    opening, dialogue, four, selected = (
        reply["result"] for reply in engine_requests(
            dict(command="start", path=str(scenario), member_levels=[1]),
            dict(command="choose", id=1), dict(command="choose", id=1),
            dict(command="choose", id=3),
        )
    )
    assert [view["selection_columns"] for view in (opening, dialogue, four, selected)] == [2, 3, 4, 1]
    assert opening["choices"] == [
        dict(id=1, label="先へ"), dict(id=2, label="やめる"), dict(id=3, label="閉じる"),
    ]
    assert (dialogue["message"], four["message"], selected["message"]) == (
        "3列の台詞", "4列のメッセージ", "四番目を選びました。",
    )


def check_dialogue_monospace():
    scenario = (Path(__file__).resolve().parents[1] / "clients" / "Scenario" / "検証用"
                / "イベントと画面" / "WSN 会話の等幅表示" / "Summary.xml")
    start = dict(command="start", path=str(scenario), member_levels=[1])
    choose = dict(command="choose", id=0)
    opening, plain, dialogue, area, explicit_false = (
        reply["result"] for reply in engine_requests(start, choose, choose, choose, dict(command="click", id=0))
    )
    for view in (opening, dialogue):
        assert view["message_layout"] == dict(
            centering_x=False, centering_y=False, boundary_check=False, monospace=True
        )
    for view in (plain, area, explicit_false):
        assert "message_layout" not in view
    sample = "漢字│\nAB12│\nｱｲｳｴ│\n　　│\n    │"
    for view in (opening, plain, dialogue, explicit_false):
        assert "".join(span["text"] for span in view["spans"]).endswith(sample)


def check_battle(root):
    # Use the normal card API to hit the enemy, then reopen the inn in a new engine.
    strike = """<ItemCard><Property>
<Id>1</Id><Name>試練のカード</Name><Target>Enemy</Target><EffectType>None</EffectType>
<ResistType>Unfail</ResistType><UseLimit max="1">1</UseLimit></Property>
<Motions><Motion type="Damage" element="All" damagetype="Normal" value="200"/></Motions></ItemCard>"""
    reward = """<ItemCard><Property><Id>2</Id><Name>討伐の証</Name><Premium>Rare</Premium>
<Description>討伐の記念品。</Description><ImagePath>Material/塔.bmp</ImagePath>
<UseLimit>0</UseLimit></Property></ItemCard>"""
    battle = """<Battle><Property><Id>1</Id><Name>訓練</Name></Property>
<EnemyCards spreadtype="Custom"><EnemyCard><Property><Id>1</Id>
<Location left="20" top="30"/>
</Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
<Talk type="Message"><Text>敵を倒した。</Text></Talk>
</Contents></Event></Events></EnemyCard></EnemyCards>
<Events>
<Event><Ignitions><Number>5</Number></Ignitions><Contents>
<Branch type="Select" method="Valued">
<Coupons><Coupon value="1">＿１</Coupon></Coupons><Contents>
<Talk type="Dialog" name="○" targetm="Selected"><Dialogs>
<Dialog><Text>戦闘開始。</Text></Dialog></Dialogs></Talk>
<End name="×" complete="False"/>
</Contents></Branch></Contents></Event>
<Event><Ignitions><Number>6</Number></Ignitions><Contents><ContentsLine>
<Start/><Get type="Money" value="5"/>
<Change type="BgImage"><BgImages>
<BgImage><ImagePath>Material/塔.bmp</ImagePath>
<Location left="80" top="0"/><Size width="64" height="64"/></BgImage>
</BgImages></Change>
<Lose type="BgImage" cellname="幕"/>
<Replace type="BgImage" cellname="イカスミ" ignoreeffectbooster="True"><BgImages>
<BgImage cellname="イカスミ"><ImagePath>Material/奥.bmp</ImagePath>
<Location left="51" top="0"/><Size width="64" height="64"/></BgImage>
<ColorCell><BlendMode>Normal</BlendMode><Color r="20" g="40" b="60"/>
<Location left="52" top="0"/><Size width="64" height="64"/></ColorCell>
<TextCell><Text>@進度@</Text><UpdateType>Variables</UpdateType>
<Location left="54" top="0"/><Size width="64" height="64"/></TextCell>
<BgImage><ImagePath>skip.jpDc</ImagePath>
<Location left="53" top="0"/><Size width="64" height="64"/></BgImage>
</BgImages></Replace>
<Move type="BgImage" cellname="イカスミ" positiontype="Relative" x="-56" y="7" sizetype="Absolute" width="101" height="30" ignoreeffectbooster="True"/>
<Move type="BgImage" cellname="イカスミ" positiontype="Percentage" x="50" y="50" sizetype="Percentage" width="50" height="200" ignoreeffectbooster="True"/>
<Set type="Variant" variant="進度"><Expression>VAR("進度") + 1</Expression></Set>
<Replace type="BgImage" cellname="存在しない"><BgImages>
<ColorCell><Location left="90" top="0"/><Size width="64" height="64"/></ColorCell>
</BgImages></Replace>
<Branch type="Item" id="2" number="1" targets="Field"><Contents>
<Branch type="Coupon" name="○" targets="Field" coupon="番兵の称号"><Contents>
<Branch type="RandomSelect" name="○" status="Bind" minLevel="1" maxLevel="1">
<CastRanges><CastRange>Enemy</CastRange></CastRanges><Contents>
<Branch type="RandomSelect" name="○" status="Fine" minLevel="2">
<CastRanges><CastRange>Enemy</CastRange></CastRanges><Contents>
<Talk type="Message" name="○"><Text>範囲外の敵を選択した。</Text></Talk>
<Branch type="Area" name="×"><Contents>
<Talk type="Message" name="7" path="??Selected"><Text>番兵が討伐の証を持っている。</Text></Talk>
<Talk type="Message" name="Default"><Text>戦闘前のエリアを参照できなかった。</Text></Talk>
</Contents></Branch>
</Contents></Branch>
<Talk type="Message" name="×"><Text>条件を満たす敵を選択できなかった。</Text></Talk>
</Contents></Branch>
<Talk type="Message" name="×"><Text>称号を持つ番兵がいない。</Text></Talk>
</Contents></Branch>
<Talk type="Message" name="×"><Text>討伐の証は見つからない。</Text></Talk>
</Contents></Branch>
</ContentsLine></Contents></Event>
<Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
<Start/><Get type="Money" value="120"/><Get type="Item" id="2" targets="Backpack" number="2"/>
<Branch type="Gossip" gossip="訓練の噂"><Contents>
<ContentsLine><Start name="○"/>
<Lose type="Gossip" gossip="訓練の噂"/><Get type="Gossip" gossip="訓練場を制覇"/>
<Talk type="Message"><Text>勝利報酬を受け取った。</Text></Talk><End complete="True"/>
</ContentsLine><Talk type="Message" name="×"><Text>訓練の噂が引き継がれていない。</Text></Talk>
</Contents></Branch>
</ContentsLine></Contents></Event>
</Events></Battle>"""
    cast = """<CastCard><Property><Id>1</Id><Name>番兵</Name><Level>1</Level>
<Life max="12">12</Life><Status><Bind duration="10"/></Status>
<ImagePath>Material/奥.bmp</ImagePath><Coupons><Coupon value="0">番兵の称号</Coupon></Coupons></Property>
<ItemCards><ItemCard><Property><LinkId>2</LinkId></Property></ItemCard></ItemCards></CastCard>"""
    area = """<Area><Property><Id>7</Id><Name>訓練場</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
<Start/><Get type="Item" id="1" targets="Selected"/>
<Change type="BgImage"><BgImages>
<BgImage><ImagePath>Material/塔.bmp</ImagePath>
<Location left="0" top="0"/><Size width="632" height="420"/></BgImage>
<BgImage cellname="幕"><ImagePath>Material/奥.bmp</ImagePath>
<Location left="10" top="0"/><Size width="64" height="64"/></BgImage>
<BgImage cellname="幕"><ImagePath>Material/奥.bmp</ImagePath>
<Location left="20" top="0"/><Size width="64" height="64"/></BgImage>
<BgImage cellname="残す"><ImagePath>Material/塔.bmp</ImagePath>
<Location left="30" top="0"/><Size width="64" height="64"/></BgImage>
<BgImage cellname="イカスミ"><ImagePath>Material/奥.bmp</ImagePath>
<Location left="50" top="0"/><Size width="64" height="64"/></BgImage>
<BgImage cellname="残す"><ImagePath>Material/塔.bmp</ImagePath>
<Location left="60" top="0"/><Size width="64" height="64"/></BgImage>
<BgImage cellname="イカスミ"><ImagePath>keep.JPTX</ImagePath>
<Location left="65" top="0"/><Size width="64" height="64"/></BgImage>
<BgImage cellname="イカスミ"><ImagePath>Material/奥.bmp</ImagePath>
<Location left="70" top="0"/><Size width="64" height="64"/></BgImage>
<BgImage cellname="探索用"><ImagePath>Material/奥.bmp</ImagePath>
<Location left="40" top="0"/><Size width="64" height="64"/></BgImage>
</BgImages></Change><Lose type="BgImage" cellname="探索用"/><Lose type="BgImage"/>
<Get type="Gossip" gossip="訓練の噂"/>
<Branch type="Gossip" gossip="訓練の噂"><Contents>
<Talk type="Message" name="○"><Text>訓練の準備。</Text><Contents>
<Start type="Battle" id="1"/></Contents></Talk>
<Talk type="Message" name="×"><Text>訓練の噂を取得できなかった。</Text></Talk>
</Contents></Branch>
</ContentsLine></Contents></Event></Events></Area>"""
    path = root / "combat.wsn"
    with ZipFile(path, "w", ZIP_DEFLATED) as archive:
        for name, xml in {
            "Summary.xml": SUMMARY, "Area/01.xml": area, "Battle/01.xml": battle,
            "CastCard/01.xml": cast, "ItemCard/01.xml": strike, "ItemCard/02.xml": reward,
        }.items():
            archive.writestr(name, xml.encode())
        archive.writestr("Material/塔.bmp", ART)
        archive.writestr("Material/奥.bmp", INNER_ART)
    save = root / "battle-inn.json"
    start = dict(command="start", path=str(path), inn_path=str(save), money=4000, member_levels=[3])
    choose = dict(command="choose", id=0)
    turn = dict(command="start_battle_round")
    order = dict(command="set_battle_action", member_slot=0, hand_index=1, enemy_id=0)
    preparation, opening, ready, _, round_end, second, invalid, ordered, defeated, won, returned = engine_requests(
        start, choose, choose,
        dict(command="set_battle_action", member_slot=0, hand_index=0), turn, choose,
        order | dict(enemy_id=7), order, turn, choose, choose,
    )
    assert preparation["result"]["message"] == "訓練の準備。"
    assert [cell["x"] for cell in preparation["result"]["background_layers"]] == [0, 10, 20, 30, 50, 60, 65, 70]
    assert opening["result"]["message"] == "戦闘開始。"
    assert opening["result"]["speaker_slot"] == 0
    first_round = ready["result"]
    enemy, = first_round["battle"]["enemies"]
    assert enemy["name"] == "番兵" and enemy["image"] == list(INNER_ART)
    assert (enemy["x"], enemy["y"], enemy["targetable"]) == (20, 30, True)
    assert first_round["battle_hands"][0][1]["name"] == "試練のカード"
    assert round_end["result"]["message"] == "番兵が討伐の証を持っている。"
    assert round_end["result"]["speaker_enemy_id"] == 0
    layers = round_end["result"]["background_layers"]
    assert [cell["x"] for cell in layers] == [0, 30, -2, 52, 54, 60, 65, 80]
    assert (layers[2]["y"], layers[2]["width"], layers[2]["height"]) == (4, 51, 60)
    assert layers[2]["image_bytes"] == list(INNER_ART)
    assert layers[3]["kind"] == "color"
    assert layers[4]["kind"] == "text" and layers[4]["text"] == "3"
    assert second["result"]["battle_round"] == 2
    assert "invalid battle target" in invalid["error"]
    assert "result" in ordered
    assert defeated["result"]["message"] == "敵を倒した。"
    assert won["result"]["battle_result"] == "victory"
    assert won["result"]["message"] == "勝利報酬を受け取った。"
    assert won["result"]["background_layers"] == layers
    assert returned["result"]["inn_saved"]
    assert returned["result"]["money"] == 4125
    status, inventory = engine_requests(
        dict(command="inn_get", inn_path=str(save)),
        dict(command="inn_inventory", inn_path=str(save)),
    )
    assert status["result"]["money"] == 4125
    reward, = inventory["result"]["backpack"]
    assert (reward["name"], reward["quantity"], reward["rarity"]) == ("討伐の証", 2, "rare")
    assert reward["description"] == "討伐の記念品。" and reward["image"] == list(ART)
    saved = json.loads(save.read_bytes())
    assert saved["completion_stamps"] == ["風待ちの塔"]
    assert saved["gossips"] == ["訓練場を制覇"]


def check_event_execution_paths(root):
    def event(contents, number=1):
        return (f'<Event><Ignitions><Number>{number}</Number></Ignitions>'
                f'<Contents><ContentsLine>{contents}</ContentsLine></Contents></Event>')

    def menu(name, contents):
        return f'<MenuCard><Property><Name>{name}</Name></Property><Events>{event(contents)}</Events></MenuCard>'

    def message(label, name="", then=""):
        continuation = f"<Contents>{then}</Contents>" if then else ""
        return (f'<Talk type="Message" name="{name}"><Text>{label} / @進度@ / $段階$ / %開門% / #m / #c</Text>'
                f'{continuation}</Talk>')

    def select(member, contents):
        return (f'<Branch type="Select" method="Valued"><Coupons><Coupon value="1">＿{member}</Coupon>'
                f'</Coupons><Contents><ContentsLine><Start name="○"/>{contents}</ContentsLine>'
                '</Contents></Branch>')

    def item(id, name, contents=""):
        return f"""<ItemCard><Property><Id>{id}</Id><Name>{name}</Name><Target>None</Target>
<UseLimit max="5">5</UseLimit></Property><Events>{event(contents) if contents else ""}</Events></ItemCard>"""

    def cast(id, name):
        return f"""<CastCard><Property><Id>{id}</Id><Name>{name}</Name><Level>1</Level>
<Life max="10">10</Life><Status><Bind duration="20"/></Status></Property></CastCard>"""

    marker = """<Branch type="KeyCode" targetkc="Backpack" keyCode="目印" selectcard="True">
<Contents><Start name="○"/><Start name="×"/></Contents></Branch>"""
    clear_member = f"""<Branch type="Coupon" targets="Random" coupon="存在しない称号"><Contents>
{message("予期しない称号分岐", "○")}{message("偽", "×")}</Contents></Branch>"""
    entry = """<Talk type="Message" columns="2" centeringx="True" centeringy="True" boundarycheck="True" monospace="True">
<Text>&amp;R入口&amp;W / @進度@ / $段階$ / %開門% / #m / #c</Text>
<Contents><Check type="Variant" name="非表示"><Expression>FALSE</Expression></Check>
<Start name="進む"><Contents>"""
    step_branch = f"""<Branch type="MultiStep" step="段階"><Contents>
{message("予期しないステップ分岐", "9")}
<Start name="Default"><Contents>{clear_member}</Contents></Start>
</Contents></Branch>"""
    dialogue = """<Talk type="Dialog" name="○" targetm="Valued">
<Coupons><Coupon value="1">＿２</Coupon></Coupons><Dialogs>
<Dialog><RequiredCoupons>存在しない称号</RequiredCoupons><Text>予期しない台詞</Text></Dialog>
<Dialog><RequiredCoupons>＿２</RequiredCoupons><Text>真 / @進度@ / $段階$ / %開門% / #m / #i / #c</Text></Dialog>
</Dialogs><Contents>""" + step_branch + "</Contents></Talk>"
    probe = entry + select("１", f"""
<Set type="Variant" variant="開始段階"><Expression>STEPVALUE("段階")</Expression></Set>
<Set type="Variant" variant="進度" step="段階" flag="開門"><Expression>
IF(STEPVALUE("段階") = VAR("開始段階"),
   IF(VAR("進度") = STEPVALUE("段階") + 2, VAR("進度") + 1, STEPVALUE("段階") + 1.5),
   NOT FLAGVALUE("開門"))
</Expression></Set>
<Set type="Variant" variant="進度" step="段階" flag="開門"><Expression>1 / 0</Expression></Set>
<Branch type="Variant"><Expression>VAR("進度") &gt; 2</Expression><Contents>
<Check type="Variant" name="○"><Expression>FALSE</Expression></Check>
{dialogue}{message("予期しない変数分岐", "×")}</Contents></Branch>""") + "</Contents></Start></Contents></Talk>"
    remove = '<Lose type="Item" id="1" number="1" targets="Backpack"/><Lose type="Cast" id="2"/>'
    # Change both collections before attempting to load the malformed cast.
    fail = remove + '<Get type="Cast" id="99"/>'
    # Find a different card and member in the failed area event before changing inventory.
    fail_area = select("１", '<Get type="Item" id="3" targets="Selected"/>'
                       '<Branch type="KeyCode" targetkc="Selected" keyCode="失敗用カード" selectcard="True">'
                       f'<Contents><ContentsLine><Start name="○"/>{fail}</ContentsLine>'
                       '</Contents></Branch>')
    setup = ('<Get type="Item" id="1" targets="Backpack"/><Get type="Cast" id="2"/>'
             + select("２", '<Get type="Item" id="2" targets="Selected"/>'
                    '<Get type="Item" id="3" targets="Selected"/>' + marker))
    finish = """<Branch type="RandomSelect"><CastRanges><CastRange>Enemy</CastRange></CastRanges>
<Contents><Effect name="○" targetm="Selected" effecttype="None" resisttype="Unfail">
<Motions><Motion type="Damage" damagetype="Max" value="0"/></Motions></Effect></Contents></Branch>"""

    def battle(id, contents, round_end=""):
        return f"""<Battle><Property><Id>{id}</Id><Name>比較戦</Name></Property>
<EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards>
<Events>{event(contents, 5)}{event(round_end, 6) if round_end else ""}</Events></Battle>"""

    path = root / "event-paths.wsn"
    inn = root / "event-paths-inn.json"
    area = f"""<Area><Property><Id>7</Id><Name>実行経路の比較</Name></Property>
<Events>{event(setup)}</Events><MenuCards>
{menu("比較", probe)}
{menu("戦闘", select("２", '<Start type="Battle" id="1"/>'))}
{menu("確認", message("帰着"))}
{menu("失敗", fail_area)}
{menu("失敗する戦闘", '<Start type="Battle" id="2"/>')}
{menu("中断の準備", select("１", marker))}
{menu("カードと同行者を外す", remove)}
{menu("未対応命令の戦闘", '<Start type="Battle" id="3"/>')}
</MenuCards></Area>"""
    with ZipFile(path, "w") as archive:
        for file, xml in {
            "Summary.xml": SUMMARY.replace("<Value>到着</Value>", "<Value>到着</Value><Value>戦闘</Value><Value>使用</Value>")
            .replace("</Variants>", '<Variant defaulttype="Number" defaultvalue="0"><Name>開始段階</Name></Variant></Variants>'),
            "Area/01.xml": area,
            "Battle/01.xml": battle(1, probe, finish),
            "Battle/02.xml": battle(2, fail),
            "Battle/03.xml": battle(3, '<Start type="Unimplemented"/>'),
            "CastCard/01.xml": cast(1, "番兵"), "CastCard/02.xml": cast(2, "案内役"),
            "CastCard/99.xml": cast(99, "不正な同行者").replace("<Level>1", "<Level>invalid"),
            "ItemCard/01.xml": item(1, "目印"), "ItemCard/02.xml": item(2, "比較用カード", probe),
            "ItemCard/03.xml": item(3, "失敗用カード", fail),
        }.items():
            archive.writestr(file, xml)
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7, party=dict(
        money=0, backpack=[], members=[dict(name=name, level=3, coupons={}) for name in ("甲子", "乙子")],
    ))), encoding="utf-8")

    start = dict(command="start", path=str(path), inn_path=str(inn))
    choose = dict(command="choose", id=0)
    proceed = dict(command="choose", id=1)
    inventory = dict(command="adventure_inventory")
    suspend = dict(command="suspend")

    def click(index):
        return dict(command="click", id=index)

    def use(index):
        return dict(command="use_item", member_slot=1, item_index=index)

    def result(reply):
        assert "result" in reply, reply
        return reply["result"]

    def shown(reply):
        return "".join(span["text"] for span in result(reply)["spans"])

    (opened, area_entry, area_true, area_false, area_idle,
     battle_entry, battle_suspend, battle_true, battle_false, battle_ready, _, _, victory,
     after_battle, _, _, card_entry, card_suspend, restored_card, card_true, card_false, card_done,
     after_card, _, before_errors, failed_click, after_click, after_failed_selection, _, failed_card, after_use,
     failed_battle, after_start, unsupported_battle,
     before_suspend, marker_report, _, prepared, suspended) = (*engine_requests(
        start, click(0), proceed, choose, choose,
        click(1), dict(command="save_adventure"), proceed, choose, choose,
        dict(command="set_battle_action", member_slot=0, hand_index=0),
        dict(command="set_battle_action", member_slot=1, hand_index=0),
        dict(command="start_battle_round"),
        click(2), choose, click(5), use(0), suspend,
    ), *engine_requests(
        dict(command="resume", inn_path=str(inn)), proceed, choose, choose,
        click(2), choose, inventory,
        click(3), inventory, click(2), choose, use(1), inventory, click(4), inventory,
        click(7), click(5), click(2), choose, click(5), suspend,
    ))
    for route, views, entry, updated, card in (
        ("area", (area_entry, area_true, area_false), "2 / 最初 / 閉 / ", "3 / 到着 / 開", "目印"),
        ("battle", (battle_entry, battle_true, battle_false), "3 / 到着 / 開 / 乙子", "4 / 戦闘 / 閉", "目印"),
        ("item", (card_entry, card_true, card_false), "4 / 戦闘 / 閉 / 乙子", "5 / 使用 / 開", "比較用カード"),
    ):
        actual = [shown(view) for view in views]
        assert actual == [
            f"入口 / {entry} / {card}",
            f"真 / {updated} / 甲子 / 乙子 / {card}",
            f"偽 / {updated} /  / {card}",
        ], (route, actual)
        assert "auto_advance_choice" not in result(views[0]), route
        assert result(views[1])["auto_advance_choice"] == 0, route
        assert result(views[0])["choices"] == [{"id": 1, "label": "進む"}], route
        assert result(views[0])["selection_columns"] == 2, route
        assert result(views[0])["spans"][0] == {"color": "red", "text": "入口"}, route
        assert result(views[0])["message_layout"] == dict(
            centering_x=True, centering_y=True, boundary_check=True, monospace=True
        ), route
        assert result(views[1])["speaker_slot"] == 1, route
        assert "message_layout" not in result(views[1]), route
    assert result(area_idle)["phase"] == result(card_done)["phase"] == "area"
    assert result(battle_ready)["phase"] == "battle"
    assert result(victory)["battle_result"] == "victory" and result(victory)["phase"] == "area"
    assert shown(after_battle) == "帰着 / 4 / 戦闘 / 閉 /  / #c"
    assert shown(after_card) == "帰着 / 5 / 使用 / 開 /  / #c"
    assert shown(after_failed_selection) == shown(after_card)
    assert shown(marker_report) == "帰着 / 5 / 使用 / 開 /  / 目印"

    assert result(battle_suspend)["adventure_saved"], battle_suspend
    assert result(card_suspend)["phase"] == "suspended", card_suspend
    assert shown(restored_card) == shown(card_entry) and result(restored_card)["choices"] == result(card_entry)["choices"]
    for failed, after in ((failed_click, after_click), (failed_card, after_use), (failed_battle, after_start)):
        assert failed["error"].endswith("invalid WSN cast level: invalid"), failed
        assert result(after) == result(before_errors)
    assert unsupported_battle["error"].endswith(
        "unsupported WSN event content: Start/Unimplemented"
    ), unsupported_battle
    companions = [{"id": 2, "name": "案内役"}]
    for view in (opened, area_idle, battle_ready, victory, card_done, before_suspend, prepared):
        assert result(view)["companions"] == companions, view
    assert result(suspended)["phase"] == "suspended"
    before = json.loads(inn.read_text(encoding="utf-8"))["next_checkpoint"]
    assert before["selection"] == {"Party": 0}

    # Start a new engine and save immediately to observe the restored member selection.
    resumed, saved, carried, report, _, removed, after_remove = engine_requests(
        dict(command="resume", inn_path=str(inn)), dict(command="save_adventure"),
        inventory, click(2), choose, click(6), inventory,
    )
    assert result(resumed)["phase"] == "area" and result(resumed)["companions"] == companions
    assert result(saved)["adventure_saved"]
    after = json.loads(inn.read_text(encoding="utf-8"))["next_checkpoint"]
    for field in ("selection", "flags", "steps", "variants", "fighters"):
        assert after[field] == before[field], field
    assert result(carried) == result(before_errors)
    assert shown(report) == shown(marker_report)
    assert not result(removed).get("companions")
    assert not result(after_remove)["backpack"]


def check_round_and_defeat_settings(root):
    def event(number, contents):
        return f"""<Event><Ignitions><Number>{number}</Number></Ignitions>
<Contents><ContentsLine>{contents}</ContentsLine></Contents></Event>"""

    def message(text):
        return f'<Talk type="Message"><Text>{text}</Text></Talk>'

    def effect(target, motion):
        return f"""<Effect targetm="{target}" effecttype="None" resisttype="Unfail">
<Motions>{motion}</Motions></Effect>"""

    damage = '<Motion type="Damage" damagetype="Max" value="0"/>'
    recovery = '<Motion type="Heal" damagetype="Max" value="0"/>'
    choose = dict(command="choose", id=0)
    turn = dict(command="start_battle_round")
    escape = dict(command="escape_battle")

    def scenario(name, props="", summary_props="", events="", bind=20):
        path = root / f"round-{name}.wsn"
        area = f"""<Area><Property><Id>7</Id><Name>試験場</Name></Property>
<Events>{event(1, '<Set type="Flag" flag="開門" value="True"/><Start type="Battle" id="1"/>')}</Events></Area>"""
        battle = f"""<Battle><Property><Id>1</Id><Name>試験戦</Name>{props}</Property>
<EnemyCards><EnemyCard><Property><Id>1</Id><Flag>開門</Flag></Property></EnemyCard></EnemyCards>
<Events>{events}</Events></Battle>"""
        enemy = f"""<CastCard><Property><Id>1</Id><Name>見張り</Name><Level>1</Level>
<Life max="50">50</Life><Status><Bind duration="{bind}"/><FaceUp duration="10"/></Status>
</Property></CastCard>"""
        with ZipFile(path, "w") as archive:
            for file, xml in {
                "Summary.xml": SUMMARY.replace("</Property>", summary_props + "</Property>", 1),
                "Area/01.xml": area, "Battle/01.xml": battle, "CastCard/01.xml": enemy,
            }.items():
                archive.writestr(file, xml)
        return dict(command="start", path=str(path), member_levels=[3])

    disable_over = "<PartyEnvironment><GameOver>Disable</GameOver></PartyEnvironment>"
    defeat = event(3, effect("Party", recovery) + message("敗北後の回復"))
    faint = effect("Party", damage)
    vanish = effect("Party", '<Motion type="VanishTarget"/>')

    # The round-end event observes the condition before time elapses.
    end = event(6, message("ラウンド終了"))
    start = scenario("timing", events=end, bind=1)
    ready, _, round_end, second = [reply["result"] for reply in engine_requests(
        start, dict(command="set_battle_action", member_slot=0, hand_index=0), turn, choose
    )]
    assert ready["battle"]["enemies"][0]["bind_turns"] == round_end["battle"]["enemies"][0]["bind_turns"] == 1
    assert round_end["message"] == "ラウンド終了"
    assert second["battle_round"] == 2 and "bind_turns" not in second["battle"]["enemies"][0]

    # Event 6 can lower the last enemy and the party to zero at once.
    # Defeat is checked first, before victory or elapsed time.
    lethal_end = event(6, '<Set type="Flag" flag="開門" value="False"/>' + faint)
    start = scenario("defeat-first", events=lethal_end + defeat + event(1, message("勝利")))
    _, lost, area = [reply["result"] for reply in engine_requests(start, turn, choose)]
    assert lost["message"] == "敗北後の回復" and lost["battle_result"] == "defeat"
    assert area["phase"] == "area" and area["skill_members"][0]["active"]

    for name, summary_props, contents, result_event, expected in (
        ("faint-allowed", "", faint, "", "battle_defeat"),
        ("faint-disabled", disable_over, faint, defeat, "battle"),
        ("vanish-disabled", disable_over, vanish, "", "battle_defeat"),
        ("force-allowed", "", '<End type="BadEnd"/>', "", "battle_defeat"),
        ("force-disabled", disable_over, '<End type="BadEnd"/>', defeat, "battle"),
    ):
        start = scenario(name, summary_props=summary_props, events=event(6, contents) + result_event)
        result = engine_requests(start, turn)[-1]["result"]
        assert result["phase"] == expected, (name, result)
        if expected == "battle":
            assert result["battle_round"] == 2 and "battle_result" not in result
        else:
            assert result["finished"] and result["battle_result"] == "defeat"

    start = scenario("force-with-handler", events=event(6, '<End type="BadEnd"/>') + defeat)
    _, lost, area = [reply["result"] for reply in engine_requests(start, turn, choose)]
    assert lost["battle_result"] == "defeat" and lost["message"] == "敗北後の回復"
    assert area["phase"] == "area"

    start = scenario("force-at-opening", events=event(5, '<End type="BadEnd"/>') + defeat)
    result = engine_requests(start)[0]["result"]
    assert result["phase"] == "battle_defeat" and result["finished"]

    escape_event = event(2, message("逃走イベント"))
    for name, props, summary_props, allowed in (
        ("escape-default", "", "", True),
        ("escape-battle-disabled", "<RunAway>False</RunAway>", "", False),
        ("escape-party-disabled", "<RunAway>True</RunAway>",
         "<PartyEnvironment><RunAway>Disable</RunAway></PartyEnvironment>", False),
    ):
        start = scenario(name, props, summary_props, escape_event + end)
        ready, escaped, followup = engine_requests(start, escape, choose if allowed else turn)
        assert ready["result"]["can_escape"] is allowed
        if allowed:
            assert escaped["result"]["message"] == "逃走イベント"
        else:
            assert escaped["error"] == "battle escape is disabled"
        assert followup["result"]["message"] == "ラウンド終了"


def write_defense_fixture(path):
    path.mkdir(parents=True, exist_ok=True)
    file = path / "WSN 防御ボーナスの重複.wsn"
    cases = (
        ("+5 × 6", [1] * 6),
        ("+5 × 7", [1] * 7),
        ("単独 +10", [2]),
        ("+10 × 2", [2, 2]),
        ("+5 × 7 と -1", [1] * 7 + [3]),
        ("+10 × 2 と -10", [2, 2, 4]),
    )
    summary = """<Summary dataVersion="2"><Property><Name>WSN 防御ボーナスの重複</Name>
<Author>検証用</Author><Description>通常ダメージと最大値ダメージで、防御補正の境界を確認します。</Description>
<Level min="1" max="10"/><StartAreaId>1</StartAreaId></Property></Summary>"""
    area = """<Area><Property><Id>1</Id><Name>防御試験場</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions>
<Contents><Start type="Battle" id="1"/></Contents></Event></Events></Area>"""
    enemies = "".join(
        f'<EnemyCard><Property><Id>{i}</Id><Location left="{60 + 95 * (i - 1)}" top="155"/>'
        '</Property></EnemyCard>' for i in range(1, len(cases) + 1)
    )
    battle = f"""<Battle><Property><Id>1</Id><Name>防御試験</Name></Property>
<EnemyCards spreadtype="Custom">{enemies}</EnemyCards>
<Events><Event><Ignitions><Number>5</Number></Ignitions><Contents><ContentsLine>
<Effect targetm="CouponHolder" holdingcoupon="防御試験対象" effecttype="None" resisttype="Unfail">
<Motions><Motion type="Damage" damagetype="Normal" value="0"/></Motions></Effect>
<Talk type="Message"><Text>通常ダメージ後。左から HP 199、200、200、200、199、199 を確認します。</Text></Talk>
<Effect targetm="CouponHolder" holdingcoupon="防御試験対象" effecttype="None" resisttype="Unfail">
<Motions><Motion type="Damage" damagetype="Max" value="0"/></Motions></Effect>
<Talk type="Message"><Text>最大値ダメージ後。全員の HP が 0 になります。</Text></Talk>
</ContentsLine></Contents></Event>
<Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
<Talk type="Message"><Text>全員を倒しました。</Text></Talk><End complete="True"/>
</ContentsLine></Contents></Event></Events></Battle>"""
    with ZipFile(file, "w", ZIP_DEFLATED) as archive:
        archive.writestr("Summary.xml", summary)
        archive.writestr("Area/01.xml", area)
        archive.writestr("Battle/01.xml", battle)
        for i, (name, items) in enumerate(cases, 1):
            cards = "".join(
                f"<ItemCard><Property><LinkId>{item}</LinkId></Property></ItemCard>" for item in items
            )
            archive.writestr(f"CastCard/{i:02}.xml", f"""<CastCard><Property>
<Id>{i}</Id><Name>{name}</Name><Level>10</Level><Life max="200">200</Life>
<Status><FaceUp duration="10"/></Status>
<Ability><Physical dex="10"/></Ability><ImagePath>Material/標的.bmp</ImagePath>
<Coupons><Coupon value="0">防御試験対象</Coupon></Coupons>
</Property><ItemCards>{cards}</ItemCards></CastCard>""")
        for i, defense in enumerate((5, 10, -1, -10), 1):
            archive.writestr(f"ItemCard/{i:02}.xml", f"""<ItemCard><Property>
<Id>{i}</Id><Name>防御 {defense:+}</Name><UseLimit max="0">0</UseLimit>
<Ability physical="Dex" mental="Brave"/><EnhanceOwner defense="{defense}"/>
</Property><Motions/></ItemCard>""")
        archive.writestr("Material/標的.bmp", ART)
    return file


MEMBER_BRANCHES = (
    ("Coupon", "称号"), ("Ability", "能力"), ("Status", "状態"),
    ("Item", "アイテム"), ("Skill", "技能"), ("Beast", "召喚獣"),
)
MEMBER_BRANCH_CASES = (
    ("Random", (), "誰か一人・全員失敗"),
    ("Party", (1, 2, 3), "パーティ全員・全員成功"),
    ("Random", (2, 3), "誰か一人・2人目から成功"),
    ("Party", (1,), "パーティ全員・2人目から失敗"),
)


def write_member_branch_fixture(path, *, battle=False):
    path.mkdir(parents=True, exist_ok=True)
    file = path / "WSN 分岐後の選択メンバ.wsn"

    def event(contents, number=1):
        return (f'<Event><Ignitions><Number>{number}</Number></Ignitions>'
                f'<Contents>{contents}</Contents></Event>')

    def line(contents):
        return f'<ContentsLine>{contents}</ContentsLine>'

    def branch(kind, attrs, yes, no):
        return f'<Branch type="{kind}" {attrs}><Contents>{yes}{no}</Contents></Branch>'

    def select(slot, contents):
        success = line('<Start name="○"/>' + contents)
        return (f'<Branch type="Select" method="Valued"><Coupons><Coupon value="1">＿{"１２３"[slot - 1]}'
                f'</Coupon></Coupons><Contents>{success}</Contents></Branch>')

    def talk(text, name="", children=""):
        contents = f"<Contents>{children}</Contents>" if children else ""
        return f'<Talk type="Message" name="{name}"><Text>{text}</Text>{contents}</Talk>'

    mark = '<Get type="Coupon" coupon="分岐後の印" value="0" targets="Selected"/>'
    after = branch("Coupon", 'coupon="分岐後の印" targets="Selected"',
                   talk("選択中を対象に称号付与 [#M]", "○"), talk("称号付与失敗 [#M]", "×"))
    yes = talk("成功 [#m]", "○", line(mark + after))
    no = talk("失敗 [#m]", "×", line(mark + after))
    companion = ('<Get type="Cast" id="2"/>'
                 '<Branch type="RandomSelect"><CastRanges><CastRange>Npc</CastRange></CastRanges>'
                 '<Contents>{}</Contents></Branch>')
    entries = {}
    menus = []
    for index, (kind, label) in enumerate(MEMBER_BRANCHES, 1):
        choices = []
        for case, (scope, matching, case_label) in enumerate(MEMBER_BRANCH_CASES):
            if kind == "Ability":
                # Critical success and failure still apply at extreme levels.
                level = (30000, -30000, 10, 10)[case]
                attrs = f'targetm="{scope}" value="{level}" physical="Dex" mental="Brave"'
                action = ""
            elif kind == "Status":
                attrs = f'targetm="{scope}" status="Bind"'
                action = ('<Effect targetm="Selected" effecttype="None" resisttype="Unfail">'
                          '<Motions><Motion type="Bind" duration="10"/></Motions></Effect>')
            else:
                resource = 'coupon="分岐条件"' if kind == "Coupon" else 'id="1" number="1"'
                attrs = f'targets="{scope}" {resource}'
                action = f'<Get type="{kind}" targets="Selected" {resource} value="0"/>'

            def prepare(contents):
                if action:
                    for slot in reversed(matching):
                        contents = select(slot, action + contents)
                return contents

            probe = branch(kind, attrs, yes, no)
            reset = branch("Coupon", 'coupon="存在しない称号" targets="Random"',
                           '<Start name="○"/>', line('<Start name="×"/>' + probe))
            for prior, setup in (("選択なし", reset), ("先頭を選択", select(1, probe))):
                choices.append(line(f'<Start name="{case_label}／{prior}"/>' + prepare(setup)))
            if kind == "Ability" and case == 0:
                choices.append(line('<Start name="誰か一人／同行者を事前選択"/>'
                                    + companion.format(line('<Start name="○"/>' + probe))))
            if kind == "Ability" and case == 1:
                selected_check = branch(kind, attrs.replace('targetm="Party"', 'targetm="Selected"'), yes, no)
                choices.append(line('<Start name="選択中／呪縛中の同行者"/>'
                                    + companion.format(line('<Start name="○"/>' + selected_check))))
            if kind == "Item" and case == 1:
                setup = companion.format(line('<Start name="○"/>' + probe))
                choices.append(line('<Start name="パーティ全員・全員成功／同行者を事前選択"/>' + prepare(setup)))
        menu = talk("試す条件を選んでください。", children="".join(choices))
        if battle:
            entries[f"Battle/{index:02}.xml"] = (
                f'<Battle><Property><Id>{index}</Id><Name>{label}</Name></Property>'
                '<EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards>'
                f'<Events>{event(menu, 5)}</Events></Battle>')
            menu = f'<Start type="Battle" id="{index}"/>'
        menus.append(f'<MenuCard><Property><Name>{label}</Name><ImagePath>Material/カード.bmp</ImagePath>'
                     f'</Property><Events>{event(menu)}</Events></MenuCard>')

    entries["Summary.xml"] = """<Summary dataVersion="2"><Property><Name>WSN 分岐後の選択メンバ</Name>
<Author>検証用</Author><Description>冒険者3人で入り、分岐のカードと条件を選びます。角括弧内に分岐直後と
「選択中」への称号付与後の名前が出ます。能力判定では出目により分岐先が変わります。
条件ごとに開始し直すと、前回の称号、状態、所有カードが判定に影響しません。</Description>
<Level min="1" max="20"/><StartAreaId>7</StartAreaId></Property></Summary>"""
    entries["Area/01.xml"] = ('<Area><Property><Id>7</Id><Name>選択メンバの確認</Name></Property>'
                              f'<MenuCards>{"".join(menus)}</MenuCards></Area>')
    for cast_id, name in ((1, "番兵"), (2, "案内役")):
        entries[f"CastCard/{cast_id:02}.xml"] = f"""<CastCard><Property><Id>{cast_id}</Id><Name>{name}</Name>
<ImagePath>Material/カード.bmp</ImagePath><Level>1</Level><Life max="30">30</Life>
<Status><Bind duration="10"/></Status></Property></CastCard>"""
    for kind, label in MEMBER_BRANCHES[-3:]:
        entries[f"{kind}Card/01.xml"] = f"""<{kind}Card><Property><Id>1</Id><Name>確認用{label}</Name>
<ImagePath>Material/カード.bmp</ImagePath><Target>None</Target><Level>1</Level>
<UseLimit max="10">10</UseLimit><Attachment>True</Attachment>
</Property><Motions><Motion type="NoEffect"/></Motions></{kind}Card>"""
    with ZipFile(file, "w", ZIP_DEFLATED) as archive:
        for name, content in entries.items():
            archive.writestr(name, content)
        archive.writestr("Material/カード.bmp", ART)
    return file


def check_member_branches(root):
    members = ("甲", "乙", "丙")
    inn = root / "member-branch-inn.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7, party=dict(
        money=0, backpack=[], members=[dict(name=name, level=level, coupons={})
                                      for name, level in zip(members, (1, 20, 20))],
    ))), encoding="utf-8")
    choose = dict(command="choose", id=0)

    def shown(reply):
        assert "result" in reply, reply
        result = reply["result"]
        displayed = "".join(span["text"] for span in result["spans"])
        assert result["message"] == displayed, reply
        return displayed

    for battle in (False, True):
        path = write_member_branch_fixture(root / str(battle), battle=battle)
        for index, (kind, _) in enumerate(MEMBER_BRANCHES):
            start = dict(command="start", path=str(path), inn_path=str(inn))
            click = dict(command="click", id=index)
            _, menu = engine_requests(start, click)
            choices = menu["result"]["choices"]
            assert len(choices) == {"Ability": 10, "Item": 9}.get(kind, 8), menu
            for choice in choices:
                _, _, immediate, followup = engine_requests(
                    start, click, dict(command="choose", id=choice["id"]), choose,
                )
                assert "spans" in immediate.get("result", {}), (battle, kind, choice, immediate)
                result, selected = shown(immediate).removesuffix("]").split(" [")
                after = shown(followup)
                assert after.startswith("選択中を対象に称号付与 ["), (kind, choice, after)
                actual_target = after.removesuffix("]").split(" [")[1]
                assert actual_target in ((*members, "案内役") if not selected else (selected,)), after
                name = choice["label"]
                if name == "選択中／呪縛中の同行者":
                    assert (result, selected) == ("失敗", "案内役"), (battle, immediate)
                    continue
                if kind == "Ability":
                    decisive = result == ("成功" if name.startswith("誰か一人") else "失敗")
                    assert (selected in members if decisive else selected == ""), (choice, immediate)
                    continue
                case = next(i for i, (_, _, text) in enumerate(MEMBER_BRANCH_CASES)
                            if name.startswith(text))
                assert result == ("成功" if case in (1, 2) else "失敗"), (kind, choice, immediate)
                prior = "甲" if name.endswith("先頭を選択") else ""
                if kind in ("Item", "Skill", "Beast") and case == 1:
                    assert selected in members, (kind, choice, immediate)
                else:
                    expected = "乙" if case >= 2 else "" if kind == "Coupon" else prior
                    assert selected == expected, (kind, choice, immediate)


def check_defense_stacking(root):
    path = write_defense_fixture(root)
    choose = dict(command="choose", id=0)
    replies = engine_requests(
        dict(command="start", path=str(path), member_levels=[3]),
        choose, choose, dict(command="start_battle_round"), choose,
    )
    normal, maximum, _, victory, finished = (reply["result"] for reply in replies)
    assert normal["message"].startswith("通常ダメージ後"), normal
    assert [enemy["hp"] for enemy in normal["battle"]["enemies"]] == [199, 200, 200, 200, 199, 199]
    assert maximum["message"].startswith("最大値ダメージ後"), maximum
    assert victory["message"] == "全員を倒しました。" and victory["battle_result"] == "victory"
    assert finished["finished"]


def write_audio_fixture(path):
    def event(number, contents):
        return f"""<Event><Ignitions><Number>{number}</Number></Ignitions>
<Contents><ContentsLine>{contents}</ContentsLine></Contents></Event>"""

    def menu(id, name):
        return f"""<MenuCard><Property><Name>{name}</Name></Property>
<Events>{event(1, f'<Start type="Battle" id="{id}"/>')}</Events></MenuCard>"""

    secondary_bgm = '<Play type="Bgm" path="Material/sub.wav" channel="1" volume="65" loopcount="3" fadein="240"/>'
    opening = rf"""
<Set type="Flag" flag="開門" value="True"/>
<Play type="Bgm" path="Material\main.wav"/>
<Play type="Bgm" path="Material/main.wav" channel="0" volume="100" loopcount="0" fadein="0"/>
{secondary_bgm}
<Play type="Bgm" path="Material/invalid.wav" channel="-1"/>
<Play type="Bgm" path="Material/invalid.wav" channel="2"/>
<Play type="Sound" path="Material/effect.wav" channel="0" volume="100" loopcount="1" fadein="0"/>
<Play type="Sound" path="Material/sub-effect.wav" channel="1" volume="35" loopcount="2" fadein="80"/>
<Play type="Sound" path="Material/invalid.wav" channel="2"/>
<Play type="Sound" path="" channel="1"/>
<Change type="Area" id="8"/>
"""
    area = f"""<Area><Property><Id>7</Id><Name>音声の開始</Name></Property>
<Events>{event(1, opening)}</Events></Area>"""
    destination = f"""<Area><Property><Id>8</Id><Name>音声の確認</Name></Property>
<Events>{event(1, '<Play type="Sound" path="Material/effect.wav"/>')}</Events>
<MenuCards>{menu(1, "BGMを継続する戦闘")}{menu(2, "副音声を変更する戦闘")}
{menu(3, "逃走イベントから戻る戦闘")}
<MenuCard><Property><Name>副音声を再開</Name></Property><Events>{event(1, secondary_bgm)}</Events></MenuCard>
</MenuCards></Area>"""
    enemy = """<CastCard><Property><Id>1</Id><Name>試験相手</Name><Level>1</Level>
<Life max="20">20</Life><Status><Bind duration="10"/></Status></Property></CastCard>"""
    def battle(id, music, round_contents):
        return f"""<Battle><Property><Id>{id}</Id><Name>音声の試験</Name>{music}</Property>
<EnemyCards><EnemyCard><Property><Id>1</Id><Flag>開門</Flag></Property></EnemyCard></EnemyCards>
<Events>
{event(5, '<Set type="Flag" flag="開門" value="True"/>')}
{event(-1, round_contents + '<Set type="Flag" flag="開門" value="False"/>')}
</Events></Battle>"""

    continuing = battle(1, '<MusicPath continue="True" channel="1">Material/battle.wav</MusicPath>',
                        '<Play type="Bgm" channel="1" fadein="150"/>'
                        '<Talk type="Message"><Text>副音声だけを停止しました。</Text></Talk>')
    replacing = battle(2, '<MusicPath channel="1" volume="55" loopcount="2" fadein="300">Material/battle.wav</MusicPath>', "")
    escaping = replacing.replace("<Id>2</Id>", "<Id>3</Id>", 1).replace(
        "</Events>", event(2, '<Call type="Package" call="1"/>'
                           '<Talk type="Message"><Text>呼び出し元に戻りました。</Text></Talk>') + "</Events>"
    )
    escape_package = """<Package><Property><Id>1</Id><Name>逃走先の選択</Name></Property>
<Events><Event><Contents><Talk type="Message"><Text>逃走先を選んでください。</Text><Contents>
<ContentsLine><Start name="行き止まり"/><Set type="Flag" flag="開門" value="False"/>
<Change type="Area" id="99"/></ContentsLine>
<Change type="Area" name="帰還" id="8"/>
</Contents></Talk></Contents></Event></Events></Package>"""
    summary = SUMMARY.replace("風待ちの塔", "WSN 主音声と副音声", 1).replace(
        "依頼です。\n来たれ冒険者。", "主音声と副音声の再生・停止と戦闘前の音声への復帰を確かめます。", 1
    )
    files = {
        "Summary.xml": summary, "Area/07.xml": area, "Area/08.xml": destination,
        "Battle/01.xml": continuing, "Battle/02.xml": replacing, "CastCard/01.xml": enemy,
        "Battle/03.xml": escaping, "Package/01.xml": escape_package,
        "Material/塔.bmp": ART,
    }
    for file, data in files.items():
        target = path / file
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data.encode() if isinstance(data, str) else data)

    rate = 8000
    for name, frequency, seconds in (
        ("main", 261.63, 1), ("sub", 392, 4), ("battle", 523.25, 2),
        ("effect", 659.25, 0.18), ("sub-effect", 880, 0.22),
    ):
        with wave.open(str(path / "Material" / f"{name}.wav"), "wb") as sound:
            sound.setparams((1, 2, rate, 0, "NONE", "not compressed"))
            sound.writeframes(b"".join(
                struct.pack("<h", round(2100 * math.sin(math.tau * frequency * sample / rate)))
                for sample in range(round(rate * seconds))
            ))
    return path / "Summary.xml"


def check_audio(root):
    path = write_audio_fixture(root / "audio")
    inn = root / "audio-inn.json"
    start = dict(command="start", path=str(path), inn_path=str(inn), member_levels=[3])
    continue_bgm = dict(command="click", id=0)
    replace_bgm = dict(command="click", id=1)
    turn = dict(command="start_battle_round")
    choose = dict(command="choose", id=0)

    def audio(kind, path, channel=0, volume=100, loopcount=None, fadein=0):
        return dict(kind=kind, path=f"Material/{path}.wav" if path else "",
                    channel=channel, volume=volume, fadein=fadein,
                    loopcount=(0 if kind == "bgm" else 1) if loopcount is None else loopcount)

    main = audio("bgm", "main")
    sub = audio("bgm", "sub", channel=1, volume=65, loopcount=3, fadein=240)
    effect = audio("sound", "effect")
    secondary_effect = audio("sound", "sub-effect", channel=1, volume=35, loopcount=2, fadein=80)
    restored = sub | dict(fadein=0)
    battle_music = audio("bgm", "battle", channel=1, volume=55, loopcount=2, fadein=300)
    restart_sub = dict(command="click", id=3)
    replies = engine_requests(start, continue_bgm, turn, choose, restart_sub, replace_bgm, turn, dict(command="suspend"))
    assert all("result" in reply for reply in replies), replies
    opening, continuing, stopped, returned, restarted, replacing, restored_area, suspended = [
        reply["result"] for reply in replies
    ]
    assert opening["audio"] == [main, main, sub, effect, secondary_effect, effect]
    assert opening["bgm"] == [main["path"], main["path"]]
    assert opening["sounds"] == [effect["path"], effect["path"]]
    assert continuing["phase"] == "battle" and "audio" not in continuing and not continuing["bgm"]
    assert stopped["phase"] == "message"
    assert stopped["audio"] == [audio("bgm", "", channel=1, fadein=150)] and not stopped["bgm"]
    assert returned["battle_result"] == "victory" and "audio" not in returned
    assert restarted["audio"] == [sub]
    assert replacing["audio"] == [battle_music] and not replacing["bgm"]
    assert restored_area["battle_result"] == "victory" and restored_area["audio"] == [restored]
    assert suspended["phase"] == "suspended"

    resumed, continued = [reply["result"] for reply in engine_requests(
        dict(command="resume", inn_path=str(inn)), continue_bgm
    )]
    assert resumed["audio"] == [main, restored] and resumed["bgm"] == [main["path"]]
    assert "audio" not in continued

    escape_inn = root / "escape-inn.json"
    _, ready, pending, denied, broken, retried, returned, saved = engine_requests(
        start | dict(inn_path=str(escape_inn)), dict(command="click", id=2),
        dict(command="escape_battle"), dict(command="save_adventure"), choose, choose,
        dict(command="choose", id=1), dict(command="save_adventure"),
    )
    assert ready["result"]["audio"] == [battle_music]
    assert pending["result"]["message"] == "逃走先を選んでください。"
    assert denied.get("result", {}).get("adventure_saved") or "cannot" in denied["error"]
    assert broken["error"] == retried["error"] == "no WSN area with ID 99"
    assert returned["result"]["phase"] == "area" and returned["result"]["audio"] == [restored, effect]
    assert "battle" not in returned["result"]
    assert saved["result"]["adventure_saved"]
    checkpoint = json.loads(escape_inn.read_bytes())["next_checkpoint"]
    assert checkpoint["flags"]["開門"]["value"] is True


def check_effect_ignition(root):
    def message(text, name=""):
        return f'<Talk type="Message" name="{name}"><Text>{text}</Text></Talk>'

    def trigger(contents, *, key="", number=""):
        return f"""<Event><Ignitions><Number>{number}</Number><KeyCodes>{key}</KeyCodes>
</Ignitions><Contents><ContentsLine>{contents}</ContentsLine></Contents></Event>"""

    def effect(scope, key, *, lethal=False, resist="Unfail", motion=None):
        damage_type = "Max" if lethal else "Normal"
        if motion is None:
            motion = f'<Motion type="Damage" damagetype="{damage_type}" value="0"/>'
        return f"""<Effect targetm="{scope}" effecttype="None" resisttype="{resist}"
successrate="-5" ignite="True"><Motions>{motion}</Motions><KeyCodes>{key}</KeyCodes></Effect>"""

    def check_coupon(coupon, scope, present, label, rest=""):
        def branch(name, found):
            if found != present:
                return message("称号の状態が不正", name)
            if not rest:
                return message(label, name)
            return f'<ContentsLine>{message(label, name)}{rest}</ContentsLine>'

        yes, no = branch("○", True), branch("×", False)
        return f'<Branch type="Coupon" targets="{scope}" coupon="{coupon}"><Contents>{yes}{no}</Contents></Branch>'

    shared_modes = ("removed", "failure", "success", "death", "paralyzed", "escape",
                    "no-death-event", "multi-retarget", "multi-break", "multi-victory")
    cases = [(mode, True) for mode in (*shared_modes, "retargeted", "nested")]
    cases += [(mode, False) for mode in shared_modes]
    for mode, ignite in cases:
        multi = mode.startswith("multi-")
        key = "逃走" if mode == "escape" else "打撃"
        remove = """
<Lose type="Coupon" targets="Enemy" coupon="＠効果対象"/>
<Get type="Coupon" targets="Enemy" coupon="＠効果対象"/>
""" if mode == "removed" else ""
        if mode == "multi-break":
            remove = '<Effect type="Break"/>'
        nested = ""
        if mode == "nested":
            nested = (
                '<Get type="Coupon" targets="Party" coupon="＠効果対象"/>'
                + '<Lose type="Coupon" targets="Party" coupon="＠効果対象"/>'
                + effect("Party", "内側", motion='<Motion type="Bind" duration="3"/>')
                + check_coupon("＠効果対象", "Enemy", True, "外側の対象を復元",
                    check_coupon("＠効果対象外", "Party", True, "外側の対象外を復元",
                        check_coupon("＠イベント対象", "Enemy", True, "外側のイベント対象を復元",
                            '<Get type="Coupon" targets="Party" coupon="＠効果対象"/>')))
            )
        redirect = """
<Lose type="Coupon" targets="Enemy" coupon="＠効果対象"/>
<Get type="Coupon" targets="Party" coupon="＠効果対象"/>
""" if mode == "retargeted" else ""
        if mode == "multi-victory":
            redirect = """
<Lose type="Coupon" targets="Enemy" coupon="＠効果対象"/>
<Get type="Coupon" targets="Enemy" coupon="＠効果対象"/>
"""
        if mode == "paralyzed":
            redirect = """<Effect targetm="CardTarget" effecttype="None" resisttype="Unfail">
<Motions><Motion type="Paralyze" damagetype="Fixed" value="1"/></Motions></Effect>"""
        area = f"""<Area><Property><Id>7</Id><Name>発火試験</Name></Property>
<Events>{trigger(
    effect("CardTarget", "空振り", lethal=True) + effect("Selected", "弱い罠")
    + message("探索を再開") + '<Get type="Item" id="1" targets="Selected"/>'
    + '<Start type="Battle" id="1"/>', number="1"
)}
{trigger(message("対象なしでもエリア着火"), key="空振り")}</Events>
<PlayerCardEvents><Events>
{trigger(message("罠の事前イベント"), key="弱い罠")}
{trigger(message("罠の成功イベント"), key="弱い罠○")}
{trigger(message("対象なしでは発火しない"), key="空振り")}
</Events></PlayerCardEvents></Area>"""
        on_death = message("対象の死亡イベント")
        if mode == "multi-retarget":
            on_death += '<Lose type="Coupon" targets="Enemy" coupon="＠効果対象"/>'
        death_event = "" if mode == "no-death-event" else trigger(on_death, number="1")
        second_enemy = f"""<EnemyCard><Property><Id>1</Id></Property><Events>
{trigger(message("後続対象の事前イベント"), key=key)}
{trigger(message("後続対象の死亡イベント"), number="1")}
</Events></EnemyCard>""" if multi else ""
        if mode == "multi-victory":
            second_enemy += f"""<EnemyCard><Property><Id>1</Id><Flag>開門</Flag></Property>
<Events>{trigger(message("非表示の敵が発火"), key=key)}</Events></EnemyCard>"""
        inner_area_event = trigger(
            check_coupon("＠効果対象", "Enemy", False, "内側では敵が対象外"),
            key="内側",
        )
        inner_player_event = trigger(
            check_coupon("＠効果対象外", "Party", False, "内側では除外称号なし",
                check_coupon("＠イベント対象", "Party", True, "内側のイベント対象")),
            key="内側",
        )
        battle = f"""<Battle><Property><Id>1</Id><Name>発火戦</Name></Property>
<EnemyCards><EnemyCard><Property><Id>1</Id></Property><Events>
{trigger(message("対象の事前イベント") + remove + nested, key=key)}
{trigger(message("対象の成功イベント"), key=key + "○")}
{trigger(message("対象の失敗イベント"), key=key + "×")}
{death_event}
</Events></EnemyCard>{second_enemy}</EnemyCards>
<Events>{trigger(message("戦闘の事前イベント") + redirect, key=key)}{inner_area_event}</Events>
<PlayerCardEvents><Events>
{trigger(message("変更先の事前イベント"), key=key)}
{trigger(message("変更先の成功イベント"), key=key + "○")}
{inner_player_event}
</Events></PlayerCardEvents></Battle>"""
        # Keep unrelated enemy turns out of deterministic resume comparisons.
        bind = '<Bind duration="10"/>' if mode in ("retargeted", "nested", "multi-break") else ""
        cast = f"""<CastCard><Property><Id>1</Id><Name>標的</Name><Level>1</Level>
<Life max="12">12</Life><Status><FaceUp duration="10"/>{bind}</Status></Property></CastCard>"""
        lethal = multi or mode in ("removed", "death", "paralyzed", "escape", "no-death-event")
        strike = effect("CardTarget", key, lethal=lethal,
                        resist="Avoid" if mode == "failure" else "Unfail",
                        motion='<Motion type="Bind" duration="3"/>' if mode == "retargeted" else None)
        contents = message("カードのイベントを開始")
        if ignite:
            contents += strike + message("カードのイベントを再開")
        motion = '<Motion type="NoEffect"/>' if ignite else (
            f'<Motion type="Damage" damagetype="{"Max" if lethal else "Normal"}" value="0"/>'
        )
        card_keys = "" if ignite else f"<KeyCodes>{key}</KeyCodes>"
        resist = "Avoid" if not ignite and mode == "failure" else "Unfail"
        item = f"""<ItemCard><Property><Id>1</Id><Name>発火試験カード</Name>
<Target allrange="{'True' if multi else 'False'}">Enemy</Target>
<EffectType>None</EffectType><ResistType>{resist}</ResistType><SuccessRate>-5</SuccessRate>
<UseLimit max="1">1</UseLimit>{card_keys}</Property><Motions>{motion}</Motions>
<Events>{trigger(contents)}</Events></ItemCard>"""
        path = root / f"effect-ignition-{mode}-{ignite}.wsn"
        with ZipFile(path, "w") as archive:
            for name, xml in {
                "Summary.xml": SUMMARY, "Area/01.xml": area, "Battle/01.xml": battle,
                "CastCard/01.xml": cast, "ItemCard/01.xml": item,
            }.items():
                archive.writestr(name, '<?xml version="1.0" encoding="UTF-8"?>\n' + xml)
            archive.writestr("Material/塔.bmp", ART)
        choose = dict(command="choose", id=0)
        expected_outcome = {
            "failure": ["対象の失敗イベント"],
            "success": ["対象の成功イベント"],
            "death": ["対象の死亡イベント"],
            "paralyzed": ["対象の成功イベント"],
            "escape": ["対象の成功イベント"],
            "no-death-event": ["対象の成功イベント"],
            "multi-retarget": ["対象の死亡イベント"],
            "multi-break": [],
            "multi-victory": ["対象の死亡イベント", "後続対象の事前イベント", "後続対象の死亡イベント"],
            "nested": [
                "内側では敵が対象外", "内側では除外称号なし", "内側のイベント対象",
                "外側の対象を復元", "外側の対象外を復元", "外側のイベント対象を復元",
                "対象の成功イベント",
            ],
            "removed": [],
            "retargeted": ["変更先の成功イベント"],
        }[mode]
        continuation = ["カードのイベントを再開"] if ignite and mode != "multi-break" else []
        expected = [
            "カードのイベントを開始", "戦闘の事前イベント",
            "変更先の事前イベント" if mode == "retargeted" else "対象の事前イベント",
            *expected_outcome, *continuation,
        ]
        target = {} if multi else {"enemy_id": 0}
        if mode == "nested" and ignite:
            # Issue #16: even the callback of an area effect with no targets
            # resumes from the original pending input in a fresh process.
            saved = root / "effect-inn.json"
            opening, stopped = engine_requests(
                dict(command="start", path=str(path), inn_path=str(saved), member_levels=[10]),
                dict(command="suspend"),
            )
            assert opening["result"]["can_save"] and stopped["result"]["phase"] == "suspended", (opening, stopped)
            restored, still_inside = engine_requests(
                dict(command="resume", inn_path=str(saved)), choose,
            )
            assert restored["result"]["message"] == opening["result"]["message"]
            assert still_inside["result"]["message"] == "罠の事前イベント", still_inside
        replies = engine_requests(
            dict(command="start", path=str(path), member_levels=[10]),
            choose, choose, choose, choose,
            dict(command="set_battle_action", member_slot=0, hand_index=1, **target),
            dict(command="start_battle_round"),
            *([choose] * len(expected)),
        )
        errors = [reply["error"] for reply in replies if "error" in reply]
        assert not errors, (mode, ignite, errors)
        messages = [reply["result"]["message"] for reply in replies if reply["result"]["phase"] == "message"]
        assert messages == [
            "対象なしでもエリア着火", "罠の事前イベント", "罠の成功イベント", "探索を再開",
            *expected,
        ], (mode, ignite, messages)
        final = replies[-1]["result"]
        if mode == "multi-victory":
            assert final["battle_result"] == "victory", final
        elif multi:
            assert final["phase"] == "battle", final
            first, second = final["battle"]["enemies"]
            assert first["targetable"] == (mode == "multi-break"), (mode, ignite, first)
            assert second["targetable"] and second["hp"] == 12, (mode, ignite, second)
        observed = replies[-2]["result"]
        enemy = observed["battle"]["enemies"][0]
        if lethal and mode not in ("removed", "multi-break"):
            assert not enemy["targetable"], enemy
        elif mode in ("success", "nested"):
            assert 0 < enemy["hp"] < 12, enemy
        else:
            assert enemy["hp"] == 12, (mode, enemy)
        if mode == "retargeted":
            assert "bind_turns" not in replies[4]["result"]["skill_members"][0]
            assert final["skill_members"][0]["bind_turns"] > 0

        if ignite and mode in ("nested", "multi-victory", "multi-break"):
            # An active card has its own target stack and charge. Check every
            # callback, including nested effect callbacks and effect break,
            # across process restarts without using an actual player inn.
            saved = root / f"effect-card-{mode}.json"
            def commands_with_debug(*commands):
                return [reply["result"] for reply in engine_requests(
                    *(dict(numeric_display="debug", **command) for command in commands))]
            baseline_start = [
                dict(command="start", path=str(path), member_levels=[10]),
                choose, choose, choose, choose,
                dict(command="set_battle_action", member_slot=0, hand_index=1, **target),
                dict(command="start_battle_round"),
            ]
            observed = commands_with_debug(*baseline_start, *([choose]*len(expected)))
            with_inn = [dict(baseline_start[0], inn_path=str(saved)), *baseline_start[1:]]
            paused, stopped = commands_with_debug(*with_inn, dict(command="suspend"))[-2:]
            assert paused["message"] == expected[0] and stopped["phase"] == "suspended"
            def health(view):
                return (
                    [(m.get("card_status",{}).get("hp"),m.get("card_status",{}).get("max_hp"))
                        for m in view.get("members",[])],
                    [(e.get("debug_details",{}).get("hp",e.get("hp")),
                      e.get("debug_details",{}).get("max_hp",e.get("max_hp")))
                        for e in (view.get("battle") or {}).get("enemies",[])],
                )
            def uses(view):
                return [[(item["name"], item.get("remaining_uses")) for item in member.get("items",[])]
                        for member in view.get("members",[])]
            pauses = 0
            for index, text in enumerate(expected):
                checkpoint = json.loads(saved.read_bytes())["next_checkpoint"]
                pauses += checkpoint["version"] == 5
                commands = [dict(command="resume", inn_path=str(saved)),
                            dict(command="numeric_snapshot"), choose]
                if index+1 < len(expected):
                    commands.append(dict(command="suspend"))
                restored, numeric, after, *more = commands_with_debug(*commands)
                before = observed[len(baseline_start)-1+index]
                assert restored["message"] == text and restored["can_save"], (mode,text,restored)
                assert health(numeric) == health(before), (mode,text,health(numeric),health(before))
                assert uses(numeric) == uses(before), (mode,text,uses(numeric),uses(before))
                following = observed[len(baseline_start)+index]
                assert after.get("message") == following.get("message"), (mode,text,after,following)
                assert health(after) == health(following), (mode,text,health(after),health(following))
                assert uses(after) == uses(following), (mode,text,uses(after),uses(following))
                if more: assert more[0]["phase"] == "suspended", more
            assert pauses >= 2, (mode,pauses)
            print("card effect resume", mode, pauses, "effect pauses", flush=True)


def check_cast_grant(root):
    path = root / "cast-grant.wsn"
    area = """<Area><Property><Id>7</Id><Name>訓練場</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
<Start/><Get type="Cast" id="2" startaction="Now"/><Get type="Cast" id="2" startaction="Now"/>
<Talk type="Message"><Text>同行者が加入した。</Text></Talk><Start type="Battle" id="1"/>
</ContentsLine></Contents></Event></Events></Area>"""
    battle = """<Battle><Property><Id>1</Id><Name>訓練</Name></Property>
<EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards>
<Events><Event><Ignitions><Number>-1</Number></Ignitions><Contents><ContentsLine>
<Get type="Cast" id="3" {timing}/>{departure}
</ContentsLine></Contents></Event></Events></Battle>"""
    enemy = """<CastCard><Property><Id>1</Id><Name>番兵</Name><Level>1</Level>
<Life max="9999">9999</Life><Status><Bind duration="20"/></Status></Property></CastCard>"""
    companion = """<CastCard><Property><Id>{id}</Id><Name>{name}</Name><Level>1</Level>
<Life max="50">50</Life></Property><BeastCards><BeastCard><Property><Name>合図</Name>
<Target>Enemy</Target><ResistType>Unfail</ResistType><UseLimit>0</UseLimit></Property>
<Motions><Motion type="Damage" element="All" damagetype="Fixed" value="1"/></Motions>
</BeastCard></BeastCards></CastCard>"""
    for timing, departure, first_actors, second_actors in (
        ("", "", [2, 3], [2, 3]),
        ('startaction="Now"', "", [2, 3], [2, 3]),
        ('startaction="CurrentRound"', "", [2, 3], [2, 3]),
        ('startaction="NextRound"', "", [2], [2, 3]),
        ('startaction="Now"', '<Lose type="Cast" id="2"/><Lose type="Cast" id="3"/>'
         '<Lose type="Cast" id="99"/>', [], []),
        ('startaction="NextRound"', '<Lose type="Cast" id="3"/>', [2], [2]),
    ):
        with ZipFile(path, "w") as archive:
            archive.writestr("Summary.xml", SUMMARY)
            archive.writestr("Area/01.xml", area)
            archive.writestr("Battle/01.xml", battle.format(timing=timing, departure=departure))
            archive.writestr("CastCard/01.xml", enemy)
            archive.writestr("CastCard/02.xml", companion.format(id=2, name="案内役"))
            archive.writestr("CastCard/03.xml", companion.format(id=3, name="援軍"))
        joined, ready, _, first, _, second = engine_requests(
            dict(command="start", path=str(path), member_levels=[8]),
            dict(command="choose", id=0),
            dict(command="set_battle_action", member_slot=0, hand_index=0),
            dict(command="start_battle_round"),
            dict(command="set_battle_action", member_slot=0, hand_index=0),
            dict(command="start_battle_round"),
        )
        assert joined["result"]["companions"] == [{"id": 2, "name": "案内役"}], joined
        assert ready["result"]["battle_round"] == 1, ready
        for reply, expected in ((first, first_actors), (second, second_actors)):
            actors = [action["actor"]["id"] for action in reply["result"]["battle_actions"]
                      if action["actor"]["side"] == "companion" and action["card"]["name"] == "合図"]
            assert sorted(actors) == expected, (timing, actors, reply)
        assert sorted(cast["id"] for cast in second["result"]["companions"]) == second_actors


def check_battle_skill_grant(root):
    path = root / "battle-skill-grant.wsn"
    area = """<Area><Property><Id>7</Id><Name>訓練場</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
<Start type="Battle" id="1"/>
</Contents></Event></Events></Area>"""
    battle = """<Battle><Property><Id>1</Id><Name>訓練</Name></Property>
<EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards>
<Events><Event><Ignitions><Number>5</Number></Ignitions><Contents><ContentsLine>
<Branch type="RandomSelect"><CastRanges><CastRange>Enemy</CastRange></CastRanges></Branch>
<Lose name="○" type="Skill" id="1" targets="Selected" number="1"/>
<Get type="Skill" id="2" targets="Selected" number="1"/>
<Effect targetm="Selected" effecttype="None" resisttype="Unfail">
<Motions><Motion type="DealSkillCard" element="All"/></Motions>
</Effect>
</ContentsLine></Contents></Event></Events></Battle>"""
    enemy = """<CastCard><Property><Id>1</Id><Name>番兵</Name><Level>1</Level>
<Life max="50">50</Life></Property><SkillCards>
<SkillCard><Property><LinkId>1</LinkId></Property></SkillCard></SkillCards></CastCard>"""
    skill = """<SkillCard><Property><Id>{id}</Id><Name>{name}</Name><Level>1</Level>
<Target>Enemy</Target><ResistType>Unfail</ResistType></Property>
<Motions><Motion type="Damage" element="All" damagetype="Fixed" value="1"/></Motions></SkillCard>"""
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", SUMMARY)
        archive.writestr("Area/01.xml", area)
        archive.writestr("Battle/01.xml", battle)
        archive.writestr("CastCard/01.xml", enemy)
        archive.writestr("SkillCard/01.xml", skill.format(id=1, name="古い技能"))
        archive.writestr("SkillCard/02.xml", skill.format(id=2, name="新しい技能"))
    ready, _, round_result = engine_requests(
        dict(command="start", path=str(path), member_levels=[8]),
        dict(command="set_battle_action", member_slot=0, hand_index=0),
        dict(command="start_battle_round"),
    )
    assert ready["result"]["battle_round"] == 1, ready
    enemy_action, = [action for action in round_result["result"]["battle_actions"]
                     if action["actor"]["side"] == "enemy"]
    assert enemy_action["card"]["name"] == "新しい技能", enemy_action


def check_menu_card_name(root):
    path = root / "menu-card-name.wsn"
    area = """<Area><Property><Id>7</Id><Name>中庭</Name></Property>
<MenuCards>
<MenuCard><Property><Name spchars="true">$段階$・%開門%</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
<Start/><Set type="Step" step="段階" value="1"/><Set type="Flag" flag="開門" value="True"/>
</ContentsLine></Contents></Event></Events></MenuCard>
<MenuCard><Property><Name spchars="false">$段階$</Name></Property></MenuCard>
<MenuCard><Property><Name>%開門%</Name></Property></MenuCard>
</MenuCards></Area>"""
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", SUMMARY)
        archive.writestr("Area/01.xml", area)
    before, after = engine_requests(
        dict(command="start", path=str(path), member_levels=[1]),
        dict(command="click", id=0),
    )
    assert [card["label"] for card in before["result"]["cards"]] == ["最初・閉", "$段階$", "%開門%"]
    assert [card["label"] for card in after["result"]["cards"]] == ["到着・開", "$段階$", "%開門%"]


def check_beast_grant(root):
    path = root / "beast-grant.wsn"
    area = """<Area><Property><Id>7</Id><Name>訓練場</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
<Start/><Get type="Beast" id="1" targets="Selected" number="2"/>
<Branch type="Beast" id="1" targets="Selected" number="2"><Contents>
<Talk type="Message" name="○"><Text>選択した冒険者が召喚獣を2枚得た。</Text></Talk>
<Talk type="Message" name="×"><Text>召喚獣が足りない。</Text></Talk>
</Contents></Branch>
</ContentsLine></Contents></Event></Events></Area>"""
    beast = """<BeastCard><Property><Id>1</Id><Name>守り手</Name>
<UseLimit>0</UseLimit><Attachment>False</Attachment></Property></BeastCard>"""
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", SUMMARY)
        archive.writestr("Area/01.xml", area)
        archive.writestr("BeastCard/01.xml", beast)
    reply, = engine_requests(dict(command="start", path=str(path), member_levels=[8]))
    assert reply["result"]["message"] == "選択した冒険者が召喚獣を2枚得た。", reply


def check_info_cards(root):
    area = """<Area><Property><Id>7</Id><Name>談話室</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
<Get type="Info" id="1"/><Get type="Info" id="1"/>
<Branch type="Info" id="1"><Contents>
<ContentsLine>
<Talk type="Message" name="○"><Text>依頼内容を受け取った。</Text></Talk>
<Lose type="Info" id="1"/>
<Branch type="Info" id="1"><Contents>
<End name="○" complete="False"/>
<Talk type="Message" name="×"><Text>依頼内容を返した。</Text></Talk>
</Contents></Branch>
</ContentsLine>
<End name="×" complete="False"/>
</Contents></Branch>
</ContentsLine></Contents></Event></Events></Area>"""
    info = """<InfoCard><Property><Id>1</Id><Name>依頼内容</Name>
<Description>依頼人からの手紙。</Description></Property></InfoCard>"""
    path = root / "info.wsn"
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", SUMMARY.encode())
        archive.writestr("Area/01.xml", area.encode())
        archive.writestr("InfoCard/01.xml", info.encode())
    acquired, removed = engine_requests(
        dict(command="start", path=str(path)), dict(command="choose", id=0),
    )
    assert acquired["result"]["message"] == "依頼内容を受け取った。"
    assert acquired["result"]["info_cards"] == [
        dict(id=1, name="依頼内容", description="依頼人からの手紙。")
    ]
    assert removed["result"]["message"] == "依頼内容を返した。"
    assert removed["result"]["info_cards"] == []


def check_beast_conditions():
    scenario = (Path(__file__).resolve().parents[1] / "clients" / "Scenario" / "検証用"
                / "戦闘と技能" / "WSN 召喚獣の条件" / "Summary.xml")
    choose = dict(command="choose", id=0)
    start = dict(command="start", path=str(scenario), member_levels=[8, 8])
    granted, changed, ready, _, fired, ended = engine_requests(
        start, choose, choose, dict(command="set_battle_action", member_slot=1, hand_index=0),
        dict(command="start_battle_round"), choose,
    )
    assert granted["result"]["message"] == "通常召喚と空の消滅条件を付与しました。", granted
    assert changed["result"]["message"] == "1人目が意識不明になりました。", changed
    assert ready["result"]["battle_round"] == 1, ready
    beasts = {card["name"] for card in ready["result"]["skill_members"][0]["beasts"]}
    assert beasts == {"付帯召喚", "空の消滅条件", "意識不明でも召喚"}, ready
    assert fired["result"]["message"] == "非常時に召喚獣が発動しました。", fired
    assert ended["result"]["message"] == "ラウンド終了。", ended


def check_item_loss(root):
    area = """<Area><Property><Id>7</Id><Name>入口</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
<Get type="Item" id="1" targets="Selected"/>
<Get type="Item" id="1" targets="Backpack" number="2"/>
<Get type="Item" id="2" targets="Backpack"/>
<Talk type="Message"><Text>何枚返しますか？</Text><Contents>
<ContentsLine>
<Lose type="Item" name="二枚" id="1" targets="Field" number="2"/>
<End complete="False"/>
</ContentsLine>
<ContentsLine>
<Lose type="Item" name="すべて" id="1" targets="Field" number="0"/>
<Lose type="Item" id="99" targets="Field" number="0"/>
<End complete="False"/>
</ContentsLine>
</Contents></Talk>
</ContentsLine></Contents></Event></Events></Area>"""
    path = root / "item-loss.wsn"
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", SUMMARY.replace('dataVersion="2"', 'dataVersion="3"'))
        archive.writestr("Area/01.xml", area)
        for item_id, description in ((1, "借りた鍵。"), (2, "別の鍵。")):
            archive.writestr(f"ItemCard/{item_id}.xml", f"""<ItemCard><Property>
<Id>{item_id}</Id><Name>鍵</Name><Description>{description}</Description>
<UseLimit>0</UseLimit></Property></ItemCard>""")

    for choice, expected in ((0, {"借りた鍵。": 1, "別の鍵。": 1}), (1, {"別の鍵。": 1})):
        save = root / f"item-loss-{choice}.json"
        opening, returned = engine_requests(
            dict(command="start", path=str(path), inn_path=str(save), member_levels=[1]),
            dict(command="choose", id=choice),
        )
        assert opening["result"]["message"] == "何枚返しますか？"
        assert returned["result"]["inn_saved"], returned
        inventory, = engine_requests(dict(command="inn_inventory", inn_path=str(save)))
        backpack = inventory["result"]["backpack"]
        assert {card["description"]: card["quantity"] for card in backpack} == expected
        assert json.loads(save.read_bytes())["party"]["members"][0].get("items", []) == []


def check_random_portrait(root):
    area = """<Area><Property><Id>7</Id><Name>港</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
<Talk type="Message" path="Material/??Random" centeringx="True"><Text>#I：何だろう。</Text></Talk>
<Talk type="Message" centeringy="true"><ImagePaths><ImagePath>Material/??Random</ImagePath></ImagePaths>
<Text>#I：そうか。</Text></Talk>
<Talk type="Dialog" targetm="Random" boundarycheck="True"><Dialogs>
<Dialog><Text>#I：了解。</Text></Dialog></Dialogs></Talk>
<Talk type="Message" path="Material/??Selected"><Text>選択中。</Text></Talk>
<Talk type="Message"><ImagePaths><ImagePath>Material/??Selected</ImagePath></ImagePaths>
<Text>再確認。</Text></Talk>
<Talk type="Message" centeringx="True" centeringy="True" boundarycheck="True"><Text>三つとも有効。</Text></Talk>
<Talk type="Message" centeringx="False" centeringy="" boundarycheck="false"><Text>明示的に無効。</Text></Talk>
<Talk type="Message"><Text>語り手なし。</Text></Talk>
</ContentsLine></Contents></Event></Events></Area>"""
    path = root / "random-portrait.wsn"
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", SUMMARY)
        archive.writestr("Area/01.xml", area)

    save = root / "random-portrait.json"
    names = ["レン", "ミラ"]
    save.write_text(json.dumps(dict(
        format="reiwa-cardwirth-inn", version=7, name="検証宿",
        party=dict(money=0, backpack=[], members=[dict(name=name, coupons={}) for name in names]),
        adventurers=[], last_adventurer_id=0,
    )), encoding="utf-8")
    start = dict(command="start", path=str(path), inn_path=str(save))
    choose = dict(command="choose", id=0)
    first, second, third, selected, retained, combined, off, plain = engine_requests(start, *([choose] * 7))
    for reply, line, flags in (
        (first, "何だろう。", (True, False, False)),
        (second, "そうか。", (False, True, False)),
        (third, "了解。", (False, False, True)),
    ):
        view = reply["result"]
        assert view["portrait"] == "" and "portrait_image" not in view
        assert view["spans"] == [dict(color="white", text=f'{names[view["speaker_slot"]]}：{line}')]
        assert view["message_layout"] == dict(zip(("centering_x", "centering_y", "boundary_check"), flags))
        assert view["choices"] == [dict(id=0, label="OK")]
    assert combined["result"]["message_layout"] == dict(centering_x=True, centering_y=True, boundary_check=True)
    assert "message_layout" not in off["result"] and "message_layout" not in plain["result"]
    assert selected["result"]["speaker_slot"] in range(len(names))
    assert retained["result"]["speaker_slot"] == selected["result"]["speaker_slot"]
    assert selected["result"]["portrait"] == retained["result"]["portrait"] == ""
    assert "speaker_slot" not in plain["result"]


def check_wsn_party_portrait_cells(root):
    path = root / "party-portrait-cells.wsn"

    def portrait(left, number=None, options="", layer=0):
        pc_number = f"<PCNumber>{number}</PCNumber>" if number is not None else ""
        return (f"<PCCell {options}>{pc_number}<Location left='{left}' top='10'/>"
                f"<Size width='74' height='94'/><Layer>{layer}</Layer></PCCell>")

    def color(left):
        return (f"<ColorCell><Location left='{left}' top='10'/>"
                "<Size width='74' height='94'/></ColorCell>")

    cells = "".join((
        color(0), portrait(1, 2), color(2),
        portrait(3, 1, 'expand="1" smoothing="False"'),
        portrait(4, 6, 'expand="True" smoothing="Default"'),
        portrait(5, 7), portrait(6),
        portrait(7, 3, 'smoothing="1"', layer=201),
    ))
    area = f"""<Area><Property><Id>7</Id></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
<Change type="BgImage"><BgImages>{cells}</BgImages></Change>
<Talk type="Message"><Text>PCCell の表示を確認</Text></Talk>
<Talk type="Message"><Text>表示を維持</Text></Talk>
</ContentsLine></Contents></Event></Events></Area>"""
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", SUMMARY.replace('dataVersion="2"', 'dataVersion="5"'))
        archive.writestr("Area/01.xml", area)

    arrival, continued = engine_requests(dict(command="start", path=str(path)),
                                         dict(command="choose", id=0))
    assert arrival["result"]["message"] == "PCCell の表示を確認", arrival
    assert continued["result"]["message"] == "表示を維持", continued
    layers = arrival["result"]["background_layers"]
    assert layers == continued["result"]["background_layers"]
    assert [layer["kind"] for layer in layers] == ["color", "party_portrait", "color"] + ["party_portrait"] * 5
    assert [layer["x"] for layer in layers] == list(range(8))
    portraits = [layer for layer in layers if layer["kind"] == "party_portrait"]
    assert [layer["member_slot"] for layer in portraits] == [1, 0, 5, None, None, 2]
    assert [layer["expand"] for layer in portraits] == [False, True, True, False, False, False]
    assert [layer.get("smoothing") for layer in portraits] == [None, False, None, None, None, True]
    assert [layer["foreground"] for layer in portraits] == [False] * 5 + [True]
    assert all(not {"image_path", "image_bytes"} & layer.keys() for layer in portraits)


def check_wsn_compatibility_commands(root):
    path = root / "compatibility-commands.wsn"
    area = """<Area><Property><Id>7</Id><Name>港</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
<Substitute type="Step" from="??SelectedPlayer" to="段階"/>
<Set type="Step" step="段階" value="1"/>
<Substitute type="Step" from="段階" to="予備"/>
<Get type="Skill" id="1" number="2" targets="Backpack"/>
<Change type="BgImage"><BgImages><PCCell><PCNumber>2</PCNumber>
<Location left="3" top="4"/><Size width="74" height="94"/><Layer>201</Layer>
</PCCell></BgImages></Change>
<Get type="CompleteStamp" scenario="以前の冒険"/>
<Branch type="CompleteStamp" scenario="以前の冒険"><Contents>
<Branch type="MultiRandom" name="○"><Contents>
<ContentsLine><Check type="Flag" flag="存在しない旗"/><Talk type="Message"><Text>不正候補。</Text></Talk></ContentsLine>
<Talk type="Message"><Text>終了印あり。$予備$</Text></Talk>
</Contents></Branch>
<Talk type="Message" name="×"><Text>終了印なし。</Text></Talk>
</Contents></Branch>
</ContentsLine></Contents></Event></Events>
<MenuCards><MenuCard><Property><Name>帰宿</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions>
<Contents><End complete="False"/></Contents></Event></Events></MenuCard></MenuCards></Area>"""
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", SUMMARY.replace("</Steps>",
            '<Step default="0"><Name>予備</Name><Value>未設定</Value><Value>代入済み</Value></Step></Steps>'))
        archive.writestr("Area/01.xml", area)
        archive.writestr("SkillCard/01.xml", '<SkillCard><Property><Id>1</Id><Name>荷物袋試験カード</Name>'
                         '<Target>None</Target><Level>1</Level><UseLimit max="1">1</UseLimit>'
                         '</Property></SkillCard>')
    reply, _, inventory = engine_requests(dict(command="start", path=str(path)),
                                          dict(command="choose", id=0), dict(command="adventure_inventory"))
    assert reply["result"]["message"] == "終了印あり。代入済み", reply
    assert json.dumps(inventory, ensure_ascii=False).count("荷物袋試験カード") == 2, inventory
    [portrait] = reply["result"]["background_layers"]
    assert portrait["kind"] == "party_portrait" and portrait["member_slot"] == 1
    assert portrait["foreground"] is True and (portrait["x"], portrait["y"]) == (3, 4)


def check_money_branch(root):
    area = """<Area><Property><Id>7</Id><Name>港</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
<Branch type="Money" value="500"><Contents>
<Talk type="Message" name="×"><Text>資金不足。</Text></Talk>
<ContentsLine><Lose type="Money" name="○" value="500"/>
<Talk type="Message"><Text>借りられた。</Text></Talk></ContentsLine>
</Contents></Branch></Contents></Event></Events></Area>"""
    path = root / "money-branch.wsn"
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", SUMMARY)
        archive.writestr("Area/01.xml", area)

    for money, remaining, expected in ((499, 499, "資金不足。"), (500, 0, "借りられた。")):
        reply, = engine_requests(dict(command="start", path=str(path), money=money))
        assert reply["result"]["message"] == expected
        assert reply["result"]["money"] == remaining


def check_item_branch(root):
    cases = (
        ("Field", 1, 2, False, "所持"),
        ("Field", 1, 3, False, "不足"),
        ("Field", 1, 3, True, "所持"),
        ("Field", 99, 0, True, "不足"),
        ("PartyAndBackpack", 1, 3, False, "所持"),
        ("Selected", 1, 1, False, "所持"),
        ("Random", 1, 2, False, "不足"),
    )
    for index, (scope, item, quantity, invert, expected) in enumerate(cases):
        area = f"""<Area><Property><Id>7</Id><Name>入口</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>
<Get type="Item" id="1" targets="Selected"/>
<Get type="Item" id="1" targets="Backpack" number="2"/>
<Get type="Item" id="2" targets="Backpack" number="3"/>
<Branch type="Item" id="{item}" targets="{scope}" number="{quantity}" invert="{invert}"><Contents>
<Talk type="Message" name="×"><Text>不足</Text></Talk>
<Talk type="Message" name="○"><Text>所持</Text></Talk>
</Contents></Branch></ContentsLine></Contents></Event></Events></Area>"""
        path = root / f"item-branch-{index}.wsn"
        with ZipFile(path, "w") as archive:
            archive.writestr("Summary.xml", SUMMARY.replace('dataVersion="2"', 'dataVersion="4"'))
            archive.writestr("Area/01.xml", area)
            for item_id, description in ((1, "古い鍵"), (2, "新品の鍵")):
                archive.writestr(f"ItemCard/{item_id}.xml", f"""<ItemCard><Property>
<Id>{item_id}</Id><Name>鍵</Name><Description>{description}</Description>
<UseLimit>0</UseLimit></Property></ItemCard>""")
        reply, = engine_requests(dict(command="start", path=str(path), member_levels=[1]))
        assert reply["result"]["message"] == expected, (scope, item, quantity, invert, reply)


def local_variables_fixture(path, policy, author="検証係", complete=True, kind="ItemCard"):
    def variables(initialize, value, flag, prefix):
        labels = "".join(f"<Value{i}>{prefix}{i}</Value{i}>" for i in range(10))
        return f"""<Flags><Flag default="{flag}" initialize="{initialize}"><Name>状態</Name>
<True>{prefix}真</True><False>{prefix}偽</False></Flag></Flags>
<Steps><Step default="{value}" initialize="{initialize}"><Name>段階</Name>{labels}</Step></Steps>
<Variants><Variant defaulttype="Number" defaultvalue="{value}" initialize="{initialize}"><Name>共通</Name></Variant>
<Variant defaulttype="Number" defaultvalue="0" initialize="{initialize}"><Name>型</Name></Variant>"""

    def assignments(value, flag, kind_value):
        return f"""<Set type="Variant" variant="共通" step="段階" flag="状態"><Expression>{value}</Expression></Set>
<Set type="Variant" step="段階" flag="状態"><Expression>{flag}</Expression></Set>
<Set type="Variant" variant="型"><Expression>{kind_value}</Expression></Set>"""

    def menu(label, action):
        return f"""<MenuCard><Property><Name>{label}</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>{action}</Contents></Event></Events>
</MenuCard>"""

    def choice(label, value, flag, kind_value):
        return (f'<ContentsLine><Start name="{label}"/>'
                + assignments(value, flag, kind_value) + '</ContentsLine>')

    title = "変数の検証"
    if kind == "SkillCard":
        grant = '<Get type="Skill" id="1" number="2" targets="Selected"/>'
    else:
        grant = '<Get type="Item" id="1" number="2" targets="Selected"/>'
    init = variables("None", 9, "True", "場面")
    summary = f"""<Summary dataVersion="4" wsnversion="4"><Property><Name>{title}</Name><Author>{author}</Author>
<StartAreaId>1</StartAreaId></Property>{init}
<Variant defaulttype="Number" defaultvalue="9" initialize="Complete"><Name>共有</Name></Variant>
<Variant defaulttype="Number" defaultvalue="0" initialize="None"><Name>入場</Name></Variant>
</Variants></Summary>"""
    report = '<Talk type="Message"><Text>@共通@ / $段階$ / %状態% / @型@ / @共有@ / @入場@</Text></Talk>'
    set_global = ('<ContentsLine><Start/>' + assignments(8, "False", "TRUE")
                  + '<Set type="Variant" variant="共有"><Expression>7</Expression></Set></ContentsLine>')
    area = f"""<Area><Property><Id>1</Id><Name>検証室</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
<Set type="Variant" variant="入場"><Expression>VAR("入場") + 1</Expression></Set>
</Contents></Event></Events><MenuCards>
{menu("カードを受け取る", grant)}{menu("場面の変数", report)}{menu("場面の変数を変える", set_global)}
{menu("帰宿", f'<End complete="{str(complete)}"/>')}
</MenuCards></Area>"""
    local = (variables(policy, 0, "False", "カード")
             + '<Variant defaulttype="String" defaultvalue="未参照" initialize="EventExit"><Name>参照した型</Name></Variant>'
             + "</Variants>")
    if policy == "Default":
        local = local.replace(' initialize="Default"', '')
    expression = 'VAR("共有") &gt; 0'
    check = f"""<ContentsLine><Start/>
<Set type="Variant" variant="参照した型"><Expression>VAR("型")</Expression></Set>
<Branch type="Variant"><Expression>{expression}</Expression><Contents>
<Talk type="Message" name="○"><Text>同じ作品 / @共通@ / $段階$ / %状態% / @参照した型@ / @共有@</Text>
<Contents>{choice("2にする", 2, "True", "&quot;文字列&quot;")}{choice("5にする", 5, "False", "TRUE")}</Contents>
</Talk>
<ContentsLine><Start name="×"/>
<Set type="Variant" variant="共有"><Expression>99</Expression></Set>
<Talk type="Message"><Text>別作品 / @共通@ / $段階$ / %状態% / @参照した型@ / @共有@</Text></Talk>
</ContentsLine>
</Contents></Branch></ContentsLine>"""
    card = f"""<{kind}><Property><Id>1</Id><Name>観測用カード</Name><Target>None</Target>
<Level>1</Level><UseLimit max="10">10</UseLimit></Property>{local}
<Events><Event><Contents>{check}</Contents></Event></Events></{kind}>"""
    with ZipFile(path, "w") as archive:
        archive.writestr("Summary.xml", summary)
        archive.writestr("Area/01.xml", area)
        archive.writestr(f"{kind}/01.xml", card)


def check_local_variables(root):
    click = lambda index: dict(command="click", id=index)
    choose = lambda index: dict(command="choose", id=index)
    use = lambda index: dict(command="use_item", member_slot=0, item_index=index)
    equip = dict(command="equip_item", member_slot=0, backpack_index=0)
    unequip = dict(command="unequip_item", member_slot=0, item_index=0)
    inventory = dict(command="adventure_inventory")
    initial = "同じ作品 / 0 / カード0 / カード偽 / 0 / "
    value_a = "同じ作品 / 2 / カード2 / カード真 / 文字列 / "
    value_b = "同じ作品 / 5 / カード5 / カード偽 / TRUE / "

    def results(*requests):
        replies = engine_requests(*requests)
        assert all("result" in reply for reply in replies), replies
        return [reply["result"] for reply in replies]

    for policy, complete in (("EventExit", True), ("Leave", True), ("Default", True), ("None", True), ("None", False)):
        path = root / f"local-{policy}-{complete}.wsn"
        inn_path = root / f"local-{policy}-{complete}.json"
        local_variables_fixture(path, policy, complete=complete)
        inn_path.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
            party=dict(money=0, backpack=[], members=[dict(name="試験者", coupons={})]))), encoding="utf-8")
        start = dict(command="start", path=str(path), inn_path=str(inn_path))
        resume = dict(command="resume", inn_path=str(inn_path))
        first = results(start, click(0), use(0), choose(0), use(1), choose(1), click(2),
                        unequip, dict(command="suspend"))
        assert first[0]["can_save"]
        assert first[2]["message"] == first[4]["message"] == initial + "9"
        assert first[-1]["phase"] == "suspended"
        second = results(resume, inventory, click(1), choose(0), equip, use(1), choose(0),
                         use(0), choose(1), unequip, click(3))
        assert second[2]["message"] == "8 / 場面8 / 場面偽 / TRUE / 7 / 1"
        assert second[1]["backpack"][0]["remaining_uses"] == 9
        expected_a, expected_b = (initial, initial) if policy == "EventExit" else (value_a, value_b)
        assert second[5]["message"] == expected_a + "7"
        assert second[7]["message"] == expected_b + "7"
        assert second[-1]["finished"] and second[-1]["inn_saved"]
        saved = json.loads(inn_path.read_text(encoding="utf-8"))
        assert ("変数の検証" in saved.get("completion_stamps", [])) == complete
        third = results(start, inventory, click(1), choose(0), equip, use(1), choose(0), use(0))
        fallback = "9" if complete else "7"
        assert third[2]["message"] == f"8 / 場面8 / 場面偽 / TRUE / {fallback} / 2"
        assert third[1]["backpack"][0]["remaining_uses"] == 8
        assert third[1]["pockets"][0][0]["remaining_uses"] == 8
        expected_a, expected_b = (value_a, value_b) if policy == "None" else (initial, initial)
        assert third[5]["message"] == expected_b + fallback
        assert third[7]["message"] == expected_a + fallback

        if policy == "None" and complete:
            foreign = root / "local-foreign.wsn"
            local_variables_fixture(foreign, "None", author="別の作者")
            other = results(dict(start, path=str(foreign)), use(0), choose(0), equip, use(1), choose(0), click(1))
            assert other[1]["message"] == "別作品 / 2 / カード2 / カード真 / 文字列 / @共有@"
            assert other[4]["message"] == "別作品 / 5 / カード5 / カード偽 / TRUE / @共有@"
            assert other[-1]["message"] == "9 / 場面9 / 場面真 / 0 / 9 / 1"

    old_inn = root / "local-old-inn.json"
    old_path = root / "local-old-inn.wsn"
    local_variables_fixture(old_path, "None")
    with ZipFile(old_path) as archive:
        xml = archive.read("ItemCard/01.xml").decode()
    old_card = dict(id=1, name="観測用カード", quantity=1, origin=str(old_path), wsn=dict(xml=xml, image=[]))
    old_inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn", version=7,
        party=dict(money=0, backpack=[], members=[dict(name="試験者", coupons={}, items=[old_card])]))),
        encoding="utf-8")
    _, old = results(dict(command="start", path=str(old_path), inn_path=str(old_inn)), use(0))
    assert old["message"] == initial + "9"

    skill_path = root / "local-skill.wsn"
    local_variables_fixture(skill_path, "None", kind="SkillCard")
    use_skill = dict(command="use_skill", member_slot=0, skill_index=0)
    skills = results(dict(start, path=str(skill_path)), click(0), use_skill, choose(0),
                     use_skill)
    assert skills[2]["message"].startswith(initial)
    assert skills[-1]["message"].startswith(value_a)


def check_local_beasts(root):
    path = root / "local-beasts.wsn"
    inn = root / "local-beasts.json"
    area = """<Area><Property><Id>7</Id><Name>訓練場</Name></Property><MenuCards>
<MenuCard><Property><Name>カードを受け取る</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
<Get type="Beast" id="1" targets="Selected" number="2"/>
</Contents></Event></Events></MenuCard>
<MenuCard><Property><Name>訓練</Name></Property>
<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>
<Start type="Battle" id="1"/>
</Contents></Event></Events></MenuCard></MenuCards></Area>"""
    battle = """<Battle><Property><Id>1</Id><Name>訓練</Name></Property>
<EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards>
<Events><Event><Ignitions><Number>6</Number></Ignitions><Contents><End complete="False"/>
</Contents></Event></Events></Battle>"""
    enemy = """<CastCard><Property><Id>1</Id><Name>番兵</Name><Level>1</Level>
<Life max="9999">9999</Life><Status><Bind duration="20"/></Status></Property></CastCard>"""
    beast = """<BeastCard><Property><Id>1</Id><Name>記録係</Name><Target>None</Target>
<UseLimit>3</UseLimit><Attachment>True</Attachment></Property>
<Variants><Variant defaulttype="Number" defaultvalue="0" initialize="None"><Name>回数</Name></Variant></Variants>
<Events><Event><Contents><Set type="Variant" variant="回数"><Expression>VAR("回数") + 1</Expression>
</Set></Contents></Event></Events></BeastCard>"""
    with ZipFile(path, "w") as archive:
        for name, data in (("Summary.xml", SUMMARY), ("Area/01.xml", area), ("Battle/01.xml", battle),
                           ("CastCard/01.xml", enemy), ("BeastCard/01.xml", beast)):
            archive.writestr(name, data)

    start = dict(command="start", path=str(path), inn_path=str(inn), member_levels=[8])
    battle_commands = [dict(command="click", id=1),
        dict(command="set_battle_action", member_slot=0, hand_index=0),
        dict(command="start_battle_round")]
    for run in (1, 2):
        if run == 1:
            replies = engine_requests(start, dict(command="click", id=0), dict(command="suspend"))
            assert replies[-1]["result"]["phase"] == "suspended", replies
            replies = engine_requests(dict(command="resume", inn_path=str(inn)), *battle_commands)
        else:
            replies = engine_requests(start, *battle_commands)
        assert replies[-1]["result"]["inn_saved"], replies
        cards = json.loads(inn.read_text(encoding="utf-8"))["party"]["members"][0]["wsn_attachments"]
        assert [card["wsn"]["variables"]["variants"]["回数"]["Number"] for card in cards] == [run, run]
        assert [card["remaining_uses"] for card in cards] == [3 - run, 3 - run]


def check_resource_index_switch(root):
    area = """<Area><Property><Id>7</Id></Property><Events>
<Event><Ignitions><Number>1</Number></Ignitions><Contents>
<Call type="Package" call="3"/>
</Contents></Event></Events></Area>"""
    package = """<Package><Property><Id>3</Id></Property><Events><Event><Contents>
<Talk type="Message"><Text>{message}</Text></Talk>
</Contents></Event></Events></Package>"""
    unpacked = root / "index-switch"
    files = {"Summary.xml": SUMMARY, "Area/A.xml": area}
    for name, xml in (*files.items(), ("Package/A.xml", package.format(message="展開版"))):
        target = unpacked / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(xml, encoding="utf-8")
    packed = root / "index-switch.wsn"
    with ZipFile(packed, "w") as archive:
        for name, xml in files.items():
            archive.writestr(name, xml)
        archive.writestr("Package/B.xml", package.format(message="圧縮版"))

    replies = engine_requests(*(
        dict(command="start", path=str(path))
        for path in (unpacked / "Summary.xml", packed, unpacked / "Summary.xml")
    ))
    assert [reply["result"]["message"] for reply in replies] == ["展開版", "圧縮版", "展開版"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixtures", type=Path, metavar="DIRECTORY", help="write a sample .wsn")
    parser.add_argument("--audio-fixture", type=Path, metavar="DIRECTORY", help="write the audio comparison scenario")
    parser.add_argument("--defense-fixture", type=Path, metavar="DIRECTORY", help="write the defense comparison scenario")
    parser.add_argument("--member-branch-fixture", type=Path, metavar="DIRECTORY",
                        help="write the selected member branch comparison scenario")
    options = parser.parse_args()
    if options.audio_fixture:
        print(write_audio_fixture(options.audio_fixture).resolve())
    elif options.defense_fixture:
        print(write_defense_fixture(options.defense_fixture).resolve())
    elif options.member_branch_fixture:
        print(write_member_branch_fixture(options.member_branch_fixture).resolve())
    elif options.fixtures:
        path = options.fixtures / "風待ちの塔.wsn"
        archive_fixture(path)
        print(path.resolve())
    else:
        with tempfile.TemporaryDirectory() as directory:
            check(Path(directory))
            check_resource_index_switch(Path(directory))
            check_cp932_archive(Path(directory))
            check_rated_selection(Path(directory))
            check_coupon_branches(Path(directory))
            check_keycode_branches(Path(directory))
            check_background_variables(Path(directory))
            check_dialogue_columns()
            check_dialogue_monospace()
            check_common_minimum()
            check_expression_compatibility(Path(directory))
            check_battle(Path(directory))
            check_event_execution_paths(Path(directory))
            check_round_and_defeat_settings(Path(directory))
            check_defense_stacking(Path(directory))
            check_member_branches(Path(directory))
            check_audio(Path(directory))
            check_effect_ignition(Path(directory))
            check_beast_grant(Path(directory))
            check_beast_conditions()
            check_menu_card_name(Path(directory))
            check_cast_grant(Path(directory))
            check_battle_skill_grant(Path(directory))
            check_info_cards(Path(directory))
            check_item_loss(Path(directory))
            check_item_branch(Path(directory))
            check_money_branch(Path(directory))
            check_local_variables(Path(directory))
            check_local_beasts(Path(directory))
            check_random_portrait(Path(directory))
            check_wsn_compatibility_commands(Path(directory))
            check_wsn_party_portrait_cells(Path(directory))
        print("WSN catalog, images, branches, dialogue, coupons, effects, battles, and inn save passed")
