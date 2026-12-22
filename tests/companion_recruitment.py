"""Normal end recruits remaining companions, even without a completion stamp."""
from pathlib import Path
import json
import tempfile

from coupon_roundtrip import write_summary, write_classic_area, write_next_area, next_node
from dialogue import classic_cast, node, number
from engine_test_client import engine_requests
from next_combat_cards import cast
from wsn_scenario import ART


def wsn_fixture(folder, complete):
    for sub in ('Area', 'CastCard', 'Material', 'BeastCard'):
        (folder / sub).mkdir(parents=True, exist_ok=True)
    (folder / 'Summary.xml').write_text('<Summary dataVersion="5"><Property><Name>Recruit</Name><Author>Tester</Author><StartAreaId>1</StartAreaId></Property></Summary>', encoding='utf8')
    (folder/'Material/portrait.bmp').write_bytes(ART)
    (folder/'BeastCard/Beast1.xml').write_text('<BeastCard><Property><Id>1</Id><Name>Attached</Name><ImagePath>Material/portrait.bmp</ImagePath><UseLimit>0</UseLimit><Attachment>True</Attachment></Property><Motions/><Events/></BeastCard>', encoding='utf8')
    (folder/'CastCard/Cast1.xml').write_text('<CastCard dataVersion="5"><Property><Id>1</Id><Name>Recruit</Name><Level>2</Level><Life max="21">1</Life><ImagePath>Material/portrait.bmp</ImagePath><Description>Origin</Description><Coupons><Coupon value="2">TestTitle</Coupon><Coupon value="0">＿♀</Coupon><Coupon value="0">＿若者</Coupon><Coupon value="0">＿英明型</Coupon><Coupon value="0">：Temporary</Coupon></Coupons></Property><BeastCards><BeastCard><Property><Id>1</Id><LinkId>1</LinkId></Property></BeastCard></BeastCards></CastCard>', encoding='utf8')
    end = '<End type="BadEnd"/>' if complete is None else f'<End complete="{complete}"/>'
    (folder/'Area/Area1.xml').write_text(f'<Area><Property><Id>1</Id><Name>Start</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><ContentsLine><Get type="Cast" id="1"/><Get type="Cast" id="1"/><Talk type="Message"><Text>Recruit?</Text></Talk>{end}</ContentsLine></Contents></Event></Events></Area>', encoding='utf8')
    return folder/'Summary.xml'


def run(folder, fmt, complete):
    case=folder/f'{fmt}-{complete}'
    if fmt == 'WSN':
        summary = wsn_fixture(case,complete)
    else:
        write_summary(case,40000 if fmt == 'Classic' else 70000, 'Recruit')
        summary=case/'Summary.wsm'
        if fmt == 'Classic':
            (case/'Mate1.wid').write_bytes(classic_cast('Recruit',1))
            from dialogue import message
            end = node(3,'',[],bytes([complete]))
            join = node(26,'',[node(26,'',[message('', 'Recruit?', [end])],number(1))],number(1))
            write_classic_area(case,join)
        else:
            (case/'Mate1.wid').write_bytes(cast('Recruit',1,False))
            from coupon_roundtrip import next_message
            end=next_node(3,payload=bytes([complete]))
            join=next_node(26,children=[next_node(26,children=[next_message('Recruit?',end)],payload=b'\1')],payload=b'\1')
            write_next_area(case,join)
    inn = case/'inn.json'
    start=dict(command='start',path=str(summary),inn_path=str(inn),member_levels=[1],party_size=1)
    initial, result = engine_requests(start,dict(command='choose',id=0))
    assert 'error' not in initial, (fmt, complete, initial)
    assert initial['result']['companions'] == [dict(id=1,name='Recruit')], initial
    assert 'error' not in result, result
    if complete is None:
        assert not inn.exists() or not json.loads(inn.read_text(encoding='utf8')).get('adventurers'), result
        return
    assert result['result']['finished'] and result['result']['inn_saved'], result
    saved=json.loads(inn.read_text(encoding='utf8'))
    [recruit] = saved['adventurers']
    assert recruit['name']=='Recruit' and recruit['registration']['id']>0 and 'companions' not in saved, saved
    assert ('Recruit' if fmt=='WSN' else case.name) in saved.get('completion_stamps',[]) if complete else not saved.get('completion_stamps'), saved
    if fmt=='WSN':
        assert recruit['coupons']['TestTitle']==2 and '：Temporary' not in recruit['coupons']
        assert recruit['coupons']['＿♀']==0 and recruit['coupons']['＠レベル原点']==2
        assert recruit['aptitudes']['life']['maximum']==21 and recruit['source_profile']['portraits']==[list(ART)]
        assert recruit['wsn_attachments'][0]['name']=='Attached'
        assert recruit['wsn_attachments'][0]['wsn']['image'] == list(ART)
        # A recruited attachment must remain valid after the original asset disappears.
        (case/'Material/portrait.bmp').unlink()
    # Fresh process validates the persistent member and its card data.
    fresh=engine_requests(dict(command='inn_get',inn_path=str(inn)))[0]
    assert 'error' not in fresh, fresh
    assert [v['name'] for v in fresh['result']['adventurers']]==['Recruit'],fresh
    if fmt=='WSN':
        assert fresh['result']['adventurers'][0]['details']['aptitude']=='英明型',fresh


if __name__=='__main__':
    with tempfile.TemporaryDirectory() as tmp:
        for fmt in ('Classic','NEXT','WSN'):
            for complete in (False,True):run(Path(tmp),fmt,complete)
        run(Path(tmp),'WSN',None)
    print('Companion recruitment on normal endings and persistent inn reload passed.')
