"""Renamed first-slot coupon is virtual, per skin, and checkpointed."""
from pathlib import Path
from tempfile import TemporaryDirectory
import json
import os
from engine_test_client import engine_requests
from wsn_common_functions import fixture, result
from wsn_expanded_coupon import chain, change

def coupon(name):
    return f'<Branch type="Coupon" coupon="{name}" targets="Selected"><Contents><Talk type="Message" name="○"><Text>yes</Text></Talk><Talk type="Message" name="×"><Text>no</Text></Talk></Contents></Branch>'

def run(root):
    skins=root/"skins"
    p=skins/"Alias"
    p.mkdir(parents=True)
    (p/"Skin.xml").write_text('<Skin dataVersion="11"><Property><Name>Alias</Name><Type>Modern</Type></Property><Messages><Message key="number_1_coupon">＿妖</Message><Message key="number_1_coupon_2">更に古い称号</Message></Messages></Skin>',encoding="utf8")
    base=root/"SkinBase"
    base.mkdir()
    (base/"Skin.xml").write_text('<Skin><Messages><Message key="number_1_coupon">＿１</Message><Message key="fallback">base</Message></Messages><Sounds><Sound key="click">base.wav</Sound></Sounds></Skin>',encoding="utf8")
    os.environ["CARDWIRTH_SKIN_ROOT"]=str(skins)
    definitions=engine_requests(dict(command="skin_list"))[0]["result"]["skins"]
    alias=next(d for d in definitions if d["id"]=="Alias")
    assert alias["messages"]["fallback"]=="base" and alias["messages"]["number_1_coupon"]=="＿妖" and alias["sounds"]["click"]=="base.wav",alias
    def make(name,skin=None):
        path=root/f"{name}.json"
        d=dict(format="reiwa-cardwirth-inn",version=13 if skin else 7,party=dict(money=0,backpack=[],members=[dict(name="A",coupons={"更に古い称号":0,"＿１":0})]))
        if skin:d["skin"]=dict(id="Alias",type="Modern")
        path.write_text(json.dumps(d,ensure_ascii=False),encoding="utf8")
        return path
    for title,expected,commands in [
        ("renamed","yes",[coupon("＿妖")]),
        ("old","yes",[coupon("＿１")]),
        ("secondary","no",[coupon("更に古い称号")]),
        ("lost","no",[change("Lose","＿妖"),coupon("＿妖")]),
        ("regained","yes",[change("Lose","＿妖"),change("Get","＿妖"),coupon("＿妖")]),
        ("old_lost","no",[change("Lose","＿１"),coupon("＿１")]),
    ]:
        scenario=root/f"{title}.wsn"
        fixture(scenario,chain(*commands))
        value,=result(dict(command="start",path=str(scenario),inn_path=str(make(title,True))))
        assert value["message"]==expected,(title,value)
    scenario=root/"suspend.wsn"
    fixture(scenario,chain(change("Lose","＿妖"),'<Talk type="Message"><Text>paused</Text></Talk>',coupon("＿妖")))
    inn=make("suspend",True)
    opened,suspended=result(dict(command="start",path=str(scenario),inn_path=str(inn)),dict(command="suspend"))
    assert opened["message"]=="paused",opened
    resumed,compared=result(dict(command="resume",inn_path=str(inn)),dict(command="choose",id=0))
    assert compared["message"]=="no",compared
    scenario=root/"default.wsn"
    fixture(scenario,coupon("＿妖"))
    value,=result(dict(command="start",path=str(scenario),inn_path=str(make("default"))))
    assert value["message"]=="no",value

if __name__=="__main__":
    with TemporaryDirectory() as tmp:run(Path(tmp))
    print("skin slot alias, old and secondary titles, mutation and resume passed")
