"""Suspend before, after, and between WSN effect targets; resume in fresh processes."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from engine_test_client import engine_requests
from inn_management import inn_requests

CHOOSE = dict(command="choose", id=0)
SUSPEND = dict(command="suspend")
NUMERIC = dict(command="numeric_snapshot")


def result(reply):
    assert "result" in reply, reply
    return reply["result"]


def send(*commands):
    return list(map(result, engine_requests(*(dict(numeric_display="debug", **command) for command in commands))))


def message(text):
    return f'<Talk type="Message"><Text>{text}</Text></Talk>'


def event(body, *, key="", number=""):
    return (f'<Event><Ignitions><Number>{number}</Number><KeyCodes>{key}</KeyCodes></Ignitions>'
            f'<Contents><ContentsLine>{body}</ContentsLine></Contents></Event>')


def money(value):
    return f'<Get type="Money" value="{value}"/>'


def coupon(name, targets="Party", holding=None):
    source = f' holdingcoupon="{holding}"' if holding else ""
    return f'<Get type="Coupon" targets="{targets}"{source} coupon="{name}" value="3"/>'


def effect(scope, key, damage, holding=None):
    source = f' holdingcoupon="{holding}"' if holding else ""
    return (f'<Effect targetm="{scope}"{source} effecttype="None" resisttype="Unfail" ignite="True">'
            f'<Motions><Motion type="Damage" damagetype="Fixed" value="{damage}"/></Motions>'
            f'<KeyCodes>{key}</KeyCodes></Effect>')


def fixture(root, *, battle=False, archive=False):
    root.mkdir()
    summary = '<Summary dataVersion="4"><Property><Name>効果中断確認</Name><Author>検証</Author><StartAreaId>1</StartAreaId></Property></Summary>'
    if not battle:
        # Package call and nested effect ensure the outer area event cursor and
        # the runtime effect stack both survive a fresh process.
        sequence = money(13) + message("開始") + '<Call type="Package" call="2"/>' + money(17) + coupon("呼出元") + message("呼出元") + '<End complete="True"/>'
        caller = money(19) + effect("Party", "outer", 3) + coupon("効果終了") + money(23) + message("外側の効果を再開")
        outer_pre = money(2) + coupon("適用前") + message("適用前")
        inner = effect("Party", "inner", 1)
        outer_post = money(5) + coupon("適用後") + message("適用後") + inner + coupon("内側終了")
        players = (event(outer_pre,key="outer") + event(outer_post,key="outer○")
                    + event(money(7)+message("内側の適用前"),key="inner")
                    + event(money(11)+message("内側の適用後"),key="inner○"))
        area_events = (event(sequence,number=1) + event(money(29)+message("効果全体の事前イベント"),key="outer")
                       + event(money(31)+message("内側の事前イベント"),key="inner"))
        files = {"Summary.xml":summary,
                 "Area/01.xml":f'<Area><Property><Id>1</Id><Name>確認</Name></Property><Events>{area_events}</Events><PlayerCardEvents><Events>{players}</Events></PlayerCardEvents></Area>',
                 "Package/02.xml":f'<Package><Property><Id>2</Id><Name>パッケージ</Name></Property><Events>{event(caller)}</Events></Package>'}
        expected = ["開始","効果全体の事前イベント",
                    *(["適用前","適用後","内側の事前イベント","内側の適用前","内側の適用後",
                       "内側の適用前","内側の適用後"]*2),
                    "外側の効果を再開","呼出元"]
        reward = 13+17+19+23+29+2*(2+5+31+2*(7+11))
    else:
        start_battle = message("開始")+money(13)+'<Start type="Battle" id="1"/>'
        area = f'<Area><Property><Id>1</Id><Name>確認</Name></Property><Events>{event(start_battle,number=1)}</Events></Area>'
        opening = (effect("CouponHolder","outer",4,"標的")
                   + money(17) + coupon("戦闘効果終了") + message("戦闘の続行") + '<End complete="True"/>')
        enemies = []
        for index, hp in [(1,12),(2,3)]:
            before = money(2)+message(f"敵{index}の適用前")
            after = money(5)+message(f"敵{index}の適用後")
            death = money(7)+message(f"敵{index}の死亡")
            enemies.append(f'<EnemyCard><Property><Id>{index}</Id><Location left="{index*150}" top="100"/></Property><Events>'
                           +event(before,key="outer")+event(after,key="outer○")+event(death,number=1)+'</Events></EnemyCard>')
        fight = (f'<Battle><Property><Id>1</Id><Name>確認戦闘</Name></Property><EnemyCards spreadtype="Custom">{"".join(enemies)}</EnemyCards>'
                 f'<Events>{event(opening,number=5)}{event(money(29)+message("効果全体の事前イベント"),key="outer")}</Events></Battle>')
        files = {"Summary.xml":summary,"Area/01.xml":area,"Battle/01.xml":fight}
        for index,hp in [(1,12),(2,3)]:
            files[f"CastCard/{index}.xml"] = f'<CastCard><Property><Id>{index}</Id><Name>標的{index}</Name><Level>1</Level><Life max="{hp}">{hp}</Life><Coupons><Coupon value="0">標的</Coupon></Coupons><Status><FaceUp duration="10"/><Bind duration="10"/></Status></Property></CastCard>'
        expected = ["開始","効果全体の事前イベント","敵1の適用前","敵1の適用後","敵2の適用前","敵2の死亡","戦闘の続行"]
        reward = 13+17+29+2+5+2+7
    if archive:
        path = root/"probe.wsn"
        with ZipFile(path,"w") as z:
            for name,xml in files.items():
                z.writestr(name,xml)
    else:
        for name,xml in files.items():
            path=root/name
            path.parent.mkdir(parents=True,exist_ok=True)
            path.write_text(xml,encoding="utf8")
        path=root/"Summary.xml"
    return path, expected, reward


def snapshot(view):
    def member(row):
        status = row.get("card_status", {})
        debug = row.get("debug_details", {})
        hp = status.get("hp", row.get("hp", debug.get("hp")))
        max_hp = status.get("max_hp", row.get("max_hp", debug.get("max_hp")))
        assert hp is not None and max_hp is not None, row
        return dict(hp=hp,max_hp=max_hp,injury=status.get("injury"),effects=status.get("status_effects"),
                    coupons=row.get("coupons"),active=row.get("active"),reversed=row.get("reversed"))
    return dict(members=[member(row) for row in view.get("members",[])],
                enemies=[member(row) for row in (view.get("battle") or {}).get("enemies",[])])


def boundary(view):
    return dict(message=view.get("message"), phase=view.get("phase"), choices=view.get("choices"),
                money=view.get("money"))


def make_inn(path):
    req=inn_requests(path)
    state=result(req("inn_create",name="検証宿",initial_shared_money=0))
    for name in ("一人目","二人目"):
        state=result(req("inn_add_member",revision=state["revision"],name=name,level=10))


def checkpoint_file(path):
    return json.loads(path.read_text(encoding="utf8"))


def assert_rejected_without_change(path):
    data=path.read_bytes()
    reply,=engine_requests(dict(command="resume",inn_path=str(path)))
    assert "error" in reply,reply
    assert path.read_bytes()==data


def test(root, *, battle, archive):
    scenario, expected, reward=fixture(root/"scenario",battle=battle,archive=archive)
    initial=root/"initial.json"
    make_inn(initial)
    reference=root/"reference.json"; reference.write_bytes(initial.read_bytes())
    resumed=root/"resumed.json"; resumed.write_bytes(initial.read_bytes())
    # The cached interaction view intentionally omits numeric debug fields.
    # Compare live numeric snapshots at every boundary, not the display cache.
    commands=[dict(command="start",path=str(scenario),inn_path=str(reference)),NUMERIC]
    for _ in expected[:-1]: commands.extend((CHOOSE,NUMERIC))
    replies=send(*commands,CHOOSE)
    baseline=replies[::2]
    numeric=replies[1::2]
    messages=[v["message"] for v in baseline if v.get("phase")=="message"]
    assert messages==expected,(messages,expected)
    assert baseline[-1]["finished"] and baseline[-1]["inn_saved"],baseline[-1]
    first, live, stopped=send(dict(command="start",path=str(scenario),inn_path=str(resumed)),NUMERIC,SUSPEND)
    assert stopped["phase"]=="suspended"
    assert boundary(first)==boundary(baseline[0])
    assert snapshot(live)==snapshot(numeric[0])
    if battle:
        after=next(i for i,value in enumerate(expected) if value=="敵1の適用後")
        dead=next(i for i,value in enumerate(expected) if value=="敵2の死亡")
        assert [e["hp"] for e in snapshot(numeric[after])["enemies"]]==[8,3]
        assert [e["hp"] for e in snapshot(numeric[dead])["enemies"]]==[8,0]
    else:
        before=snapshot(numeric[0])["members"]
        after=snapshot(numeric[-1])["members"]
        assert [a["hp"]-b["hp"] for a,b in zip(before,after)]==[5,5], (before,after)
    exercised=0
    corrupt_checked=False
    for i,text in enumerate(expected):
        saved=checkpoint_file(resumed)
        checkpoint=saved["next_checkpoint"]
        if checkpoint["version"]==5:
            exercised+=1
            if not corrupt_checked:
                original=resumed.read_bytes()
                preflight=result(inn_requests(resumed)("inn_preflight"))
                assert preflight["checkpoint"]["version"]==5 and preflight["compatible"],preflight
                # A v5 continuation cannot be mislabelled as a v2-v4 checkpoint.
                checkpoint["version"]=4
                resumed.write_text(json.dumps(saved,ensure_ascii=False),encoding="utf8")
                assert "error" in inn_requests(resumed)("inn_preflight")
                assert_rejected_without_change(resumed)
                resumed.write_bytes(original)
                source=scenario if archive else scenario.parent/"Area/01.xml"
                source_original=source.read_bytes()
                source.write_bytes(source_original+b" ")
                assert_rejected_without_change(resumed)
                source.write_bytes(source_original)
                # Validate malformed saved target IDs without applying effects.
                saved=checkpoint_file(resumed)
                saved["next_checkpoint"]["battle"]["effect_targets"]["pending"].append({"Party":255})
                resumed.write_text(json.dumps(saved,ensure_ascii=False),encoding="utf8")
                assert_rejected_without_change(resumed)
                resumed.write_bytes(original)
                # A valid fighter ID cannot be used to change the application phase.
                saved=checkpoint_file(resumed)
                frame=next(f for f in saved["next_checkpoint"]["battle"]["pending"]["frames"] if f.get("effect"))
                frame["effect"]["phase"]={"Apply": {"Enemy":0} if battle else {"Party":0}}
                resumed.write_text(json.dumps(saved,ensure_ascii=False),encoding="utf8")
                assert_rejected_without_change(resumed)
                resumed.write_bytes(original)
                if not battle:
                    saved=checkpoint_file(resumed)
                    saved["next_checkpoint"]["conversation"]["effect"]["next"]=999999
                    resumed.write_text(json.dumps(saved,ensure_ascii=False),encoding="utf8")
                    assert_rejected_without_change(resumed)
                    resumed.write_bytes(original)
                # Saving without leaving the interaction must also keep its state.
                restored, saved_view, live, stopped=send(dict(command="resume",inn_path=str(resumed)),
                    dict(command="save_adventure"),NUMERIC,SUSPEND)
                assert boundary(restored)==boundary(baseline[i])
                assert saved_view["adventure_saved"] and stopped["phase"]=="suspended"
                assert snapshot(live)==snapshot(numeric[i])
                corrupt_checked=True
        commands=[dict(command="resume",inn_path=str(resumed)),NUMERIC,CHOOSE]
        if i+1<len(expected): commands.extend((NUMERIC,SUSPEND))
        replies=send(*commands)
        restored=replies[0]
        assert restored["message"]==text and restored["can_save"],restored
        assert boundary(restored)==boundary(baseline[i]),(i,boundary(restored),boundary(baseline[i]))
        assert snapshot(replies[1])==snapshot(numeric[i]),(i,snapshot(replies[1]),snapshot(numeric[i]))
        assert boundary(replies[2])==boundary(baseline[i+1]),(i,boundary(replies[2]),boundary(baseline[i+1]))
        if len(replies)==5:
            assert snapshot(replies[3])==snapshot(numeric[i+1]),(i,snapshot(replies[3]),snapshot(numeric[i+1]))
            assert replies[4]["phase"]=="suspended",replies
        else: assert replies[2]["finished"] and replies[2]["inn_saved"],replies
    assert exercised>3 and corrupt_checked,exercised
    a,b=checkpoint_file(reference),checkpoint_file(resumed)
    for field in ("party","completion_stamps","shared_money"):
        assert a.get(field)==b.get(field),(field,a.get(field),b.get(field))
    assert b["party"]["money"]==reward,(b["party"]["money"],reward)
    names = ("戦闘効果終了",) if battle else ("適用前", "適用後", "内側終了", "効果終了", "呼出元")
    assert all(all(member["coupons"].get(name)==3 for name in names) for member in b["party"]["members"]), b
    assert b.get("next_checkpoint") is None,b
    print("battle" if battle else "area","archive" if archive else "directory",exercised,"effect pauses, reward",reward,flush=True)


if __name__=="__main__":
    with TemporaryDirectory() as tmp:
        for battle in (False,True):
            for archive in (False,True):
                root=Path(tmp)/f"{battle}-{archive}"
                root.mkdir()
                test(root,battle=battle,archive=archive)
