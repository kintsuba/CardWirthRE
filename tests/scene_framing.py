"""Keep the authored scene frame stable across visibility changes and resume."""
from pathlib import Path
from tempfile import TemporaryDirectory
import json

from background_inheritance import BASE, PART, binary_cells
from coupon_roundtrip import CHOOSE, compact, next_message, next_node, next_text, write_summary, write_next_area
from dialogue import field, message, node, number
from script_wait import Client
from skill_roundtrip import next_menu

FLAG = "表示"
SECRET = "まだ表示しない札"


def binary_fixture(folder, fmt, *, positioned=True):
    is_next = fmt == "NEXT"
    version = 70000 if is_next else 40000
    write_summary(folder, version, "固定座標の枠")
    summary = folder / "Summary.wsm"
    if is_next:
        suffix = compact(1) + next_text(FLAG) + b"\0" + next_text("オン") + next_text("オフ") + bytes(2)
        summary.write_bytes(summary.read_bytes()[:-3] + suffix)
        def save(id, event, menus=()):
            write_next_area(folder, event, menus, area_id=id, auto_arrange=not positioned)
        def say(text, *children):
            return next_message(text, *children)
        action = next_node
        flag = lambda on, child: action(16, children=[child], payload=next_text(FLAG) + bytes([on]))
        wait = lambda child: action(10, children=[child], payload=compact(2))
        move = action(5, payload=compact(2))
        menu = next_menu(SECRET, say("Clicked"), 268, y=14, flag=FLAG, group="move")
        move_card = lambda child: next_node(77, children=[child], payload=next_text("move") + bytes([0, 1, 1]) + compact(40) + b"\0")
    else:
        summary.write_bytes(summary.read_bytes()[:-16] + number(1) + field(FLAG) + b"\0" + field("オン") + field("オフ") + bytes(12))
        def save(id, event, menus=()):
            area = (bytes(5) + field("入口" if id == 1 else "移動先") + number(version + id)
                    + number(1) * 2 + node(0, "Start", [event]) + number(1) * 2 + number(0)
                    + bytes([positioned]) + number(len(menus)) + b"".join(menus))
            (folder / f"Area{id}.wid").write_bytes(area + binary_cells([BASE], is_next=False))
        def say(text, *children):
            return message("", text, children)
        flag = lambda on, child: node(16, "", [child], field(FLAG) + bytes([on]))
        wait = lambda child: node(10, "", [child], number(1))
        move = node(5, "", [], number(2))
        click = number(1) + node(0, "Start", [say("Clicked")]) + number(1) * 2 + field("")
        menu = (bytes(1) + number(0) + field(SECRET) + number(0) + field("") + number(1)
                + click + field(FLAG) + number(100) + number(268) + number(14) + field(""))
        move_card = lambda child: child
    save(1, say("Before", flag(True, move_card(wait(say("Shown", flag(False, wait(say("Hidden", move)))))))), [menu])
    save(2, say("Decorative backdrop"))
    return summary


def wsn_fixture(folder):
    (folder / "Area").mkdir(parents=True)
    summary = folder / "Summary.xml"
    summary.write_text(f'''<Summary dataVersion="4"><Property><Name>Framing</Name><Author>Verifier</Author><StartAreaId>1</StartAreaId></Property><Flags><Flag default="False"><Name>{FLAG}</Name><True>Show</True><False>Hide</False></Flag></Flags></Summary>''', encoding="utf8")
    def talk(s): return f'<Talk type="Message"><Text>{s}</Text></Talk>'
    def flag(on): return f'<Set type="Flag" flag="{FLAG}" value="{str(on)}"/><Redisplay/><Wait value="1"/>'
    base = '<BgImage><ImagePath>Base.bmp</ImagePath><Location left="0" top="0"/><Size width="632" height="420"/></BgImage>'
    hidden = f'<BgImage><ImagePath>Secret.bmp</ImagePath><Flag>{FLAG}</Flag><Location left="20" top="50"/><Size width="80" height="80"/></BgImage>'
    def save(id, backgrounds, sequence, cards=""):
        (folder / "Area" / f"Area{id}.xml").write_text(f'''<Area><Property><Id>{id}</Id><Name>Scene</Name></Property><BgImages>{backgrounds}</BgImages><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine>{sequence}</ContentsLine></Contents></Event></Events>{cards}</Area>''', encoding="utf8")
    menu = f'<MenuCards spreadtype="Custom"><MenuCard><Property><Name>{SECRET}</Name><Flag>{FLAG}</Flag><Location left="268" top="14"/><Size scale="100%"/></Property></MenuCard></MenuCards>'
    save(1, base, talk("Before") + flag(True) + talk("Shown") + flag(False) + talk("Hidden") + '<Change type="Area" id="2"/>', menu)
    save(2, base, talk("Decorative backdrop") + '<Change type="Area" id="3"/>')
    save(3, base + hidden, talk("Hidden geometry") + flag(True) + talk("Shown geometry") + flag(False) + talk("Hidden again"))
    return summary


