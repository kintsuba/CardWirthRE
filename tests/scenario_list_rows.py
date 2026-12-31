"""Lightweight list contract, including warm delivery before validation and migration."""
from contextlib import closing
import pathlib
import sqlite3
import tempfile
import time
import zipfile
import statistics
from scenario_cache_pages import Engine, loose, packed, inn, person, xml
from scenario_catalog import summary
from skill_roundtrip import skill_wid


def project(definition):
    def row(r):
        return {k:r[k] for k in ('id','kind','name','level','cast_id') if k in r}
    return dict(cards=[row(r) for r in definition['cards']],
                people=[row(r) for r in definition['people']], partial=definition['partial'])


def skill(name,desc='',extra=''):
    return f'<SkillCard><Property><Id>1</Id><Name>{name}</Name><Level>3</Level><Description>{desc}</Description>{extra}</Property></SkillCard>'


def fixture(base,count):
    root=base/'Scenario';root.mkdir()
    for i in range(count):
        p=loose(root/f'work{i:05d}'/'Summary.xml',f'Work {i}',f'Person {i}')
        (p.parent/'SkillCard').mkdir()
        (p.parent/'SkillCard'/'1.xml').write_text(skill(f'Skill {i}','text '*40),encoding='utf8')
    zero=root/'empty'/'Summary.xml';zero.parent.mkdir();zero.write_text(xml('empty'),encoding='utf8')
    restricted=loose(root/'restricted'/'Summary.xml','Secret','Secret person','Need')
    classic=summary(root/'classic','Classic',40001,bytes(20))
    nxt=summary(root/'next','NEXT',70001,bytes(24))
    (nxt.parent/'Skill1.wid').write_bytes(skill_wid('NEXT','Key'))
    archive=packed(root/'bundle.zip',[('A/','A','Person A'),('B/','B','Person B')])
    shop=root/'shop.wsn'
    with zipfile.ZipFile(shop,'w',zipfile.ZIP_DEFLATED) as z:
        z.writestr('Summary.xml',xml('Shop'))
        for i in range(400):
            z.writestr(f'SkillCard/{i}.xml',skill(f'Shop skill {i}','Detailed lore '*400))
    return root, zero, restricted, archive


