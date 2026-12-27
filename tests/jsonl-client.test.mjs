import {test} from "node:test";
import assert from "node:assert/strict";
import {fileURLToPath} from "node:url";
import {mkdtemp,readFile,rm} from "node:fs/promises";
import {join} from "node:path";
import {tmpdir} from "node:os";
import {JsonlEngine,EngineError,play} from "../clients/jsonl-client.mjs";
const fixture=fileURLToPath(new URL("./fixtures/jsonl-fake.mjs", import.meta.url));
const peer=(mode,extra={})=>new JsonlEngine(process.execPath,{args:[fixture,mode],stderr:"ignore",timeout:5000,...extra});

test("negotiation, optional commands, single in-flight, Unicode and EOF",async()=>{
  const engine=peer("normal");
  try{
    await engine.negotiate(["hello","list"]);
    await assert.rejects(engine.request("unsupported"),/Unsupported command/);
    const first=engine.request("list");
    await assert.rejects(engine.request("list"),/one request/);
    assert.equal((await first).future,"追加項目");
    assert.equal((await engine.close()).code,0);
  }finally{await engine.close();}
});

test("failure reply is not a disconnected pipe",async()=>{
  const engine=peer("error");
  try {
    await engine.negotiate(["hello","list"]);
    for(let i=0;i<2;i++) await assert.rejects(engine.request("list"),e=>e instanceof EngineError && e.code==="inn.conflict");
  }finally{await engine.close();}
});

for(const mode of ["legacy","bad-negotiation"]){
  test("rejects "+mode+" before operations",async()=>{
    const engine=peer(mode);
    try{
      await assert.rejects(engine.negotiate(["hello","list"]));
      await assert.rejects(engine.request("list"),/closed/);
    }finally{await engine.close();}
  });
}

for(const mode of ["timeout","eof","invalid-utf8","bad-envelope","bad-phase"]){
  test("poisons connection without retry after "+mode,async()=>{
    const scratch=await mkdtemp(join(tmpdir(),"cwre-jsonl-test-"));
    const log=join(scratch,"requests.txt");
    const engine=peer(mode,{env:{...process.env,CWRE_TEST_LOG:log}});
    try{
      await engine.negotiate(["hello","list"]);
      const reason={timeout:/timed out/,eof:/EOF|EPIPE/, "invalid-utf8":/UTF-8|encoding/i,"bad-envelope":/envelope/,"bad-phase":/phase/};
      await assert.rejects(engine.request("list",{},mode==="timeout"?150:5000),reason[mode]);
      await assert.rejects(engine.request("list"),/closed/);
      await engine.close();
      assert.equal((await readFile(log,"utf8")).trim(),"hello\nlist");
    }finally{await engine.close();await rm(scratch,{recursive:true,force:true});}
  });
}

test("only a normal saved terminal response is a successful return",async()=>{
  const normal= {finished:true,inn_saved:true};
  for(const [result,pattern] of [
    [normal,null],
    [{...normal,phase:"finished"},null],
    [{finished:true,phase:"game_over"},/ゲームオーバー/],
    [{finished:true,phase:"battle_defeat",can_accept_defeat:true},/ゲームオーバー/],
    [{finished:true},/宿への保存を確認/],
    [{finished:true,phase:"suspended",inn_saved:true},/宿への保存を確認/]
  ]){
    const calls=[];
    const engine={async request(command){
      calls.push(command);
      switch(command){
        case "inn_preflight":return {compatible:true,revision:"test",editing:false,checkpoint:null};
        case "scenario_image":return {image:[]};
        case "start":return {phase:"message",finished:false,message:"検証",choices:[{id:3,label:"進む"}]};
        case "choose":return result;
        default:throw new Error("Unexpected command: "+command);
      }
    }};
    const pending=play(engine,"test.json",{path:"test"},async()=>3);
    if(pattern)await assert.rejects(pending,pattern);
    else assert.equal(await pending,result);
    assert.deepEqual(calls,["inn_preflight","scenario_image","start","choose"]);
  }
});