def verify(path, fmt, root, *, stable=True):
    inn = root / (fmt + '-inn.json')
    inn.write_text(json.dumps({'format':'reiwa-cardwirth-inn','version':7,'name':'Verifier',
        'party':{'members':[{'name':'Verifier','coupons':{},'level':3}],'money':0,'backpack':[]},
        'adventurers':[],'gossips':[],'completion_stamps':[],'last_adventurer_id':0}), encoding='utf8')
    args = dict(path=str(path), inn_path=str(inn), yield_waits=True, visual_playback=True)
    def same(v, phase=None):
        assert v['scene_frame_required'] == stable, (fmt, v)
        if phase: assert v['phase']==phase, v
        return v
    def after_wait(client, v):
        while v.get('phase') == 'wait':
            same(v, 'wait')
            v=client.result('ack_wait', wait_id=v['wait_id'])
        return v
    with Client() as c:
        opening=same(c.result('start', **args), 'message')
        assert opening['message']=='Before' and SECRET not in json.dumps(opening, ensure_ascii=False), opening
        assert opening['can_save']
        c.result('suspend')
    with Client() as c:
        resumed=same(c.result('resume', inn_path=str(inn), yield_waits=True, visual_playback=True), 'message')
        assert resumed['message']=='Before' and SECRET not in json.dumps(resumed, ensure_ascii=False), resumed
        wait=same(c.result(**CHOOSE), 'wait')
        assert [card['label'] for card in wait['scene_cards']] == [SECRET], wait
        events = wait.get('visual_events', [])
        if fmt == 'NEXT':
            assert any(e.get('kind') == 'menu_cards' and 'scene' in e for e in events), events
        for ev in events:
            if 'scene' in ev: assert ev['scene']['scene_frame_required'] == stable, ev
        shown=same(after_wait(c,wait),'message')
        assert shown['message']=='Shown'
        wait=same(c.result(**CHOOSE),'wait')
        assert not wait['scene_cards'], wait
        assert SECRET not in json.dumps(wait,ensure_ascii=False),wait
        hidden=same(after_wait(c,wait),'message')
        assert hidden['message']=='Hidden'
        plain=c.result(**CHOOSE)
        assert plain['message']=='Decorative backdrop' and not plain['scene_frame_required'],plain
        if fmt=='WSN':
            v=c.result(**CHOOSE)
            assert v['message']=='Hidden geometry' and v['scene_frame_required'],v
            assert all(x.get('image_path')!='Secret.bmp' for x in v['background_layers']),v
            v=c.result(**CHOOSE)
            assert v['scene_frame_required'] and any(x.get('image_path')=='Secret.bmp' for x in v['background_layers']),v
            v=after_wait(c,v); assert v['message']=='Shown geometry',v
            v=c.result(**CHOOSE); assert v['scene_frame_required'] and all(x.get('image_path')!='Secret.bmp' for x in v['background_layers']),v
            assert after_wait(c,v)['message']=='Hidden again'


if __name__=='__main__':
    with TemporaryDirectory() as tmp:
        root=Path(tmp)
        for fmt in ('Classic','NEXT'):
            verify(binary_fixture(root/fmt,fmt),fmt,root)
        verify(binary_fixture(root/'ClassicAuto','Classic',positioned=False),'ClassicAuto',root,stable=False)
        verify(wsn_fixture(root/'WSN'),'WSN',root)
    print('scene framing: ok')