def test(base,count=8,loops=1):
    root,zero,restricted,archive=fixture(base,count)
    allowed=inn(base/'allowed.json',{'Need':0});denied=inn(base/'denied.json',{})
    args=dict(directory=str(root),inn_path=str(allowed),cache_kinds=['poster','list_rows'],priority_kind='list_rows')
    full_args=dict(args,cache_kinds=['poster','definitions'],priority_kind='definitions')
    cache=base/'list.sqlite3';old_cache=base/'old.sqlite3'
    with Engine(cache) as e:
        assert 'scenario_list_rows' in e.req('hello',client_capabilities=['scenario_cache_pages','scenario_list_rows'])['selected_capabilities']
        t=time.perf_counter();cold,end,_=e.collect(e.req('scenario_scan_begin',**args));cold_ms=(time.perf_counter()-t)*1000
        assert end['complete'] and not end['list_complete'] and end['list_parsed']>0 and end['detail_reads']==end['detail_parsed']==0,end
        assert project(cold[(str(zero),None)]['list_rows'])==dict(cards=[],people=[],partial=False)
        print(f'cold list {cold_ms:.0f}ms, {e.bytes} bytes, {len(cold)} works',flush=True)
    with Engine(old_cache) as e:
        t=time.perf_counter();full,end,_=e.collect(e.req('scenario_scan_begin',**full_args));full_ms=(time.perf_counter()-t)*1000
        assert cold.keys()==full.keys()
        for key,row in cold.items():
            assert row['version']==full[key]['version'] and project(row['list_rows'])==project(full[key]['definitions']),(key,row.get('errors'),full[key].get('errors'))
        print(f'cold detailed baseline {full_ms:.0f}ms, {e.bytes} bytes',flush=True)
    # The connection context commits the transaction but leaves the file open on Windows.
    with closing(sqlite3.connect(old_cache)) as db, db:
        db.execute('delete from root_scans')
    with Engine(old_cache) as e:
        t=time.perf_counter();migrated,end,_=e.collect(e.req('scenario_scan_begin',**args));migration_ms=(time.perf_counter()-t)*1000
        assert not end['list_complete'] and end['list_migrated']==len(cold) and end['list_parsed']==0,end
        assert {k:project(r['list_rows']) for k,r in cold.items()}=={k:project(r['list_rows']) for k,r in migrated.items()}
        print(f'legacy migration {migration_ms:.0f}ms, {e.bytes} bytes',flush=True)
    with Engine(cache,gate=15000) as e:
        posters,page,_=e.collect(e.req('scenario_scan_begin',**dict(args,cache_kinds=['poster'],priority_kind='poster',list_first=True)),until_snapshot=True)
        assert page['list_complete'] and page['list_missing']==0 and page['list_reads']==page['detail_reads']==0,page
        assert len(posters)==len(cold) and all('list_rows' not in r for r in posters.values())
        e.req('scenario_scan_cancel',scan_id=page['scan_id'])
    # Full saved delivery must finish without waiting for validation; cancel and repeat.
    samples=[];sizes=[]
    for i in range(loops):
        with Engine(cache if i else old_cache,gate=15000) as e:
            t=time.perf_counter();warm,page,_=e.collect(e.req('scenario_scan_begin',**args),until_snapshot=True);samples.append((time.perf_counter()-t)*1000);sizes.append(e.bytes)
            assert page['list_complete'] and page['list_done'] and page['list_missing']==0 and not page['complete'],page
            assert page['list_reads']==len(cold) and page['detail_reads']==page['detail_parsed']==page['list_parsed']==0,page
            assert warm.keys()==cold.keys() and page['list_works']==len(cold),page
            assert page['list_cards']==sum(len(r['list_rows']['cards']) for r in cold.values())
            assert page['list_people']==sum(len(r['list_rows']['people']) for r in cold.values())
            e.req('scenario_scan_cancel',scan_id=page['scan_id'])
    print(f'warm snapshot: median {statistics.median(samples):.1f}ms p95 {sorted(samples)[max(0,(95*len(samples)+99)//100-1)]:.1f}ms, bytes {statistics.median(sizes):.0f}',flush=True)
    with Engine(cache) as e:
        t=time.perf_counter();rows,end,_=e.collect(e.req('scenario_scan_begin',**args));elapsed=(time.perf_counter()-t)*1000
        assert end['list_parsed']==end['detail_reads']==end['detail_parsed']==end['indexed']==0,end
        print(f'unchanged validation {elapsed:.0f}ms',flush=True)
        rows,end,_=e.collect(e.req('scenario_scan_begin',**dict(args,inn_path=str(denied))))
        assert rows[(str(restricted),None)]['denied'] and 'list_rows' not in rows[(str(restricted),None)]
        assert end['list_works']==len(cold)-1,end
        target=(str(archive),'A/Summary.xml')
        rows,end,_=e.collect(e.req('scenario_scan_begin',additional_paths=[str(archive)],candidate_works=[dict(path=str(archive),archive_member=target[1])],cache_kinds=['definitions'],inn_path=str(allowed)))
        assert set(rows)=={target},rows.keys()
        p=root/'work00000'/'Summary.xml';old=cold[(str(p),None)]['version']
        (p.parent/'CastCard'/'1.xml').write_text(person('Changed'),encoding='utf8')
        mismatch=e.raw('scenario_card_definitions',path=str(p),scenario_version=old)
        assert mismatch.get('error_code')=='scenario.source_changed',mismatch
        rows,end,_=e.collect(e.req('scenario_scan_begin',**args))
        assert rows[(str(p),None)]['list_rows']['people'][0]['name']=='Changed' and end['list_parsed']==1,end
    broken=loose(base/'broken'/'Summary.xml','Broken','Still readable')
    (broken.parent/'SkillCard').mkdir()
    (broken.parent/'SkillCard'/'bad.xml').write_text(skill('Invalid','', '<SuccessRate>oops</SuccessRate>'),encoding='utf8')
    with Engine(base/'broken.sqlite3') as e:
        light,end,_=e.collect(e.req('scenario_scan_begin',additional_paths=[str(broken)],cache_kinds=['list_rows']))
        detail,_,_=e.collect(e.req('scenario_scan_begin',additional_paths=[str(broken)],cache_kinds=['definitions']))
        key=(str(broken),None)
        assert project(light[key]['list_rows'])==project(detail[key]['definitions'])
        assert light[key]['list_rows']['partial'] and end['unconfirmed']>0,end
    with Engine(base/'broken.sqlite3',gate=15000) as e:
        light,page,_=e.collect(e.req('scenario_scan_begin',additional_paths=[str(broken)],cache_kinds=['list_rows']),until_snapshot=True)
        assert not page['list_complete'] and page['list_missing']==1,page
        e.req('scenario_scan_cancel',scan_id=page['scan_id'])
    print('scenario list rows contract: PASS',flush=True)


if __name__=='__main__':
    import argparse
    p=argparse.ArgumentParser();p.add_argument('--count',type=int,default=8);p.add_argument('--loops',type=int,default=1);a=p.parse_args()
    with tempfile.TemporaryDirectory() as d:test(pathlib.Path(d),a.count,a.loops)
