"""Reboot field-card consumption: actual JSON-line engine and saved checkpoints."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from card_battle_compatibility import classic_key_event
from coupon_roundtrip import write_summary, write_classic_area, write_next_area, next_node
from dialogue import field, node, number
from engine_test_client import engine_requests
from next_combat_cards import card as next_card, classic_combat_card, classic_event, classic_message, life_motion
from wsn_card_move import event, line, result
from wsn_scenario import ART

START = '<Start/>'
TALK = '<Talk type="Message"><Text>Matched</Text></Talk>'
CHOOSE = dict(command="choose", id=0)
USE = dict(command="use_item", member_slot=0, item_index=0)

def ignition(body, key="ProbeKey"):
    return ('<Event><Ignitions><KeyCodes>'+key+'</KeyCodes></Ignitions>'
            '<Contents>'+line(body)+'</Contents></Event>')

def fixture(path, *, target="Enemy", menu_event="", use_event="", area_event="", allrange=False, kind="Item"):
    summary = ('<Summary dataVersion="4" wsnversion="4"><Property><Name>Field probe</Name>'
               '<Author>Test</Author><StartAreaId>1</StartAreaId></Property><Flags>'
               '<Flag default="False"><Name>Hidden</Name><True>Y</True><False>N</False></Flag></Flags></Summary>')
    grant = f'<Get type="{kind}" id="1" targets="Party"/>'
    opening = event(line(grant))
    if area_event:
        opening = opening.replace('</Events>', ignition(area_event)+'</Events>')
    def menu(name, body, flag=""):
        return (f'<MenuCard><Property><Name>{name}</Name><Flag>{flag}</Flag></Property>'
                '<Events><Event><Ignitions><Number>1</Number></Ignitions><Contents>'
                '<Talk type="Message"><Text>Ordinary click</Text></Talk></Contents></Event>'
                +body+'</Events></MenuCard>')
    area = ('<Area><Property><Id>1</Id><Name>Field</Name></Property>'+opening
            +'<MenuCards>'+menu("Visible", menu_event)+menu("Hidden", ignition(TALK),"Hidden")+'</MenuCards></Area>')
    tag = kind+"Card"
    card = (f'<{tag}><Property><Id>1</Id><Name>Probe</Name><Level>1</Level>'
            f'<Target allrange="{str(allrange)}">{target}</Target>'
            '<EffectType>None</EffectType><ResistType>Unfail</ResistType>'
            '<UseLimit max="3">3</UseLimit><KeyCodes>ProbeKey</KeyCodes></Property>'
            '<Motions><Motion type="Heal" element="All" damagetype="Fixed" value="1"/></Motions>'
            +(event(line(use_event)) if use_event else '')+f'</{tag}>')
    with ZipFile(path,"w") as z:
        for name, xml in (("Summary.xml",summary),("Area/01.xml",area),(f"{tag}/01.xml",card)):
            z.writestr(name,xml)
        z.writestr("portrait.bmp",ART)

def classic_fixture(folder, match=True):
    write_summary(folder,40000,"Classic menu target")
    raw=classic_combat_card(3,"Probe",3,life_motion(0,1),keycode="ProbeKey")
    (folder/"Item1.wid").write_bytes(raw[:-24]+number(3)*2+bytes(16))
    menu=(b"\0"+number(0)+field("Door")+number(40000)+field("")+number(2)
          +classic_event(1,classic_message("Ordinary click"))
          +classic_key_event("ProbeKey" if match else "Wrong","Matched")
          +field("")+number(100)+number(100)+number(100)+field(""))
    write_classic_area(folder,node(27,"",[],number(1)*2+b"\0"),[menu])
    return folder/"Summary.wsm"

def uses(view,kind):
    return (view["members"][0]["items"][0] if kind=="Item" else view["skill_members"][0]["skills"][0])["remaining_uses"]

def use_request(kind):
    return USE if kind=="Item" else dict(command="use_skill",member_slot=0,skill_index=0)

def check(root, name, expected, *, commands=(), kind="Item", target="Enemy", spend=False, mode="WSN", **kwargs):
    path=root/(name+".wsn")
    if mode=="Classic":
        path=classic_fixture(root/name,**kwargs)
    else:
        fixture(path,kind=kind,target=target,**kwargs)
    start=dict(command="start",path=str(path),party_size=1,member_levels=[3],numeric_display="numeric")
    req={**use_request(kind), "spend_noeffect_card":spend}
    if target in ("Both","Enemy"):
        req["target_menu_id"]=0
    elif target=="Party":
        req["target_member_slot"]=0
    first,*rest=result(start,req,*commands)
    final=rest[-1]
    assert final["phase"]=="area",(name,rest)
    assert uses(final,kind)==uses(first,kind)-expected,(name,uses(first,kind),uses(final,kind),final)
    assert final["skill_members"][0]["hp"]==first["skill_members"][0]["hp"],(name,final)
    print(name,uses(first,kind),"->",uses(final,kind),flush=True)

def verify_checkpoint(root, mode, changed, *, pre=False, spend=False):
    folder=root/(mode+str(changed)+str(pre)+str(spend))
    folder.mkdir()
    inn=folder/"inn.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=7,name="Test",
        party=dict(money=0,backpack=[],members=[dict(name="Test",level=3,coupons={})]))),encoding="utf8")
    if mode=="Classic":
        path=classic_fixture(folder/"classic",match=True)
    else:
        path=folder/"probe.wsn"
        # A member-selection branch alone does not count as a change. The other cases
        # yield a dialogue in the card event or in the menu event.
        body=TALK if changed else '<Branch type="Select" method="Manual" targetall="True"><Contents><Start name="○"/><Start name="×"/></Contents></Branch>'
        fixture(path,menu_event=ignition(body) if not pre else "",use_event=body if pre else "")
    start=dict(command="start",path=str(path),inn_path=str(inn),yield_waits=True)
    initial,paused,saved=result(start,{**USE,"target_menu_id":0,"spend_noeffect_card":spend},dict(command="suspend"))
    assert saved["phase"]=="suspended",(mode,paused,saved)
    checkpoint=json.loads(inn.read_text(encoding="utf8"))["next_checkpoint"]
    assert checkpoint["version"]==8,checkpoint
    activation=checkpoint["battle"]["activation"]
    assert activation.get("noeffect_changed")==(None if spend else changed) and activation.get("menu_checked",False)== (not pre),(mode,activation)
    continuation=CHOOSE
    # Invalid demotion cannot silently discard the new consumption policy.
    current=inn.read_bytes()
    bad=json.loads(current);bad["next_checkpoint"]["version"]=2
    inn.write_text(json.dumps(bad),encoding="utf8")
    denied=engine_requests(dict(command="resume",inn_path=str(inn)))[0]
    assert "error" in denied,denied
    inn.write_bytes(current)
    restored,final=result(dict(command="resume",inn_path=str(inn)),continuation)
    assert restored["phase"]==paused["phase"] and final["phase"]=="area",(restored,final)
    assert uses(final,"Item")==uses(initial,"Item")-int(spend or changed),(initial,final)
    print(mode,"resumed",changed,"pre",pre,flush=True)

def verify(root):
    check(root,"menu-miss",0)
    check(root,"menu-miss-default",1,spend=True)
    check(root,"match-start-only",0,menu_event=ignition(START))
    check(root,"match-wait-only",0,menu_event=ignition('<Wait value="1"/>'))
    check(root,"match-no-change-flag",1,menu_event=ignition('<Set type="Flag" flag="Hidden" value="False"/>'))
    check(root,"match-message",1,menu_event=ignition(TALK),commands=(CHOOSE,))
    check(root,"match-name",1,menu_event=ignition(TALK,"Probe"),commands=(CHOOSE,))
    check(root,"no-match-message",0,menu_event=ignition(TALK,"Wrong"))
    check(root,"global-message",1,area_event=TALK,commands=(CHOOSE,))
    check(root,"card-event-message",1,use_event=TALK,commands=(CHOOSE,))
    check(root,"skill-menu-miss",0,kind="Skill")
    check(root,"allrange-both-menu-single",1,target="Both",allrange=True,menu_event=ignition(TALK),commands=(CHOOSE,))
    check(root,"target-none",1,target="None")
    check(root,"target-full-hp",1,target="User")
    check(root,"target-party-full-hp",1,target="Party")
    check(root,"break-spend",1,use_event='<Effect type="Break" consumecard="True"/>')
    check(root,"break-no-spend",0,use_event='<Effect type="Break" consumecard="False"/>')
    check(root,"classic-miss",0,mode="Classic",match=False)
    check(root,"classic-match",1,mode="Classic",commands=(CHOOSE,))
    for mode,changed,pre in (("WSN",True,False),("WSN",False,False),("WSN",False,True),("WSN",True,True),("Classic",True,False)):
        verify_checkpoint(root,mode,changed,pre=pre)
    verify_checkpoint(root,"WSN",False,spend=True)
    # NEXT retains its previous field consumption rule.
    nxt=root/"NEXT"
    write_summary(nxt,70000,"NEXT field probe")
    (nxt/"Item1.wid").write_bytes(next_card(nxt,3,1,"Probe",1,life_motion(0,1),uses=3))
    write_next_area(nxt,next_node(27,payload=b"\1\1\0"))
    before, denied, after=engine_requests(dict(command="start",path=str(nxt/"Summary.wsm"),party_size=1,member_levels=[3]),
        {**USE,"target_menu_id":0},{**USE,"spend_noeffect_card":False})
    assert "error" in denied and uses(after["result"],"Item")==uses(before["result"],"Item")-1,(before,denied,after)
    # Menu/area events use the host's resources, even when an owned card has
    # its own material scope. Added characters precede the menu target.
    path=root/"material.wsn"
    fixture(path,menu_event=ignition('<Talk type="Message" path="portrait.bmp"><Text>Matched</Text></Talk>'),
            use_event='<Get type="Coupon" targets="Party" coupon="＠効果対象"/>')
    start=dict(command="start",path=str(path),party_size=1,member_levels=[3])
    initial, message, final=result(start,{**USE,"target_menu_id":0,"spend_noeffect_card":False},CHOOSE)
    assert bytes(message["portrait_image"])==ART,message
    assert [entry["target"]["side"] for entry in final["item_used"]["targets"]]==["party","menu"],final
    assert uses(final,"Item")==uses(initial,"Item")-1,final
    path=root/"invalid.wsn";fixture(path)
    start=dict(command="start",path=str(path),party_size=1,member_levels=[3])
    res=engine_requests(start,{**USE,"target_menu_id":1},{**USE,"target_menu_id":999},
        {**USE,"target_menu_id":0,"target_member_slot":0},{**USE,"target_menu_id":0,"spend_noeffect_card":"false"},
        {**USE,"target_menu_id":0,"spend_noeffect_card":False},dict(command="click",id=0))
    assert all("error" in r for r in res[1:5]),res
    assert uses(res[0]["result"],"Item")==uses(res[5]["result"],"Item") and res[6]["result"]["message"]=="Ordinary click",res

if __name__=="__main__":
    with TemporaryDirectory() as tmp:
        verify(Path(tmp))
