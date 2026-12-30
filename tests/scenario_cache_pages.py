"""Cached page protocol: process restart, differential updates, scope and invalidation."""
import json
import os
import pathlib
import subprocess
import tempfile
import time
import zipfile
from engine_test_client import ENGINE, encode_request
from scenario_catalog import summary
from skill_roundtrip import skill_wid

def xml(title, required=None):
    condition = f'<RequiredCoupons number="1">{required}</RequiredCoupons>' if required else ''
    return f'<Summary dataVersion="4"><Property><Name>{title}</Name><Author>検証</Author>{condition}<StartAreaId>1</StartAreaId></Property></Summary>'

def person(name, description="人物解説"):
    return f'<CastCard><Property><Id>1</Id><Name>{name}</Name><Description>{description}</Description><Level>1</Level><Coupons/></Property></CastCard>'

def loose(path, title, name, required=None):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(xml(title, required), encoding="utf8")
    (path.parent/"CastCard").mkdir(exist_ok=True)
    (path.parent/"CastCard"/"1.xml").write_text(person(name), encoding="utf8")
    return path

def packed(path, entries):
    with zipfile.ZipFile(path,"w",zipfile.ZIP_DEFLATED) as z:
        for prefix,title,name in entries:
            z.writestr(prefix+"Summary.xml",xml(title))
            z.writestr(prefix+"CastCard/1.xml",person(name))
    return path

def inn(path, coupons):
    path.write_text(json.dumps(dict(format="reiwa-cardwirth-inn",version=7,name="検証",
        party=dict(money=0,backpack=[],members=[dict(name="Member",level=1,coupons=coupons)]),
        gossips=[],completion_stamps=[],adventurers=[],last_adventurer_id=1),ensure_ascii=False),encoding="utf8")
    return path

def key(row):
    return row["path"], row.get("archive_member")

class Engine:
    def __init__(self,cache,gate=0):
        env=dict(os.environ,CARDWIRTHRE_CATALOG_CACHE=str(cache),CARDWIRTHRE_CACHE_VALIDATE_DELAY_MS=str(gate))
        self.proc=subprocess.Popen([ENGINE],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True,encoding="utf8",env=env)
        self.calls=0
        self.bytes=0
    def __enter__(self): return self
    def __exit__(self,*_):
        self.proc.stdin.close()
        self.proc.wait(timeout=40)
    def raw(self,command,**fields):
        self.proc.stdin.write(encode_request(dict(command=command,**fields)))
        self.proc.stdin.flush()
        line=self.proc.stdout.readline()
        self.calls+=1; self.bytes+=len(line.encode("utf8"))
        assert line, (command,self.proc.poll())
        return json.loads(line)
    def req(self,command,**fields):
        reply=self.raw(command,**fields)
        assert "result" in reply,reply
        return reply["result"]
    def poll(self,page):
        fields={"scan_id":page["scan_id"]}
        if "cursor" in page:fields["cursor"]=page["cursor"]
        nxt=self.req("scenario_scan_poll",**fields)
        assert nxt["sequence"]==page["sequence"]+1 and nxt["generation"]==page["generation"]
        return nxt
    def collect(self,page,until_snapshot=False):
        rows={}
        fragments={}
        snapshot_pages=0
        while True:
            if not page["snapshot_done"]:snapshot_pages+=1
            assert len(page["records"])<=(256 if "list_done" in page else 32) and len(json.dumps(page,ensure_ascii=False).encode())<1_100_000
            records=list(page["records"])
            for part in page["fragments"]:
                parts=fragments.setdefault(part["id"],[])
                assert part["index"]==len(parts)
                parts.append(part["data"])
                if len(parts)==part["count"]:
                    records.append(json.loads("".join(parts)))
                    del fragments[part["id"]]
            for row in records:
                previous=rows.get(key(row),{})
                if previous.get("version")!=row["version"]:
                    previous={}
                previous=dict(previous)
                for kind in row.get("invalidated",[]):previous.pop(kind,None)
                previous.update(row)
                rows[key(row)]=previous
            for row in page["remove"]:rows.pop(key(row),None)
            if page["complete"] or until_snapshot and page["snapshot_done"]:
                assert not fragments,fragments.keys()
                return rows,page,snapshot_pages
            if page["snapshot_done"] and not page["records"] and not page["fragments"] and not page["remove"]:
                time.sleep(.005)
            page=self.poll(page)

