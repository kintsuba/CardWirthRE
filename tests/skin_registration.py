"""Registration rules and system coupons using a minimal Py skin."""
from pathlib import Path
from tempfile import TemporaryDirectory
import json
import os
from engine_test_client import engine_requests
from wsn_common_functions import fixture

def run(root):
    skins = root / "skins"
    p = skins / "Example"
    p.mkdir(parents=True)
    (p / "Skin.xml").write_text(r"""<Skin dataVersion="11"><Property><Name>Example</Name><Type>Modern</Type><InitialCash>50</InitialCash></Property>
<Sexes><Sex><Name>無性</Name><Physical str="1"/><Mental cautious="0.5"/></Sex></Sexes>
<Periods><Period><Name>教師</Name><Coupons><Coupon value="2">熟練</Coupon></Coupons></Period></Periods>
<Natures><Nature levelMax="10"><Name>型</Name><Physical int="3"/></Nature></Natures>
<Makings><Making><Name>特徴</Name><Mental cautious="0.5"/></Making><Making><Name>逆</Name></Making><Making><Name>体力増加</Name><Physical vit="7" min="0.5"/></Making><Making><Name>逆体力</Name></Making></Makings>
<Races><Race><Name>吸血鬼</Name><Feature><Type undead="True" unholy="True"/><Resist ice="True"/></Feature>
<Ability><Physical dex="5" agl="5" int="8" str="6" vit="7" min="6"/><Mental cautious="0.5"/><Enhance defense="2" resist="1"/></Ability><Coupons><Coupon value="15">＠レベル上限</Coupon><Coupon value="0">吸血鬼</Coupon></Coupons></Race></Races>
<Messages><Message key="number_1_coupon">＿妖</Message></Messages><SystemCoupons><SystemCoupon>＠ＳExample</SystemCoupon><SystemCoupon regex="True">\A＠ＳVer\.[1-4]\Z</SystemCoupon></SystemCoupons></Skin>""",encoding="utf8")
    os.environ["CARDWIRTH_SKIN_ROOT"] = str(skins)
    inn = root / "inn.json"
    path=dict(inn_path=str(inn))
    def req(command,**fields):
        return engine_requests(dict(command=command,**fields))[0]
    s=req("inn_create",**path,name="宿",skin_id="Example",initial_shared_money=500)["result"]
    profile=dict(sex="無性", age="教師", aptitude="型", traits=["特徴"],race="吸血鬼",portrait=None)
    bad={**profile,"traits":["特徴","逆"]}
    assert "error" in req("inn_register_adventurer",**path,name="no",profile=bad,revision=s["revision"])
    a=req("inn_register_adventurer",**path,name="人物",profile=profile,revision=s["revision"])["result"]
    member=json.loads(inn.read_text(encoding="utf8"))["adventurers"][0]
    assert member["aptitudes"]["physical"]==[5,5,11,7,7,6],member
    assert member["aptitudes"]["mental"]==[0,0,0,1,0],member
    assert member["aptitudes"]["innate"]["flags"]==148,member
    assert member["coupons"]["＠レベル上限"]==15 and member["level"]==2,member
    assert member["coupons"]["＠Ｒ吸血鬼"]==0 and member["coupons"]["＿無性"]==0,member
    a=req("inn_register_adventurer",**path,name="HP",profile={**profile,"traits":["体力増加"]},revision=a["revision"])["result"]
    capped=json.loads(inn.read_text(encoding="utf8"))["adventurers"][1]
    life=capped["aptitudes"]["life"]
    # Raw vit14 / min6.5 at level2 yields trunc(36.25)=36; stats are
    # capped at vit13 and integer min6, giving ordinary base HP34.
    assert capped["level"]==2 and capped["aptitudes"]["physical"][4:]==[13,6],capped
    assert life["maximum"]==36 and life["level"]==2 and life["coefficient"]==36/34,life
    a=req("inn_enlist_adventurer",**path,adventurer_id=a["adventurers"][0]["id"],revision=a["revision"])
    assert a["result"]["money"]==50,a
    scenario=root/"test.wsn"
    fixture(scenario, '<Branch type="Coupon" coupon="＠ＳVer.3" targets="Selected"><Contents><Talk type="Message" name="○"><Text>yes</Text></Talk><Talk type="Message" name="×"><Text>no</Text></Talk></Contents></Branch>')
    reply=req("start",**path,path=str(scenario))
    assert reply["result"]["message"]=="yes",reply
    assert "＠ＳVer.3" not in member["coupons"]
    print("skin registration, race abilities, funds and regex coupon passed")

if __name__=="__main__":
    with TemporaryDirectory() as temp:
        run(Path(temp))
