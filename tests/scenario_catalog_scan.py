"""Asynchronous catalogue: cache, current-party conditions, changes and cancellation."""
import json, os, pathlib, subprocess, tempfile, time, zipfile
from engine_test_client import ENGINE, encode_request
from scenario_catalog import summary

class Engine:
    def __init__(self, cache):
        env=dict(os.environ,CARDWIRTHRE_CATALOG_CACHE=str(cache))
        self.proc=subprocess.Popen([ENGINE],stdin=subprocess.PIPE,stdout=subprocess.PIPE,
                                   text=True,encoding='utf8',env=env)
    def __enter__(self): return self
    def __exit__(self,*_):
        self.proc.stdin.close(); self.proc.wait(timeout=15)
    def req(self,command,**fields):
        self.proc.stdin.write(encode_request(dict(command=command,**fields)));self.proc.stdin.flush()
        response=json.loads(self.proc.stdout.readline());assert 'result' in response,response
        return response['result']
    def collect(self,begin):
        key=lambda row:(row['path'],row.get('archive_member'))
        rows={key(r):r for r in begin['scenarios']}
        for _ in range(3000):
            delta=self.req('scenario_scan_poll',scan_id=begin['scan_id'])
            for r in delta['remove']:rows.pop(key(r),None)
            for r in delta['upsert']:rows[key(r)]=r
            if delta['complete']:return rows,delta
            time.sleep(.005)
        raise AssertionError('catalogue did not complete')

def test(base):
    root=base/'Scenario';root.mkdir();cache=base/'cache'/'catalog.sqlite3'
    def wsn(path,title,required='',image=False):
        picture='<ImagePath>poster.bmp</ImagePath>' if image else ''
        xml=f'<Summary dataVersion="4"><Property><Name>{title}</Name><Author>作者</Author><RequiredCoupons number="1">{required}</RequiredCoupons>{picture}<StartAreaId>1</StartAreaId></Property></Summary>'
        if path.suffix=='.wsn':
            with zipfile.ZipFile(path,'w') as z:z.writestr('Summary.xml',xml)
        else:
            path.parent.mkdir(parents=True,exist_ok=True);path.write_text(xml,encoding='utf8')
        return path
    a=wsn(root/'a'/'Summary.xml','条件付き','必要',image=True);b=wsn(root/'b.wsn','書庫');c=summary(root/'c','古典',40001,bytes(20))
    external=wsn(base/'external'/'Summary.xml','外部')
    def inn(name,coupons):
        p=base/(name+'.json');p.write_text(json.dumps(dict(format='reiwa-cardwirth-inn',version=7,name=name,party=dict(money=0,backpack=[],members=[dict(name='Member',level=1,coupons=coupons)]),gossips=[],completion_stamps=[],adventurers=[],last_adventurer_id=1),ensure_ascii=False),encoding='utf8');return p
    none=inn('なし',{});has=inn('あり',{'必要':0});args=dict(directory=str(root),additional_paths=[str(external)],inn_path=str(none))
    with Engine(cache) as e:
        hello=e.req('hello',client_capabilities=['scenario_catalog']);assert 'scenario_catalog' in hello['selected_capabilities']
        first=e.req('scenario_scan_begin',**args);assert first['scenarios']==[] and not first['complete']
        rows,delta=e.collect(first);assert len(rows)==4 and delta['parsed']==4,delta
        assert not rows[(str(a),None)]['requirements_met']; assert 'required_coupons' not in rows[(str(a),None)]
        old=e.req('list',**args);assert len(old['scenarios'])==4
    with Engine(cache) as e:
        args['inn_path']=str(has);warm=e.req('scenario_scan_begin',**args);assert len(warm['scenarios'])==4,warm
        assert next(r for r in warm['scenarios'] if r['path']==str(a))['requirements_met']
        rows,delta=e.collect(warm);assert delta['parsed']==0 and delta['reused']==4,delta
        # Artwork changes independently of Summary.xml.
        asset=a.parent/'poster.bmp';asset.write_bytes(b'BM'+bytes(32))
        rows,delta=e.collect(e.req('scenario_scan_begin',**args));assert delta['parsed']==1 and rows[(str(a),None)]['has_image'],(rows,delta)
        asset.unlink()
        rows,delta=e.collect(e.req('scenario_scan_begin',**args));assert delta['parsed']==1 and not rows[(str(a),None)]['has_image'],(rows,delta)
        # A new file, changed summary, removed source, external bookmark unchanged.
        wsn(a,'変更済み','必要');b.unlink();d=wsn(root/'d'/'Summary.xml','追加')
        rows,delta=e.collect(e.req('scenario_scan_begin',**args));assert len(rows)==4 and delta['parsed']==2 and delta['reused']==2,(rows,delta)
        assert rows[(str(a),None)]['title']=='変更済み' and (str(b),None) not in rows and (str(d),None) in rows
        # Force rescan of identical size and timestamps.
        m=a.stat();wsn(a,'更新済み','必要');assert a.stat().st_size==m.st_size;os.utime(a,ns=(m.st_atime_ns,m.st_mtime_ns))
        rows,delta=e.collect(e.req('scenario_scan_begin',changed_paths=[str(a)],**args));assert delta['parsed']==1 and rows[(str(a),None)]['title']=='更新済み'
        rows,delta=e.collect(e.req('scenario_scan_begin',force=True,**args));assert delta['parsed']==4
        begin=e.req('scenario_scan_begin',**args);assert e.req('scenario_scan_cancel',scan_id=begin['scan_id'])['cancelled']
        rows,delta=e.collect(e.req('scenario_scan_begin',**args));assert len(rows)==4 and delta['parsed']==0
    damaged=base/'damaged.sqlite3';damaged.write_bytes(b'not a database')
    with Engine(damaged) as e:
        rows,delta=e.collect(e.req('scenario_scan_begin',**args));assert len(rows)==4 and delta['parsed']==4
    with Engine(damaged) as e:
        rows,delta=e.collect(e.req('scenario_scan_begin',**args));assert delta['parsed']==0
    print('catalogue scan contract: PASS')
if __name__=='__main__':
    with tempfile.TemporaryDirectory() as temp:test(pathlib.Path(temp))
