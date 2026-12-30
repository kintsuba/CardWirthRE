"""Py skin genealogy: parent EP, gene rotation, special nature and atomic saves."""
import os,json,tempfile
from pathlib import Path
from engine_test_client import engine_requests

def run(root):
    skins=root/'Skin';skin=skins/'Gene';skin.mkdir(parents=True)
    (skin/'Skin.xml').write_text('''<Skin dataVersion="11"><Property><Name>Gene</Name><Type>Modern</Type></Property>
<Sexes><Sex father="True" mother="True"><Name>Both</Name></Sex><Sex father="False" mother="False"><Name>Neither</Name></Sex></Sexes>
<Periods><Period spendEP="10"><Name>Adult</Name></Period><Period spendEP="0"><Name>Child</Name></Period></Periods>
<Natures><Nature special="False" genePattern="1000000000"><Name>Basic</Name></Nature><Nature special="True" geneCount="0" genePattern="0000001111" levelMax="12"><Name>Ordinary</Name></Nature><Nature special="True" geneCount="10" genePattern="0000000000" levelMax="15"><Name>Legend</Name><Physical str="4"/></Nature></Natures>
<Messages><Message key="father_coupon">F:%s</Message><Message key="mother_coupon">M:%s</Message></Messages></Skin>''',encoding='utf8')
    os.environ['CARDWIRTH_SKIN_ROOT']=str(skins);inn=root/'inn.json'
    def parent(name,id,genes,ep=20,sex='Both'):
        return dict(name=name,level=2,coupons={'＿'+sex:0,'＿Adult':0,'＠ＥＰ':ep,'＠Ｇ'+genes:0},registration=dict(id=id),aptitudes=dict(physical=[6]*6,mental=[0]*5))
    data=dict(format='reiwa-cardwirth-inn',version=13,name='Inn',skin=dict(id='Gene',type='Modern'),party=dict(money=0,backpack=[]),last_adventurer_id=3,
        adventurers=[parent('First',1,'1111111111'),parent('Second',2,'0000000000'),parent('Blocked',3,'0000000000',sex='Neither')],
        album=[dict(name='Album',level=2,coupons={'＿Both':0,'＿Adult':0,'＠ＥＰ':5,'＠Ｇ1111111111':0})])
    inn.write_text(json.dumps(data),encoding='utf8')
    def req(command,**fields):return engine_requests(dict(command=command,inn_path=str(inn),**fields))[0]
    def read():return json.loads(inn.read_bytes())
    def get():return req('inn_get')['result']
    ref=lambda id:dict(kind='adventurer',id=id)
    album=dict(kind='album',index=0)
    profile=dict(sex='Both',age='Child',aptitude='Basic',traits=[])
    state=get();choices=state['skin']['parent_candidates'];assert len(choices['fathers'])==len(choices['mothers'])==3,choices
    assert next(p for p in choices['fathers'] if p['reference']==album)['cost']==5
    before=inn.read_bytes()
    assert 'error' in req('inn_register_adventurer',name='Bad',profile=profile,father=ref(3),mother=ref(2),revision=state['revision']) and before==inn.read_bytes()
    assert 'error' in req('inn_register_adventurer',name='Bad',profile={**profile,'aptitude':'Legend'},father=ref(1),mother=ref(2),revision=state['revision']) and before==inn.read_bytes()
    reply=req('inn_register_adventurer',name='Legend',profile=profile,father=ref(1),mother=ref(2),revision=state['revision']);assert 'result' in reply,reply
    assert reply['result']['adventurers'][-1]['description'].strip().startswith('Legend')
    saved=read();father,mother,_,child=saved['adventurers']
    assert child['coupons']['＠レベル上限']==15 and '＿Legend' in child['coupons'] and child['registration']['profile']['aptitude']=='Legend',child
    assert child['aptitudes']['physical'][3]==10 and child['coupons']['＠Ｇ0000000000']==0 and 'F:First' in child['coupons'] and 'M:Second' in child['coupons'],child
    assert father['coupons']['＠ＥＰ']==mother['coupons']['＠ＥＰ']==10 and father['coupons']['＠Ｇ1111111111']==mother['coupons']['＠Ｇ0000000000']==1
    # A parent eligible for both roles is charged only once. XOR zero selects the zero-count special nature.
    state=get();reply=req('inn_register_adventurer',name='Ordinary',profile=profile,father=ref(1),mother=ref(1),revision=state['revision']);assert 'result' in reply,reply
    saved=read();child=saved['adventurers'][-1];assert '＿Ordinary' in child['coupons'] and child['coupons']['＠Ｇ1000001111']==0,child
    assert saved['adventurers'][0]['coupons']['＠ＥＰ']==0 and saved['adventurers'][0]['coupons']['＠Ｇ1111111111']==2
    # Retired album parents cost half EP and retain a genealogy count.
    state=get();reply=req('inn_register_adventurer',name='AlbumChild',profile=profile,father=album,mother=ref(2),revision=state['revision']);assert 'result' in reply,reply
    saved=read();assert saved['album'][0]['coupons']['＠ＥＰ']==0 and saved['album'][0]['coupons']['＠Ｇ1111111111']==1 and 'F:Album' in saved['adventurers'][-1]['coupons']
    state=get();reply=req('inn_register_adventurer',name='Founder',profile=profile,revision=state['revision']);assert 'result' in reply,reply
    child=read()['adventurers'][-1];assert '＿Basic' in child['coupons'] and any(k.startswith('＠Ｇ1') for k in child['coupons']),child
    print('skin genealogy special types, parent eligibility, same parent, album EP, founder and atomic rejection passed')
if __name__=='__main__':
    with tempfile.TemporaryDirectory() as tmp:run(Path(tmp))
