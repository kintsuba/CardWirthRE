"""Age progression respects skin physical modifiers; final age retires atomically."""
import os,json,tempfile
from pathlib import Path
from engine_test_client import engine_requests
def run(root):
    skin=root/'Skin'/'Age';skin.mkdir(parents=True)
    (skin/'Skin.xml').write_text('''<Skin dataVersion="11"><Property><Name>Age</Name><Type>Modern</Type></Property>
<Periods><Period><Name>Young</Name><Physical dex="2" vit="2"/><Mental brave="2"/></Period><Period><Name>Old</Name><Physical dex="-2" vit="-2"/><Mental brave="-2"/><Coupons><Coupon value="5">No new coupon</Coupon></Coupons></Period></Periods>
<Races><Race><Name>Race</Name><Ability><Physical dex="4" agl="6" int="6" str="6" vit="5" min="6"/></Ability></Race></Races>
<Messages><Message key="lost_coupon_2">Rest</Message></Messages></Skin>''',encoding='utf8')
    os.environ['CARDWIRTH_SKIN_ROOT']=str(skin.parent)
    source=root/'py';(source/'Adventurer').mkdir(parents=True)
    (source/'Environment.xml').write_text('<Environment dataVersion="1"><Property><Name>Age</Name><Skin>Age</Skin><Type>Modern</Type><Cashbox>0</Cashbox><NowSelectingParty/></Property></Environment>',encoding='utf8')
    (source/'Adventurer'/'old.xml').write_text('''<Adventurer><Property><Name>Test</Name><Level>2</Level><Life max="48" coefficient="2">48</Life><Ability><Physical dex="8" agl="7" int="5" str="6" vit="6" min="6"/><Mental brave="2"/></Ability><Coupons><Coupon value="3">Before</Coupon><Coupon value="0">＿Young</Coupon><Coupon value="0">＠ＲRace</Coupon><Coupon value="12">＠ＥＰ</Coupon><Coupon value="1">After</Coupon></Coupons></Property>
<ItemCards><ItemCard><Property><Id>2</Id><Name>Medicine</Name><UseLimit max="3">2</UseLimit></Property></ItemCard></ItemCards>
<SkillCards><SkillCard><Property><Id>1</Id><Name>Skill</Name><Target>None</Target><Level>1</Level><UseLimit max="1">1</UseLimit></Property></SkillCard></SkillCards></Adventurer>''',encoding='utf8')
    inn=root/'inn.json'
    def req(command,**kw):return engine_requests(dict(command=command,inn_path=str(inn),**kw))[0]
    preview=req('inspect_inn_import',source_path=str(source))['result']
    state=req('import_inn',source_path=str(source),revision=preview['revision'])['result']
    state=req('inn_get')['result'];id=state['adventurers'][0]['id']
    assert state['adventurers'][0]['age_progression']==dict(current_age='Young',next_age='Old',retiring=False),state
    old=json.loads(inn.read_bytes())['adventurers'][0]
    grow=req('inn_grow_adventurer',adventurer_id=id,revision=state['revision'])
    assert 'result' in grow,grow
    state=grow['result'];member=json.loads(inn.read_bytes())['adventurers'][0]
    assert member['aptitudes']['physical']==[4,7,5,6,2,6],member
    assert member['aptitudes']['mental']==old['aptitudes']['mental'] and member['aptitudes']['life']['coefficient']==2,member
    assert member['aptitudes']['life']['maximum']==36,member
    assert member['coupon_order']==['Before','＿Old','＠ＲRace','＠ＥＰ','After'],member
    assert '＿Young' not in member['coupons'] and 'No new coupon' not in member['coupons']
    assert state['adventurers'][0]['age_progression']['retiring']
    before=inn.read_bytes()
    assert 'error' in req('inn_grow_adventurer',adventurer_id=id,revision=state['revision']) and inn.read_bytes()==before
    assert 'error' in req('inn_grow_adventurer',adventurer_id=id,revision='stale',confirm_retire=True) and inn.read_bytes()==before
    reply=req('inn_grow_adventurer',adventurer_id=id,revision=state['revision'],confirm_retire=True);assert 'result' in reply,reply
    saved=json.loads(inn.read_bytes())
    assert not saved.get('adventurers') and saved['album'][0]['coupons']['Rest']==0 and saved['album'][0]['coupons']['＠ＥＰ']==12,saved
    assert len(saved['storage'])==2,saved
    print('skin aging: physical, mental, life coefficient, coupon order, retirement confirmation, card preservation and album passed')
if __name__=='__main__':
    with tempfile.TemporaryDirectory() as tmp: run(Path(tmp))
