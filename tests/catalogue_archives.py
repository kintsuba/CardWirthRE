"""Multiple archived members use one cached original and can start/resume independently."""
import tempfile, pathlib, zipfile, hashlib
from scenario_catalog_scan import Engine
from scenario_import_7z import fixture
from archive_runtime import workout, inn

SUMMARY=lambda name:f'<Summary dataVersion="4"><Property><Name>{name}</Name><StartAreaId>1</StartAreaId></Property></Summary>'.encode()
AREA=lambda name:f'<Area><Property><Id>1</Id><Name>入り口</Name></Property><Events><Event><Ignitions><Number>1</Number></Ignitions><Contents><Talk type="Message"><Text>{name}</Text></Talk></Contents></Event></Events></Area>'.encode()

def test(base):
    root=base/'Scenario';root.mkdir();cache=base/'cache.sqlite3';save=base/'inn.json';inn(save)
    entries=[(p+'/'+f,b) for p,name in [('A','一つ目'),('B','二つ目')] for f,b in [('Summary.xml',SUMMARY(name)),('Area/1.xml',AREA(name)),('readme.txt',name.encode())]]
    sources=[]
    z=root/'bundle.zip'
    with zipfile.ZipFile(z,'w') as file:
        for name,body in entries:file.writestr(name,body)
    sources.append(z)
    for solid in [True,False]:
        path=root/f'solid-{solid}.7z';fixture(path,entries,solid=solid);sources.append(path)
    args=dict(directory=str(root),inn_path=str(save))
    with Engine(cache) as e:
        rows,delta=e.collect(e.req('scenario_scan_begin',**args));assert len(rows)==6 and delta['parsed']==3,(rows,delta)
        for path in sources:
            for member in ['A/Summary.xml','B/Summary.xml']:
                r=rows[(str(path),member)];assert r['archive_revision']==hashlib.sha256(path.read_bytes()).hexdigest() and r['requirements_met']
    with Engine(cache) as e:
        warm=e.req('scenario_scan_begin',**args);assert len(warm['scenarios'])==6
        rows,delta=e.collect(warm);assert delta['parsed']==0 and delta['reused']==3
        z.unlink();rows,delta=e.collect(e.req('scenario_scan_begin',**args));assert len(rows)==4 and all(key[0]!=str(z) for key in rows)
        p=sources[1];fixture(p,entries[:3],solid=True);rows,delta=e.collect(e.req('scenario_scan_begin',**args));assert len(rows)==3 and (str(p),'B/Summary.xml') not in rows
    for index,p in enumerate(sources[1:]):
        workout(p,'A/Summary.xml','一つ目',base/f'play-{index}.json','WSN')
    print('archive catalogue and direct 7z resume: PASS')
if __name__=='__main__':
    with tempfile.TemporaryDirectory() as t:test(pathlib.Path(t))
