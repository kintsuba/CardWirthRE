"""Benchmark catalogue first result and completion on generated loose/packed/mixed works."""
import argparse, json, os, pathlib, subprocess, sys, time, zipfile, math
ROOT=pathlib.Path(__file__).resolve().parents[1];sys.path.insert(0,str(ROOT/'tests'))
from scenario_import_7z import fixture as sevenz_fixture

def summary(i):
    return f'<Summary dataVersion="4"><Property><Name>検証{i:05d}</Name><Author>作者{i%31}</Author><Description>合成作品。</Description><Level min="1" max="8"/><StartAreaId>1</StartAreaId></Property></Summary>'.encode()

def make(root,count,mixed):
    root.mkdir(parents=True)
    i=0; sources=0; kinds={}
    while i<count:
        directory=root/f'分類{i//250:02d}';directory.mkdir(exist_ok=True)
        if mixed and i%100==0 and count-i>=2:
            kind='7z';path=directory/f'{i}.7z';sevenz_fixture(path,[('A/Summary.xml',summary(i)),('B/Summary.xml',summary(i+1))]);i+=2
        elif mixed and i%10==2 and count-i>=2:
            kind='zip';path=directory/f'{i}.zip'
            with zipfile.ZipFile(path,'w',zipfile.ZIP_DEFLATED) as z:
                z.writestr('A/Summary.xml',summary(i));z.writestr('B/Summary.xml',summary(i+1))
            i+=2
        elif i%5==0:
            kind='wsn';path=directory/f'{i}.wsn'
            with zipfile.ZipFile(path,'w',zipfile.ZIP_DEFLATED) as z:z.writestr('Summary.xml',summary(i))
            i+=1
        else:
            kind='loose';path=directory/f'{i}'/'Summary.xml';path.parent.mkdir();path.write_bytes(summary(i));i+=1
        kinds[kind]=kinds.get(kind,0)+1;sources+=1
    return sources,kinds

def peak(proc):
    if os.name!='nt':return None
    import ctypes as c
    from ctypes import wintypes as w
    class Counters(c.Structure):
        _fields_=[('cb',w.DWORD),('PageFaultCount',w.DWORD)]+[(key,c.c_size_t) for key in ['PeakWorkingSetSize','WorkingSetSize','QuotaPeakPagedPoolUsage','QuotaPagedPoolUsage','QuotaPeakNonPagedPoolUsage','QuotaNonPagedPoolUsage','PagefileUsage','PeakPagefileUsage']]
    cnt=Counters();cnt.cb=c.sizeof(cnt);fn=c.windll.psapi.GetProcessMemoryInfo;fn.argtypes=[w.HANDLE,c.POINTER(Counters),w.DWORD];fn.restype=w.BOOL
    if fn(w.HANDLE(int(proc._handle)),c.byref(cnt),cnt.cb):return round(cnt.PeakWorkingSetSize/2**20,1)
    return None

def run(engine,root,cache,sources,count,trial):
    env=dict(os.environ,CARDWIRTHRE_CATALOG_CACHE=str(cache))
    with subprocess.Popen([str(engine)],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True,encoding='utf8',env=env) as proc:
        def req(command,**kw):
            proc.stdin.write(json.dumps(dict(version=1,command=command,**kw))+'\n');proc.stdin.flush();r=json.loads(proc.stdout.readline());assert 'result' in r,r;return r['result']
        t=time.perf_counter();r=req('scenario_scan_begin',directory=str(root));first=round((time.perf_counter()-t)*1000,2);visible=first if r['scenarios'] else None;rows=len(r['scenarios'])
        while True:
            d=req('scenario_scan_poll',scan_id=r['scan_id']);rows+=len(d['upsert'])-len(d['remove'])
            if visible is None and rows>0:visible=round((time.perf_counter()-t)*1000,2)
            if d['complete']:break
            time.sleep(.01)
        result=dict(trial=trial,warm=len(r['scenarios']),first_ms=visible,begin_ms=first,total_ms=round((time.perf_counter()-t)*1000,2),parsed=d['parsed'],reused=d['reused'],peak_mib=peak(proc))
        assert rows==count,(rows,count,d);assert (d['parsed'],d['reused'])==((sources,0) if trial==0 else (0,sources)),d
        assert not d['errors'],d
        proc.stdin.close();proc.wait(timeout=15)
        return result

if __name__=='__main__':
    parser=argparse.ArgumentParser();parser.add_argument('engine',type=pathlib.Path);parser.add_argument('out',type=pathlib.Path);parser.add_argument('--trials',type=int,default=10);args=parser.parse_args();out=args.out.resolve();out.mkdir(parents=True);engine=args.engine.resolve();all_results=[]
    for count in [1000,3000]:
        for mixed in [False,True]:
            folder=out/f'{count}-{mixed}';sources,kinds=make(folder,count,mixed);cache=out/f'{count}-{mixed}.sqlite3';trials=[]
            for i in range(args.trials+1):
                result=run(engine,folder,cache,sources,count,i);trials.append(result);print(count,mixed,result,flush=True)
            warm=sorted(t['begin_ms'] for t in trials[1:]);row=dict(count=count,sources=sources,kinds=kinds,trials=trials,p95_warm_ms=warm[math.ceil(len(warm)*.95)-1]);all_results.append(row);(out/'results.json').write_text(json.dumps(all_results,ensure_ascii=False,indent=2),encoding='utf8')
