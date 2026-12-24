"""Race level/EP coefficients persist and govern upward growth on scenario return."""
import json,os,tempfile
from pathlib import Path
from engine_test_client import engine_requests
from wsn_common_functions import fixture

def run(root):
    skins=root/'Skin';skin=skins/'Growth';skin.mkdir(parents=True)
    (skin/'Skin.xml').write_text('''<Skin dataVersion="11"><Property><Name>Growth</Name><Type>Modern</Type></Property>
<Sexes><Sex><Name>Sex</Name></Sex></Sexes><Periods><Period><Name>Age</Name></Period></Periods><Natures><Nature levelMax="10"><Name>Type</Name></Nature></Natures>
<Races><Race><Name>Race</Name><Ability><Physical dex="6" agl="6" int="6" str="6" vit="6" min="6"/></Ability><Coefficient level="2" ep="15"/></Race></Races></Skin>''',encoding='utf8')
    os.environ['CARDWIRTH_SKIN_ROOT']=str(skins);inn=root/'inn.json'
    def req(command,**kw):
        reply=engine_requests(dict(command=command,inn_path=str(inn),**kw))[0];assert 'result' in reply,reply;return reply['result']
    state=req('inn_create',name='Growth',skin_id='Growth')
    state=req('inn_register_adventurer',name='Growth',profile=dict(sex='Sex',age='Age',aptitude='Type',race='Race',traits=[]),revision=state['revision'])
    state=req('inn_enlist_adventurer',adventurer_id=state['adventurers'][0]['id'],revision=state['revision'])
    def saved():return json.loads(inn.read_bytes())['party']['members'][0]
    assert saved().get('level',1)==1 and saved()['aptitudes']['growth']==dict(level=2,ep=15),saved()
    scenario=root/'growth.wsn'
    def award(value):
        fixture(scenario,f'<ContentsLine><Get type="Coupon" targets="Party" coupon="Experience" value="{value}"/><Get type="Coupon" targets="Party" coupon="：ignored" value="9999"/><End complete="False"/></ContentsLine>')
        result=req('start',path=str(scenario));assert result['inn_saved'],result
    award(12);assert saved()['level']==3 and saved()['coupons']['＠ＥＰ']==30,saved()
    award(12);assert saved()['level']==3 and saved()['coupons']['＠ＥＰ']==30,saved()
    award(1);assert saved()['level']==3 and saved()['coupons']['＠ＥＰ']==30,saved()
    award(24);assert saved()['level']==4 and saved()['coupons']['＠ＥＰ']==45,saved()
    output=root/'py';view=req('inn_get');req('export_py_inn',destination_path=str(output),revision=view['revision'])
    import xml.etree.ElementTree as ET
    member=next((output/'Adventurer').glob('*.xml'))
    assert ET.parse(member).find('Property/Coefficient').attrib==dict(level='2',ep='15')
    print('skin growth: initial coefficients, multi-level increase, no duplicate/down awards, export passed')
    # A v11/12 inn with a growth field must upgrade before rewriting. Old
    # binaries reject v13 instead of silently discarding its coefficients.
    source=root/'py-implicit';source.mkdir()
    (source/'Environment.xml').write_text('<Environment dataVersion="1"><Property><Name>Implicit</Name><Cashbox>0</Cashbox><NowSelectingParty/></Property></Environment>',encoding='utf8')
    (source/'Adventurer').mkdir()
    (source/'Adventurer'/'a.xml').write_text('<Adventurer><Property><Name>Test</Name><Level>1</Level><Ability><Physical dex="6" agl="6" int="6" str="6" vit="6" min="6"/></Ability><Coefficient level="1.5" ep="20"/></Property></Adventurer>',encoding='utf8')
    old=root/'implicit.json'
    preview=engine_requests(dict(command="inspect_inn_import",source_path=str(source)))[0]["result"]
    reply=engine_requests(dict(command="import_inn",source_path=str(source),inn_path=str(old),revision=preview["revision"]))[0]
    assert "result" in reply,reply
    plain=json.loads(old.read_bytes())
    assert plain["version"]==13 and "skin" not in plain and plain["adventurers"][0]["aptitudes"]["growth"]==dict(level=1.5,ep=20),plain
    base=dict(plain); member=base.pop("adventurers")[0]
    for where in ("active","waiting"):
        candidate=root/(where+".json")
        payload=dict(base,version=11,party=dict(money=0,backpack=[]))
        if where=="active": payload["party"]["members"]=[member]
        else: payload["waiting_parties"]=[dict(money=0,backpack=[],members=[member])]
        candidate.write_text(json.dumps(payload),encoding="utf8")
        rev=engine_requests(dict(command="inn_get",inn_path=str(candidate)))[0]["result"]["revision"]
        duplicate=root/(where+"-copy.json")
        reply=engine_requests(dict(command="inn_duplicate",inn_path=str(candidate),destination=str(duplicate),name=where,revision=rev))[0]
        assert "result" in reply,reply
        assert json.loads(duplicate.read_bytes())["version"]==13

if __name__=='__main__':
    with tempfile.TemporaryDirectory() as tmp:run(Path(tmp))
