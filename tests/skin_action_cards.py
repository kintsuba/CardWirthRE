"""Skin-owned action card data changes actual battle effects and survives checkpoint."""
import json,os,tempfile
from pathlib import Path
from zipfile import ZipFile
from wsn_flag_value import flags
from wsn_branch_battle import fixture,event
from engine_test_client import engine_requests

def card(id,name,copies,damage=None):
    motions="" if damage is None else f'<Motion element="All" damagetype="Fixed" type="Damage" value="{damage}"/>'
    events="" if damage is None else '<Event><Contents><Branch type="FlagValue" from="from" to="to"><Contents><Talk type="Message" name="×"><Text>使用時イベント</Text></Talk><Talk type="Message" name="○"><Text>FOREIGN LEAK</Text></Talk></Contents></Branch></Contents></Event>'
    return (f'<ActionCard><Property><Id>{id}</Id><Name>{name}</Name><Description>skin detail</Description><Level>0</Level>'
            '<Ability physical="Str" mental="Brave"/>'
            f'<Target>{"Enemy" if damage is not None else "None"}</Target><EffectType>Normal</EffectType><ResistType>Unfail</ResistType>'
            f'<SuccessRate>0</SuccessRate><UseLimit>{copies}</UseLimit><KeyCodes>皮膚キー</KeyCodes></Property>'
            f'<Motions>{motions}</Motions><Events>{events}</Events></ActionCard>')

def r(*cmd):
    out=engine_requests(*cmd)
    assert all("result" in x for x in out),out
    return [x["result"] for x in out]

def run(root):
    skins=root/"Skin"
    selected=skins/"Test"
    cards=selected/"Resource"/"Xml"/"ActionCard"
    cards.mkdir(parents=True)
    (selected/"Skin.xml").write_text('<Skin dataVersion="11"><Property><Name>Test</Name><Type>Modern</Type></Property></Skin>',encoding="utf8")
    for id in range(1,8):
        (cards/f"{id}.xml").write_text(card(id,"検証打撃" if id==1 else f"zero{id}",20 if id==1 else 0,7 if id==1 else None),encoding="utf8")
    os.environ["CARDWIRTH_SKIN_ROOT"]=str(skins)
    inn=root/"inn.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=13,skin=dict(id="Test",type="Modern"),
        party=dict(money=0,backpack=[],members=[dict(name="Test",coupons={},level=1)]))),encoding="utf8")
    scenario=root/"battle.wsn"
    fixture(scenario,battle=event("",5))
    with ZipFile(scenario) as source:
        entries={name:source.read(name) for name in source.namelist()}
    entries["Summary.xml"]=entries["Summary.xml"].replace(b"</Summary>",(flags({"from":"True","to":"True"})+"</Summary>").encode())
    with ZipFile(scenario,"w") as archive:
        for name,data in entries.items():archive.writestr(name,data)
    start=dict(command="start",path=str(scenario),inn_path=str(inn),numeric_display="debug")
    ready,=r(start)
    hand=ready["battle_hands"][0]
    assert [a["id"] for a in hand]==[0,1,1,1,1],hand
    assert hand[1]["name"]=="検証打撃" and hand[1]["skin_action"] and hand[1]["description"]=="skin detail",hand
    order=dict(command="set_battle_action",member_slot=0,hand_index=1,enemy_id=0)
    _,_,played,suspended=r(start,order,dict(command="start_battle_round"),dict(command="suspend"))
    assert played.get("message")=="使用時イベント",played
    assert suspended["phase"]=="suspended",suspended
    resumed,after=r(dict(command="resume",inn_path=str(inn)),dict(command="choose",id=0))
    assert resumed.get("message")=="使用時イベント",resumed
    # Battle actions record the applied damage in their round history.
    assert after["battle_actions"][0]["damage"] == 7, after["battle_actions"]
    assert "検証打撃" in json.dumps(after,ensure_ascii=False),after
    print("skin action distribution, metadata and event checkpoint passed")
if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp:run(Path(tmp))
