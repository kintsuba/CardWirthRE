"""Skin system area/package event execution, variables and explicit commit."""
import os,json,tempfile
from pathlib import Path
from engine_test_client import engine_requests
from wsn_common_functions import fixture,branch
from wsn_environment import event,menu

def run(root):
    skins=root/"Skin"
    for name,key in (("First","shared"),("Second","shared"),("Third","third")):
        directory=skins/name
        xml=directory/"Resource/Xml"
        for sub in ("Yado","Area","Package"):(xml/sub).mkdir(parents=True)
        (directory/"Skin.xml").write_text(f'<Skin dataVersion="11"><Property><Name>{name}</Name><Type>Modern</Type><VariablesKey>{key}</VariablesKey></Property><Flags><Flag default="False"><Name>F</Name><True>yes</True><False>no</False></Flag></Flags><Steps><Step default="0"><Name>S</Name><Value>zero</Value><Value>one</Value></Step></Steps><Variants><Variant defaulttype="String" defaultvalue="default"><Name>V</Name></Variant></Variants></Skin>',encoding="utf8")
        (xml/"Yado"/"1.xml").write_text('<System><Property><Id>1</Id><Name>Inn</Name></Property><MenuCards>'+menu("Settings",'<Call type="Package" call="1"/><Change type="Area" id="10001"/>')+'<MenuCard command="ShowDialog" arg="ALBUM"><Property><Name>Album</Name></Property></MenuCard>'+menu("Post",'<Post type="Event" command="StartScenario"/>')+menu("Invalid",'<Post type="Event" command="RunProgram" arg="bad"/>')+'</MenuCards></System>',encoding="utf8")
        (xml/"Package"/"1.xml").write_text('<Package><Property><Id>1</Id></Property><Events>'+event(1,'<Set type="Flag" flag="F" value="True"/><Set type="Step" step="S" value="1"/><Set type="Variant" variant="V"><Expression>"changed"</Expression></Set>')+'</Events></Package>',encoding="utf8")
        (xml/"Area"/"10001.xml").write_text('<Area><Property><Id>10001</Id><Name>Settings</Name></Property><Events>'+event(1,branch('VAR("V") = "changed"'))+'</Events><MenuCards>'+menu("Return",'<Change type="Area" id="1"/>')+'</MenuCards></Area>',encoding="utf8")
    os.environ["CARDWIRTH_SKIN_ROOT"]=str(skins)
    inn=root/"inn.json"
    inn.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=13,skin=dict(id="First",type="Modern"),party=dict(money=0,backpack=[],members=[dict(name="Test",coupons={},level=1)]))),encoding="utf8")
    def cmd(command,**v):return dict(command=command,**v)
    op=cmd("skin_system_open",inn_path=str(inn))
    close=cmd("skin_system_close")
    views=engine_requests(op,cmd("click",id=0),close,cmd("suspend"),cmd("choose",id=0),cmd("click",id=0),close)
    assert views[0]["result"]["skin_system"] and views[0]["result"]["phase"]=="area",views[0]
    assert views[1]["result"]["message"]=="yes",views[1]
    assert "error" in views[2] and "error" in views[3],views[2:4]
    assert views[-1]["result"]["inn_saved"],views[-1]
    saved=json.loads(inn.read_text(encoding="utf8"))["skin_variables_xml"]
    assert '<Flag value="True">F</Flag>' in saved and '<Step value="1">S</Step>' in saved and 'value="changed">V' in saved,saved
    def get():return engine_requests(cmd("inn_get",inn_path=str(inn)))[0]["result"]
    for name,expected in (("Second",True),("Third",False),("First",True)):
        v=get();changed=engine_requests(cmd("inn_set_skin",inn_path=str(inn),skin_id=name,revision=v["revision"]))[0]
        assert changed["result"]["skin"]["system_variables"]["values"]["flags"]["F"] is expected,changed
    # IWA edits the revisioned working copy, not the primary save, until commit.
    current=get();edit=dict(inn_path=str(inn),edit_id="aa"*16)
    original=inn.read_bytes()
    result=engine_requests(cmd("inn_edit_begin",revision=current["revision"],**edit),cmd("inn_set_skin",skin_id="Third",revision=current["revision"],**edit),cmd("skin_system_open",**edit),cmd("click",id=0),cmd("choose",id=0),close,cmd("inn_get",**edit))
    assert all("result" in x for x in result),result
    assert result[-1]["result"]["skin"]["system_variables"]["values"]["flags"]["F"] is True
    assert inn.read_bytes()==original
    discarded=engine_requests(cmd("inn_edit_discard",revision=result[-1]["result"]["revision"],**edit))[0]
    assert "result" in discarded,discarded
    # Both authored menu commands and Post/Event become fixed client requests;
    # the engine never calls a method named by arbitrary XML.
    for idx,expected in ((1,{"command":"ShowDialog","arg":"ALBUM"}),(2,{"command":"StartScenario","arg":""})):
        opened,action,blocked,closed=engine_requests(op,cmd("click",id=idx),cmd("click",id=0),close)
        assert action["result"]["skin_command"]==expected,action
        assert "error" in blocked and closed["result"]["inn_saved"],(blocked,closed)
    invalid=engine_requests(op,cmd("click",id=3),cmd("skin_system_cancel"))
    assert "error" in invalid[1] and invalid[2]["result"]["finished"],invalid
    # Normal WSN has its own same-named variables and cannot resolve system packages.
    scenario=root/"normal.wsn"
    fixture(scenario,branch('VAR("V") = "changed"'),'<Variants><Variant defaulttype="String" defaultvalue="normal"><Name>V</Name></Variant></Variants>')
    reply=engine_requests(cmd("start",path=str(scenario),inn_path=str(inn)))[0]
    assert reply["result"]["message"]=="no",reply
    fixture(scenario,'<Post type="Event" command="Exit"/>')
    reply=engine_requests(cmd("start",path=str(scenario),inn_path=str(inn)))[0]
    assert "skin_command" not in reply["result"],reply
    # Custom and trade areas have explicit background actions, and debug cards
    # are never visible in the ordinary system view.
    xml=skins/"First"/"Resource/Xml"
    (xml/"Yado"/"2.xml").write_text('<System><Property><Id>2</Id><Name>Party home</Name></Property><MenuCards><MenuCard command="ChangeToSpecialArea" arg="-1"><Property><Name>Trade</Name></Property></MenuCard></MenuCards></System>',encoding="utf8")
    (xml/"Yado"/"-1.xml").write_text('<System><Property><Id>-1</Id><Name>Trade</Name></Property><MenuCards><MenuCard debugOnly="True"><Property><Name>Debug</Name></Property></MenuCard><LargeMenuCard command="MoveCard" arg="STOREHOUSE"><Property><Name>Storage</Name></Property></LargeMenuCard></MenuCards></System>',encoding="utf8")
    (xml/"Area"/"10002.xml").write_text('<Area><Property><Id>10002</Id><Name>Custom</Name><BackgroundAction>ReturnSystemArea</BackgroundAction></Property></Area>',encoding="utf8")
    back=cmd("skin_background")
    opened,returned,cancelled=engine_requests(dict(op,area_id=10002),back,cmd("skin_system_cancel"))
    assert opened["result"]["skin_background"] and not opened["result"]["finished"],opened
    assert returned["result"]["system_area_id"]==2,returned
    opened,trade,returned,cancelled=engine_requests(dict(op,area_id=2),cmd("click",id=0),back,cmd("skin_system_cancel"))
    assert trade["result"]["system_area_id"]==-1,trade
    assert len(trade["result"]["cards"])==1 and trade["result"]["cards"][0]["large_menu"],trade
    assert returned["result"]["system_area_id"]==2,returned
    opened,trade,storage,closed=engine_requests(dict(op,area_id=2),cmd("click",id=0),cmd("click",id=0),close)
    assert storage["result"]["skin_command"]=={"command":"MoveCard","arg":"STOREHOUSE"},storage
    opened,blocked,cancelled=engine_requests(dict(op,area_id=10001),back,cmd("skin_system_cancel"))
    assert "skin_background" not in opened["result"] and "error" in blocked,(opened,blocked)
    for home,expected in ((1,{"command":"ShowDialog","arg":"RETURNTITLE"}),(2,{"command":"LoadParty","arg":""})):
        opened,acted,cancelled=engine_requests(dict(op,area_id=home),back,cmd("skin_system_cancel"))
        assert opened["result"]["skin_background"] and acted["result"]["skin_command"]==expected,(opened,acted)
    for area,action,expected in (
        (10003,'<BackgroundAction id="2">ChangeArea</BackgroundAction>',2),
        (10004,'<BackgroundAction id="1">CallPackage</BackgroundAction>',10004),
        (10005,'<BackgroundAction>ReturnTitle</BackgroundAction>',{"command":"ShowDialog","arg":"RETURNTITLE"}),
        (10006,'<BackgroundAction>Close</BackgroundAction>',{"command":"ShowDialog","arg":"CLOSE"}),
    ):
        (xml/"Area"/f"{area}.xml").write_text(f'<Area><Property><Id>{area}</Id><Name>Custom</Name>{action}</Property></Area>',encoding="utf8")
        opened,acted,cancelled=engine_requests(dict(op,area_id=area),back,cmd("skin_system_cancel"))
        assert opened["result"]["skin_background"],opened
        if isinstance(expected,dict):assert acted["result"]["skin_command"]==expected,acted
        else:assert acted["result"]["system_area_id"]==expected,acted
    # Departure scripts run before the scenario, but remain transactional until
    # normal adventure completion; cancelling never changes the inn file.
    departure=xml/"Yado"/"4.xml"
    def departure_event(contents):
        departure.write_text('<System><Property><Id>4</Id><Name>Departure</Name></Property><Events>'+event(1,contents)+'</Events></System>',encoding="utf8")
    departure_event('<Set type="Flag" flag="F" value="False"/><Talk type="Message"><Text>Departure</Text></Talk><Post type="Event" command="StartScenario"/>')
    fixture(scenario,'<ContentsLine><Talk type="Message"><Text>Scenario</Text></Talk><End complete="True"/></ContentsLine>')
    start=cmd("start",path=str(scenario),inn_path=str(inn))
    original=inn.read_bytes()
    opened,blocked,cancelled=engine_requests(start,cmd("suspend"),cmd("skin_system_cancel"))
    assert opened["result"]["skin_departure"] and opened["result"]["message"]=="Departure",opened
    assert opened["result"]["can_save"] is False and "error" in blocked,(opened,blocked)
    assert cancelled["result"]["finished"] and inn.read_bytes()==original
    opened,arrived,finished=engine_requests(start,cmd("choose",id=0),cmd("choose",id=0))
    assert arrived["result"]["message"]=="Scenario" and "skin_departure" not in arrived["result"],arrived
    assert finished["result"]["finished"],finished
    saved=json.loads(inn.read_text(encoding="utf8"))["skin_variables_xml"]
    assert '<Flag value="False">F</Flag>' in saved,saved
    departure_event('<Post type="Event" command="StartScenario"/>')
    assert engine_requests(start)[0]["result"]["message"]=="Scenario"
    departure_event('<Set type="Flag" flag="F" value="True"/>')
    original=inn.read_bytes()
    assert "error" in engine_requests(start)[0]
    assert inn.read_bytes()==original
    print("skin system package, area, variable persistence, same-key sharing, scenario isolation passed")

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp:run(Path(tmp))