def test(base,count=72):
    root=base/"Scenario";root.mkdir();cache=base/"cache.sqlite3"
    paths=[]
    for i in range(count-6):
        paths.append(loose(root/f"loose-{i:05d}"/"Summary.xml",f"作品{i:05d}",f"人物{i:05d}"))
    classic=summary(root/"classic","Classic",40001,bytes(20))
    nxt=summary(root/"next","NEXT",70001,bytes(24))
    (nxt.parent/"Skill1.wid").write_bytes(skill_wid("NEXT","検証キー"))
    wsn=packed(root/"standalone.wsn",[("","WSN","WSN人物")])
    archive=packed(root/"bundle.zip",[("A/","書庫A","人物A"),("B/","書庫B","人物B")])
    restricted=loose(root/"restricted"/"Summary.xml","条件作品","秘密人物","必要称号")
    # Count includes two archived members and restricted work.
    expected=count
    allowed=inn(base/"allowed.json",{"必要称号":0})
    denied=inn(base/"denied.json",{})
    args=dict(directory=str(root),inn_path=str(allowed),cache_kinds=["poster","definitions","terms"],priority_kind="definitions")
    with Engine(cache) as engine:
        assert "scenario_cache_pages" in engine.req("hello",client_capabilities=["scenario_cache_pages"])["selected_capabilities"]
        start=time.perf_counter()
        rows,end,_=engine.collect(engine.req("scenario_scan_begin",**args))
        assert len(rows)==expected,(len(rows),expected,end)
        assert end["persistent"] and end["indexed"]==expected and not end["errors"],end
        assert all(r.get("definitions",{}).get("partial")==False and r.get("terms",{}).get("partial")==False for r in rows.values()),[(k,r.get("errors")) for k,r in rows.items() if "definitions" not in r or "terms" not in r][:20]
        first_s=time.perf_counter()-start
        for path in [classic,nxt,wsn,paths[0],restricted]:
            row=rows[(str(path),None)]
            defs=engine.req("scenario_card_definitions",path=str(path),inn_path=str(allowed))
            terms=engine.req("scenario_search_terms",path=str(path))
            for name,value in [("definitions",defs),("terms",terms)]:
                expected_value=dict(value); expected_value.pop("cached",None)
                found=dict(row[name]);found.pop("cached",None)
                assert expected_value==found,(name,path)
    original=rows
    with Engine(cache,gate=2500) as engine:
        start=time.perf_counter()
        begin=engine.req("scenario_scan_begin",**args)
        assert "cursor" in begin
        invalid=engine.raw("scenario_scan_poll",scan_id=begin["scan_id"],cursor=begin["cursor"]+5)
        assert invalid.get("error_code")=="scenario.scan_cursor",invalid
        cached,page,pages=engine.collect(begin,until_snapshot=True)
        warm_ms=round((time.perf_counter()-start)*1000)
        assert len(cached)==expected and page["snapshot_done"] and not page["complete"],(len(cached),page)
        assert page["processed"]==0 and all("definitions" in r and "terms" in r for r in cached.values())
        assert pages>1
        assert cached[(str(paths[-1]),None)]["definitions"]["people"][0]["name"]==f"人物{count-7:05d}"
        end=page;updates=0
        while not end["complete"]:
            end=engine.poll(end)
            updates+=len(end["records"])+len(end["remove"])
            time.sleep(.005)
        assert updates==0 and end["indexed"]==0 and end["index_reused"]==expected,(updates,end)
        print(f"cache pages: cold {first_s:.2f}s, warm snapshot {warm_ms}ms, {expected} works, {pages} pages",flush=True)
    with Engine(cache) as engine:
        blocked,_end,_=engine.collect(engine.req("scenario_scan_begin",**dict(args,inn_path=str(denied))))
        row=blocked[(str(restricted),None)]
        assert row["poster"]["requirements_met"]==False and row["denied"] and "definitions" not in row and "terms" not in row,row
        # A denied session must not read the same cached secret after restart.
        assert len(blocked)==expected
        version=original[(str(restricted),None)]["version"]
        for command in ("scenario_card_definitions","scenario_search_terms"):
            denied_reply=engine.raw(command,path=str(restricted),inn_path=str(denied),scenario_version=version)
            assert denied_reply.get("error_code")=="scenario.requirements_unmet",denied_reply
        # Poster-only reads never perform internal parsing.
        board,end,_=engine.collect(engine.req("scenario_scan_begin",**dict(args,cache_kinds=["poster"])))
        assert end["indexed"]==0 and end["index_reused"]==0 and all("definitions" not in r for r in board.values()),end
        stale=original[(str(paths[0]),None)]["version"]
        # Change internal XML only, keeping Summary.xml untouched.
        (paths[0].parent/"CastCard"/"1.xml").write_text(person("変更済み"),encoding="utf8")
        mismatch=engine.raw("scenario_card_definitions",path=str(paths[0]),scenario_version=stale)
        assert mismatch.get("error_code")=="scenario.source_changed",mismatch
        extra=[loose(root/f"new{i}"/"Summary.xml",f"追加{i}",f"人物{i}") for i in range(3)]
        rows,end,_=engine.collect(engine.req("scenario_scan_begin",**args))
        assert len(rows)==expected+3 and end["indexed"]==4 and end["index_reused"]==expected-1,end
        assert rows[(str(paths[0]),None)]["definitions"]["people"][0]["name"]=="変更済み"
        # Scope with explicit paths does not mix in other roots or previously seen candidates.
        selected,end,_=engine.collect(engine.req("scenario_scan_begin",additional_paths=[str(extra[0])],cache_kinds=["terms"]))
        assert set(selected)=={(str(extra[0]),None)} and "terms" in selected[(str(extra[0]),None)]
        # Packed sources can be replaced with unchanged file size and mtime.
        same=base/"same.wsn"
        def replace_same(name):
            with zipfile.ZipFile(same,"w",zipfile.ZIP_STORED) as z:
                z.writestr("Summary.xml",xml("同一サイズ"))
                z.writestr("CastCard/1.xml",person(name))
        replace_same("更新前")
        same_rows,same_end,_=engine.collect(engine.req("scenario_scan_begin",additional_paths=[str(same)],cache_kinds=["definitions"]))
        version=same_rows[(str(same),None)]["poster_version"]
        stat=same.stat();replace_same("更新後")
        assert same.stat().st_size==stat.st_size
        os.utime(same,ns=(stat.st_atime_ns,stat.st_mtime_ns))
        mismatch=engine.raw("scenario_image",path=str(same),scenario_version=version)
        assert mismatch.get("error_code")=="scenario.source_changed",mismatch
        same_rows,same_end,_=engine.collect(engine.req("scenario_scan_begin",additional_paths=[str(same)],cache_kinds=["definitions"]))
        assert same_rows[(str(same),None)]["definitions"]["people"][0]["name"]=="更新後" and same_end["indexed"]==1
        # Deletion verified by traversal and archive member replacement.
        paths[1].unlink()
        packed(archive,[("A/","書庫A更新","差替人物")])
        rows,end,_=engine.collect(engine.req("scenario_scan_begin",**args))
        assert len(rows)==expected+1 and (str(paths[1]),None) not in rows and (str(archive),"B/Summary.xml") not in rows
        assert rows[(str(archive),"A/Summary.xml")]["definitions"]["people"][0]["name"]=="差替人物"
        # Force only matching wanted source and cancel obsolete IDs.
        before=engine.req("scenario_scan_begin",**args)
        assert engine.req("scenario_scan_cancel",scan_id=before["scan_id"])["cancelled"]
        assert engine.raw("scenario_scan_poll",scan_id=before["scan_id"]).get("error_code")=="scenario.scan_unknown"
        rows,end,_=engine.collect(engine.req("scenario_scan_begin",**dict(args,force=True)))
        assert end["indexed"]==len(rows)
    giant=loose(base/"giant"/"Summary.xml","巨大な作品","人物")
    # Distinct UTF-8 characters and quotes exercise fragment assembly, including JSON escaping.
    description='大"な情報'*250000
    (giant.parent/"CastCard"/"1.xml").write_text(person("人物",description),encoding="utf8")
    with Engine(base/"giant.sqlite3") as engine:
        result,end,_=engine.collect(engine.req("scenario_scan_begin",additional_paths=[str(giant)],cache_kinds=["definitions"]))
        assert result[(str(giant),None)]["definitions"]["people"][0]["description"]==description,end
    with Engine(base/"giant.sqlite3",gate=500) as engine:
        cached,page,_=engine.collect(engine.req("scenario_scan_begin",additional_paths=[str(giant)],cache_kinds=["definitions"]),until_snapshot=True)
        assert cached[(str(giant),None)]["definitions"]["people"][0]["description"]==description
        engine.req("scenario_scan_cancel",scan_id=page["scan_id"])
    # The first completed sources remain discoverable even if the root walk is interrupted.
    interrupted_root=base/"interrupted";interrupted_cache=base/"interrupted.sqlite3"
    for i in range(256):
        loose(interrupted_root/f"{i:03d}"/"Summary.xml",f"中断{i}",f"人物{i}")
    with Engine(interrupted_cache) as engine:
        page=engine.req("scenario_scan_begin",directory=str(interrupted_root),cache_kinds=["definitions"])
        while not page["records"] and not page["complete"]:page=engine.poll(page)
        assert page["records"] and not page["complete"]
        engine.req("scenario_scan_cancel",scan_id=page["scan_id"])
    with Engine(interrupted_cache,gate=500) as engine:
        cached,page,_=engine.collect(engine.req("scenario_scan_begin",directory=str(interrupted_root),cache_kinds=["definitions"]),until_snapshot=True)
        completed=[r for r in cached.values() if "definitions" in r]
        assert 0<len(completed)<=len(cached)<256 and all(r["definitions"]["partial"]==False for r in completed),len(cached)
        engine.req("scenario_scan_cancel",scan_id=page["scan_id"])
    # A corrupted cache may be replaced, but a scenario is still usable.
    damaged=base/"damaged.sqlite3";damaged.write_bytes(b"bad database")
    with Engine(damaged) as engine:
        rows,end,_=engine.collect(engine.req("scenario_scan_begin",additional_paths=[str(paths[0])],cache_kinds=["definitions","terms"]))
        assert len(rows)==1 and end["persistent"] and end["indexed"]==1,end
    print("scenario cache page contract: PASS",flush=True)

if __name__=="__main__":
    import argparse
    parser=argparse.ArgumentParser()
    parser.add_argument("--count",type=int,default=72)
    args=parser.parse_args()
    with tempfile.TemporaryDirectory() as d:test(pathlib.Path(d),args.count)
