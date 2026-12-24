"""Authored WSN world types constrain only explicitly selected skins."""
import os,tempfile,json
from pathlib import Path
from zipfile import ZipFile
from engine_test_client import engine_requests
from wsn_common_functions import fixture
def run(root):
    worlds=['MedievalFantasy','Modern','Oedo','School','Monsters','ScienceFiction']
    paths={}
    skins=root/'Skin';os.environ['CARDWIRTH_SKIN_ROOT']=str(skins)
    for world in worlds:
        skin=skins/world;skin.mkdir(parents=True)
        (skin/'Skin.xml').write_text(f'<Skin dataVersion="11"><Property><Name>{world}</Name><Type>{world}</Type></Property></Skin>',encoding='utf8')
        path=root/(world+'.wsn');fixture(path,'<End complete="False"/>')
        with ZipFile(path) as z: files={n:z.read(n) for n in z.namelist()}
        key=next(n for n in files if n.endswith('Summary.xml'))
        files[key]=files[key].replace(b'</Property>',f'<Type skinname="Example">{world}</Type></Property>'.encode(),1)
        with ZipFile(path,'w') as z:
            for n,data in files.items():z.writestr(n,data)
        paths[world]=path
    untyped=root/'untyped.wsn';fixture(untyped,'<End complete="False"/>')
    for world in worlds:
        inn=root/(world+'.json')
        def req(command,**kw):return engine_requests(dict(command=command,inn_path=str(inn),**kw))[0]
        s=req('inn_create',skin_id=world,name=world)['result']
        s=req('inn_add_member',name='Tester',revision=s['revision'])['result']
        listing=req('list',additional_paths=[str(p) for p in [*paths.values(),untyped]])['result']['scenarios']
        typed={row['skin_type']:row for row in listing if 'skin_type' in row}
        assert all(row['skin_type_matches']==(kind==world) and row['requirements_met']==(kind==world) for kind,row in typed.items()),typed
        assert typed[world]['skin_name']=='Example'
        assert next(row for row in listing if 'skin_type' not in row)['requirements_met']
        before=inn.read_bytes()
        mismatch=next(path for w,path in paths.items() if w!=world)
        assert 'error' in req('start',path=str(mismatch)) and inn.read_bytes()==before
        assert 'result' in req('start',path=str(paths[world]))
    # Legacy implicit inns retain old behavior for explicitly typed works.
    inn=root/'old.json'
    s=req('inn_create',name='old')['result'];req('inn_add_member',name='Tester',revision=s['revision'])
    assert 'result' in req('start',path=str(paths['Modern']))
    print('authored skin Type filtering, six worlds, unknown/untyped and implicit legacy passed')
if __name__=='__main__':
    with tempfile.TemporaryDirectory() as d: run(Path(d))
