// A deliberately small fake peer, not a game engine.
import {createInterface} from "node:readline";
import {appendFileSync} from "node:fs";
const mode = process.argv[2];
const input = createInterface({input:process.stdin});
const hello = {
  version: 1, result: {
    selected_version: 1, protocol_versions:[1], engine_version:"fixture",
    commands:["hello","list","inn_get"], scenario_formats:["WSN"],
    capabilities:["future"], selected_capabilities:[]
  }
};
for await (const line of input) {
  const request=JSON.parse(line);
  if(process.env.CWRE_TEST_LOG) appendFileSync(process.env.CWRE_TEST_LOG,request.command+"\n");
  if(request.command==="hello") {
    if(mode==="legacy") { console.log(JSON.stringify({version:1,error:"unknown command"})); continue; }
    if(mode==="bad-negotiation") hello.result.selected_version=2;
    const text=Buffer.from(JSON.stringify(hello)+"\n","utf8");
    process.stdout.write(text.subarray(0,3));process.stdout.write(text.subarray(3));continue;
  }
  switch(mode) {
    case "timeout": await new Promise(() => {}); break;
    case "eof": process.exit(0);
    case "invalid-utf8": process.stdout.write(Buffer.from([0xff,0x0a])); break;
    case "bad-envelope": console.log('{"version":1,"result":{},"error":"both"}'); break;
    case "bad-phase": console.log('{"version":1,"result":{"phase":"future"}}'); break;
    case "error": console.log('{"version":1,"error":"失敗","error_code":"inn.conflict","error_args":{}}'); break;
    default: console.log('{"version":1,"result":{"scenarios":[],"future":"追加項目"}}');
  }
}
