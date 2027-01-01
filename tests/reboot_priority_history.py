"""Regression: Py priorityacts retains executed heal targeting through late recruitment."""
import json,os,subprocess
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile
from reboot_auto_selection import item, result, ROUND
from wsn_card_move import event, line
from engine_test_client import engine_requests

CHOOSE=dict(command='choose',id=0)
SUSPEND=dict(command='suspend')

def fixture(path,cancel=False):
    opening=('<Get type="Item" id="1" targets="Party"/><Get type="Item" id="2" targets="Party"/>'
             '<Effect targetm="Party" effecttype="None" resisttype="Unfail"><Motions>'
             '<Motion type="Damage" element="All" damagetype="Fixed" value="15"/></Motions></Effect>'
             '<Start type="Battle" id="1"/>')
    cancel_motion='<Effect targetm="Party" effecttype="None" resisttype="Unfail"><Motions><Motion type="CancelAction" element="All"/></Motions></Effect>' if cancel else ''
    recruit='<ItemCard><Property><Id>2</Id><Name>Recruit</Name><Target>None</Target><EffectType>None</EffectType><ResistType>Unfail</ResistType><UseLimit max="5">5</UseLimit></Property>'+event(line('<Talk type="Message"><Text>Before join</Text></Talk>'+cancel_motion+'<Get type="Cast" id="2" startaction="Now"/><Talk type="Message"><Text>After join</Text></Talk>'))+'</ItemCard>'
    with ZipFile(path,'w') as z:
        z.writestr('Summary.xml','<Summary dataVersion="4" wsnversion="4"><Property><Name>Priority history</Name><Author>Test</Author><StartAreaId>1</StartAreaId></Property></Summary>')
        z.writestr('Area/01.xml','<Area><Property><Id>1</Id></Property>'+event(line(opening))+'</Area>')
        z.writestr('Battle/01.xml','<Battle><Property><Id>1</Id><Name>Battle</Name></Property><EnemyCards><EnemyCard><Property><Id>1</Id></Property></EnemyCard></EnemyCards></Battle>')
        z.writestr('CastCard/01.xml','<CastCard><Property><Id>1</Id><Name>Enemy</Name><Level>1</Level><Life max="999">999</Life><Status><Bind duration="50"/></Status></Property></CastCard>')
        z.writestr('CastCard/02.xml','<CastCard><Property><Id>2</Id><Name>Late healer</Name><Level>8</Level><Life max="100">100</Life><Ability><Physical dex="1" agl="1" int="1" str="1" vit="80" min="1"/><Mental aggressive="0" cheerful="0" brave="50" cautious="0" trickish="0"/></Ability></Property><ItemCards><ItemCard><Property><LinkId>1</LinkId></Property></ItemCard></ItemCards></CastCard>')
        z.writestr('ItemCard/01.xml',item(1,'Heal'))
        z.writestr('ItemCard/02.xml',recruit)

def run(root, healer_first,cancel=False):
    root.mkdir(); path=root/'test.wsn';fixture(path,cancel);inn=root/'inn.json'
    members=[dict(name=f'Hero{i}',level=3,coupons={},aptitudes=dict(physical=[1,80 if (i==0)==healer_first else 1,1,1,1,1],mental=[0,0,0,0,0])) for i in range(2)]
    inn.write_text(json.dumps(dict(format='reiwa-cardwirth-inn',version=8,name='Test',party=dict(money=0,members=members,backpack=[]))),encoding='utf8')
    plain=root/"plain.json";plain.write_bytes(inn.read_bytes())
    start=dict(command='start',path=str(path),inn_path=str(inn))
    ready,=result(start)
    manual=[dict(command='set_battle_action',member_slot=i,hand_index=next(n for n,c in enumerate(ready['battle_hands'][i]) if c['name']==name),**({'target_member_slot':0} if i==0 else {})) for i,name in enumerate(['Heal','Recruit'])]
    *_,paused,stop=result(start,*manual,ROUND,SUSPEND)
    assert paused['message']=='Before join' and stop['phase']=='suspended',paused
    saved=json.loads(inn.read_text(encoding='utf8'));cp=saved['next_checkpoint'];print('before',healer_first, cp['version'],flush=True)
    assert cp['version']==9,cp
    r=cp['battle']['battle']['round'];print('priority',r['priority_history'],'queue',r['queue'],flush=True)
    assert any(row['actor']=={'Party':0} and row['target']=={'Party':0} and row['kind']=='Heal' and not row['beast'] for row in r['priority_history']),r
    assert any(a['actor']=={'Party':0} for a in r['queue']) != healer_first,r
    # Downgrading must not silently discard a history needed by a late recruit.
    bad=json.loads(inn.read_text(encoding='utf8'));bad['next_checkpoint']['version']=7
    original=inn.read_bytes();inn.write_text(json.dumps(bad),encoding='utf8')
    assert 'error' in engine_requests(dict(command='resume',inn_path=str(inn)))[0]
    inn.write_bytes(original)
    if old:=os.getenv("CARDWIRTH_OLD_TEST_ENGINE"):
        r=subprocess.run([old],input=json.dumps(dict(version=1,command="resume",inn_path=str(inn)))+"\n",text=True,encoding="utf8",capture_output=True,check=True)
        assert "error" in json.loads(r.stdout) and inn.read_bytes()==original
    resume=dict(command='resume',inn_path=str(inn))
    restored,joined,stopped=result(resume,CHOOSE,SUSPEND)
    assert restored['message']=='Before join' and joined['message']=='After join' and stopped['phase']=='suspended',joined
    cp2=json.loads(inn.read_text(encoding='utf8'))['next_checkpoint'];r2=cp2['battle']['battle']['round']
    assert cp2['version']==9 and (any(row['actor']=={'Party':0} for row in r2['priority_history']) != cancel),r2
    late=[a for a in r2['queue'] if a['actor']=={'Companion':2}]
    print('late',late,flush=True)
    assert len(late)==1 and late[0]['card']['Item']['name']=='Heal' and (late[0]['target']=={'Party':1} if not cancel else late[0]['target'] in [{'Party':0},{'Party':1}]),late
    restored,done=result(resume,CHOOSE)
    assert restored['message']=='After join' and done['phase']=='battle' and done['battle_round']==2,done
    *_,continuous_before,continuous_after,continuous=result(dict(start,inn_path=str(plain)),*manual,ROUND,CHOOSE,CHOOSE)
    assert continuous_before['message']=='Before join' and continuous_after['message']=='After join'
    assert continuous['phase']==done['phase'] and continuous['battle_round']==done['battle_round']
    if not cancel:assert [m['hp'] for m in continuous['skill_members']]==[m['hp'] for m in done['skill_members']]
    else:assert not any(a['actor']=={'side':'party','id':0} and a['card']['name']=='Heal' for a in done['battle_actions'])
    print('PASS',healer_first,flush=True)

if __name__=='__main__':
    with TemporaryDirectory() as d:
        for first in (False,True):run(Path(d)/str(first),first)
        run(Path(d)/'cancel',False,True)
