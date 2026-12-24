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
    print("skin system package, area, variable persistence, same-key sharing, scenario isolation passed")

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp:run(Path(tmp))
