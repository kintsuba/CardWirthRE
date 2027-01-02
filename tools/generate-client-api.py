"""Generate the static, searchable CardWirthRE JSONL API reference and schema.
Python standard library only. --check also checks command dispatch coverage.
"""
import argparse
import html
import json
import re
from urllib.parse import urljoin
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DOCS = ROOT / "docs"
MANIFEST = DOCS / "client-api-manifest.json"
OUT = DOCS / "api"
PUBLIC_URL = "https://kintsuba.github.io/CardWirthRE/"
MAN = json.loads(MANIFEST.read_text(encoding="utf8"))
ROWS = MAN["commands"]
DOC = (DOCS / "client-api.md").read_text(encoding="utf8")


def check_dispatch():
    src = (ROOT / "src/main.rs").read_text(encoding="utf8")
    handler = src[src.index("fn handle("):src.index("fn main()")]
    found = set()
    for match in re.finditer(r'^        Some\((.*?)=>', handler, re.M | re.S):
        found.update(re.findall(r'"([a-z_]+)"',match.group(1)))
    found.update(re.findall(r'req\["command"\]\.as_str\(\) == Some\("([a-z_]+)"\)', handler))
    edit = (ROOT / "src/inn/edit.rs").read_text(encoding="utf8").split("pub(crate) fn route")[0]
    found.update(re.findall(r'"(inn_edit_[a-z]+)"', edit))
    debug = (ROOT / "src/debug_checkpoints.rs").read_text(encoding="utf8")
    found.update(re.findall(r'cmd\s*==\s*"(debug_(?:environment|checkpoint|step|diagnostics|battle|case))"', debug))
    found.update({"debug_run","debug_coverage"})
    declared = [r["command"] for r in ROWS]
    assert len(declared) == len(set(declared)) and set(declared) == found, (found-set(declared),set(declared)-found)
    assert all(r["stability"] in {"core","optional","experimental"} for r in ROWS)
    # Keep the published hello example synchronized with the engine and manifest.
    hello = RESPONSES["hello"][0]["result"]
    assert set(hello["commands"]) == set(declared), "Stale hello commands example"
    protocol = (ROOT / "src/protocol.rs").read_text(encoding="utf8")
    capabilities = re.search(r'const CAPABILITIES:.*?=\s*&\[(.*?)\];', protocol, re.S)
    assert capabilities, "CAPABILITIES not found"
    assert set(hello["capabilities"]) == set(re.findall(r'"([a-z_]+)"', capabilities.group(1))), "Stale hello capabilities example"



def collect_examples():
    decoder = json.JSONDecoder()
    requests = {}
    responses = {}
    previous = None
    for match in re.finditer(r'^#{2,3} [^\r\n]+$|```json\s*(.*?)```', DOC, re.S|re.M):
        if match.group(1) is None:
            previous = None
            continue
        text = match.group(1)
        while text.strip():
            text = text.strip()
            try: value, index = decoder.raw_decode(text)
            except ValueError: break
            text = text[index:]
            if not isinstance(value,dict): continue
            if isinstance(value.get("command"),str):
                previous = value["command"]
                requests.setdefault(previous,[]).append(value)
            elif previous and ("result" in value or "error" in value):
                responses.setdefault(previous,[]).append(value)
    return requests,responses


REQUESTS,RESPONSES = collect_examples()
STR = {"type":"string"}
INT = {"type":"integer"}
UINT = {"type":"integer","minimum":0}
BOOL = {"type":"boolean"}
OBJ = {"type":"object"}
ARRAY = {"type":"array"}
SLOT = {"type":"integer","minimum":1,"maximum":100}
PROPS = {
    "all":BOOL,"condition_case_id":STR,"sample_run_id":STR,"case_id":STR,"run_id":STR,"fingerprint":STR,"offset":UINT,"step":UINT,"field":STR,"previous":{},"order_generation":UINT,"diagnostic_seq":UINT,"include_origins":BOOL,"battle_id":UINT,"card":OBJ,"target":{},"battle_instance":UINT,"round":INT,"actor":OBJ,"reward_offset":UINT,"sections":ARRAY,"continuation_id":UINT,"mode":STR,"conditions":ARRAY,"pause":BOOL,"environment_id":STR,"checkpoint_id":STR,"point_count":UINT,"debug_action":STR,"debug_generation":UINT,"variable_kind":STR,"value":{},
    "details":BOOL,"seq":UINT,"detail":UINT,"candidate":UINT,
    **{k:STR for k in "description path inn_path source_path destination_path destination_directory destination name source_revision archive_source_revision revision edit_id skin_id kind source rgba_b64 archive_member archive_revision document definition_id scenario_version priority_kind expected_account title".split()},
    **{k:UINT for k in "id capture_id width height effect_booster_frame_id wait_id scan_id cursor generation after limit member_slot backpack_index item_index skill_index adventurer_id card_index hand_index enemy_id target_member_slot target_menu_id party_index money initial_shared_money expected_amount shared_money".split()},
    **{k:BOOL for k in "mask visual_playback yield_waits capture_stage effect_booster_playback effect_booster_blend_capture effect_booster_checkpoint effect_booster_live_overlay effect_booster_screen_overlay effect_booster_clicked allow_partial include_managed_portraits allow_py_omissions confirm_retire force spend_noeffect_card debug_trace enabled camp_skill_transfer list_first suspended allow_premium_discard utility_mode present".split()},
    "limit":{"type":"integer","minimum":1,"maximum":200},
    "action":{"enum":["sell","discard"]},
    "utility_mode":{"const":True},"coupon_name":STR,"coupon_value":{"type":"integer","minimum":-9999,"maximum":9999},"coupon_action":{"enum":["add","set","delete"]},
    "slot":SLOT,"area_id":INT,"party_size":{"type":"integer","minimum":1,"maximum":6},
    "snapshot_revision":{"type":["string","null"]},"snapshot_revisions":OBJ,"profile":OBJ,
    "father":{"type":["object","null"]},"mother":{"type":["object","null"]},"moves":{"type":"array","items":OBJ},
    "level":{"type":"integer","minimum":1,"maximum":255},
    "order":{"type":"array","items":UINT},"member_levels":{"type":"array","items":{"type":"integer","minimum":1,"maximum":255}},
    "member_names":{"type":"array","items":STR},"additional_paths":{"type":"array","items":STR},"changed_paths":{"type":"array","items":STR},"cache_kinds":{"type":"array","items":{"enum":["poster","definitions","terms","list_rows"]}},
    "candidate_works":{"type":"array","items":{"type":"object","required":["path"],"properties":{"path":STR,"archive_member":STR},"additionalProperties":False}},
    "supported_versions":{"type":"array","items":UINT},"client_capabilities":{"type":"array","items":STR},
    "directory":STR,"classic_party_profiles_path":STR,"content_access":{"enum":["normal","debug"]},
    "numeric_display":{"enum":["standard","numeric","debug"]},"progress_events":BOOL,
}
# A common response envelope is enforced for every command; selected concrete
# response types are added as reusable schema definitions, not a claim to encode
# every conditional game state or all experimental extensions.
CACHE_PAGE = {"generation":UINT,"sequence":UINT,"cursor":UINT,"snapshot_done":BOOL,"records":ARRAY,"fragments":ARRAY,"indexed":UINT,"index_reused":UINT,"unconfirmed":UINT,"persistent":BOOL,"list_done":BOOL,"list_complete":BOOL,"list_missing":UINT,"list_works":UINT,"list_cards":UINT,"list_people":UINT,"list_reads":UINT,"list_migrated":UINT,"list_parsed":UINT,"detail_reads":UINT,"detail_parsed":UINT}
RESULTS = {
    "hello":{"required":["protocol_versions","selected_version","engine_version","commands","scenario_formats","capabilities","selected_capabilities"],
             "properties":{"protocol_versions":{"type":"array","items":INT},"selected_version":{"const":1},"engine_version":STR,**{k:{"type":"array","items":STR} for k in "commands scenario_formats capabilities selected_capabilities".split()}}},
    "debug_trace_set":{"required":["enabled","generation"],"properties":{"enabled":BOOL,"generation":{"type":["integer","null"],"minimum":1}}},
    "debug_trace_location":{"required":["available"],"properties":{"available":BOOL,"cwxpath":STR,"reason":STR}},
    "debug_trace_read":{"required":["enabled","generation","entries"],"properties":{"enabled":BOOL,"generation":{"type":["integer","null"],"minimum":1},"oldest":UINT,"latest":UINT,"cursor":UINT,"has_more":BOOL,"gap":{"type":["array","null"],"items":UINT,"minItems":2,"maxItems":2},"entries":{"type":"array","maxItems":200,"items":{"type":"object","required":["seq","operation","kind"],"additionalProperties":True}}}},
    "inn_preflight":{"required":["compatible","inn_format","save_version","max_read_version","revision","checkpoint","editing"],
                     "properties":{"compatible":{"const":True},"inn_format":STR,"save_version":UINT,"max_read_version":UINT,"revision":STR,"checkpoint":{"type":["object","null"]},"editing":BOOL,"snapshot":OBJ}},
    "list":{"required":["scenarios"],"properties":{"scenarios":{"type":"array","items":OBJ}}},
    "scenario_scan_begin":{"required":["scan_id","scenarios","complete"],"properties":{"scan_id":UINT,"scenarios":ARRAY,"complete":BOOL,**CACHE_PAGE}},
    "scenario_scan_poll":{"required":["scan_id","upsert","remove","processed","parsed","reused","errors","complete"],"properties":{"scan_id":UINT,"upsert":ARRAY,"remove":ARRAY,"processed":UINT,"parsed":UINT,"reused":UINT,"errors":ARRAY,"complete":BOOL,**CACHE_PAGE}},
    "scenario_scan_cancel":{"required":["scan_id","cancelled"],"properties":{"scan_id":UINT,"cancelled":BOOL}},
    "scenario_documents":{"required":["documents"],"properties":{"documents":{"type":"array","items":STR}}},
    "scenario_document":{"required":["text"],"properties":{"text":STR}},
    "scenario_card_definitions":{"required":["cards","partial"],"properties":{"cards":ARRAY,"people":ARRAY,"partial":BOOL,"cached":BOOL,"content_unlocked":BOOL}},
    "scenario_search_terms":{"required":["fields","partial"],"properties":{"fields":{"type":"object","additionalProperties":STR},"relations":{"type":"object","additionalProperties":STR},"partial":{"type":"boolean"},"cached":BOOL,"content_unlocked":BOOL}},
    "scenario_image":{"required":["image"],"properties":{"image":{"type":"array","items":{"type":"integer","minimum":0,"maximum":255}}}},
    "scenario_material":{"properties":{"image":{"type":"array","items":{"type":"integer","minimum":0,"maximum":255}},"data_base64":STR,"file_path":STR,"extension":STR}},
    "inn_utility_stamp_status":{"required":["title","present","revision"],"properties":{"title":STR,"present":BOOL,"revision":STR}},
    "inn_get":{"required":["name","members","revision","has_checkpoint"],"properties":{"name":STR,"members":ARRAY,"revision":STR,"has_checkpoint":BOOL}},
    "inn_dispose_card":{"required":["revision","has_checkpoint","backpack","storage","pockets","money","shared_money","max_money","has_party"],"properties":{"revision":STR,"has_checkpoint":BOOL,"backpack":ARRAY,"storage":ARRAY,"pockets":ARRAY,"money":UINT,"shared_money":UINT,"max_money":UINT,"has_party":BOOL}},
    "inn_create":{"required":["name","members","revision","has_checkpoint"],"properties":{"name":STR,"members":ARRAY,"revision":STR,"has_checkpoint":BOOL}},
}


def make_schema():
    defs = {}
    for row in ROWS:
        c=row["command"]
        keys = set(row["required"]+row["optional"]+["numeric_display","progress_events"])
        for example in REQUESTS.get(c,[]):
            keys.update(k for k in example if k not in ("command","version"))
        props={k:PROPS.get(k,{}) for k in sorted(keys)}
        schema={"type":"object","description":row["summary"],"required":["version","command",*row["required"]],
                "properties":{"version":{"const":1},"command":{"const":c},"experimental_auto_selection":{"enum":["legacy","reboot"]},**props},"additionalProperties":True}
        if "alternatives" in row:
            schema["anyOf"]=[{"required":v} for v in row["alternatives"]]
        defs["request_"+c]=schema
        result={"type":"object","additionalProperties":True,**RESULTS.get(c,{})}
        defs["result_"+c]=result
    defs["request"]={"oneOf":[{"$ref":"#/$defs/request_"+r["command"]} for r in ROWS]}
    defs["reply"]={"type":"object","required":["version"],"properties":{"version":{"const":1},"result":OBJ,"error":STR,
                    "error_code":STR,"error_args":OBJ},"oneOf":[{"required":["result"],"not":{"required":["error"]}},
                    {"required":["error"],"not":{"required":["result"]}}],"additionalProperties":True}
    return {"$schema":"https://json-schema.org/draft/2020-12/schema","title":"CardWirthRE v1 JSON Lines transport",
            "description":"Envelope and canonical command requests. Conditional fields and experimental result shapes: client-api.md. Result definitions are selected by the calling command.",
            "oneOf":[{"$ref":"#/$defs/request"},{"$ref":"#/$defs/reply"}],"$defs":defs}


def sections():
    headings = list(re.finditer(r'^#{2,3} (.+)$', DOC, re.M))
    return [(m.group(1),DOC[m.end():headings[i+1].start() if i+1<len(headings) else len(DOC)].strip())
            for i,m in enumerate(headings)]


def section_for(name):
    rows=sections()
    token=r'(?<![a-z_])'+re.escape(name)+r'(?![a-z_])'
    for title,body in rows:
        if re.search(token,title):
            return title,body
    # Prefer a section explaining a concrete request over a general command
    # list or the hello capability list, which mentions nearly every command.
    example=r'"command"\s*:\s*"'+re.escape(name)+r'"'
    matches=[(title,body) for title,body in rows if re.search(example,body)]
    if matches:
        return next((r for r in matches if r[0]!="その他のコマンドの最小要求例"),matches[0])
    for title,body in rows:
        if title not in {"コマンド一覧","hello"} and re.search(token,body):
            return title,body
    raise AssertionError(f"No documentation section for {name}")


def dump(x):
    return json.dumps(x, ensure_ascii=False, indent=2)


def esc(s):
    return html.escape(str(s),quote=True)


def page(schema):
    labels = {"core":"必須","optional":"任意","experimental":"試験的"}
    nav = []
    cards = []
    for row in ROWS:
        c=row["command"]; title,body=section_for(c)
        slug=re.sub(r'[^\w\- ]','',title.lower()).replace(' ','-')
        req=schema["$defs"]["request_"+c]
        fields=[]
        for key, prop in req["properties"].items():
            if key in ("version","command"): continue
            label=prop.get("type"," / ".join(prop.get("enum",[])) or "詳細仕様参照")
            if isinstance(label,list): label=" / ".join(label)
            fields.append(f'<tr><td><code>{esc(key)}</code></td><td>{esc(label)}</td><td>{"必須" if key in row["required"] else "任意（条件は詳細参照）"}</td></tr>')
        examples=REQUESTS.get(c,[])
        examples_html="".join('<div class="sample"><button type="button" class="copy">コピー</button><pre>'+esc(dump(ex))+'</pre></div>' for ex in examples)
        if not examples_html:
            examples_html='<p>利用条件や引数は下の説明を参照してください。JSONの要求例は順次追加します。</p>'
        reply_html="".join('<div class="sample"><button type="button" class="copy">コピー</button><pre>'+esc(dump(ex))+'</pre></div>' for ex in RESPONSES.get(c,[])[:1])
        nav.append(f'<a data-nav="{esc(c)}" href="#{esc(c)}">{esc(c)}</a>')
        cards.append(f'''<article id="{esc(c)}" data-stability="{esc(row["stability"])}">
<h2><code>{esc(c)}</code> <span class="badge {esc(row["stability"])}">{esc(labels[row["stability"]])}</span></h2>
<p>{esc(row["summary"])}</p><p class="quiet">分類：{esc(row["group"])}<br>利用条件：{esc(row["state"])}<br>データへの影響：{esc(row["side_effect"])}</p>
<h3>要求</h3><table><thead><tr><th>フィールド</th><th>型</th><th>条件</th></tr></thead><tbody><tr><td>version</td><td>1</td><td>必須</td></tr><tr><td>command</td><td>{esc(c)}</td><td>必須</td></tr>{''.join(fields)}</tbody></table>
{('<p>次の組み合わせのいずれかが必要です: '+esc(row.get("alternatives"))+'</p>') if "alternatives" in row else ""}
{examples_html}<h3>応答</h3>{reply_html or '<p>応答には version と result、または version と error が含まれます。詳しい応答内容は下の説明を参照してください。</p>'}
<details><summary>詳しい仕様：{esc(title)}</summary><pre class="detail">{esc(body)}</pre></details>
<p><a href="https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#{esc(slug)}">詳しい仕様を見る</a> · <a href="protocol-v1.schema.json">JSON Schema</a></p></article>''')
    return '''<!doctype html><html lang="ja"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>CardWirthRE API v1</title><link rel="describedby" href="../llms.txt"><link rel="alternate" type="text/markdown" href="../client-api.md">
<style>
:root{color-scheme:dark;--bg:#121722;--panel:#1b2333;--text:#e5ebf4;--muted:#bdc7d4;--accent:#8dd7d1}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--text);font:15px/1.65 system-ui,sans-serif}
header{position:sticky;top:0;background:#1e2839;padding:1rem 1.5rem;z-index:2;display:flex;gap:1rem;align-items:center;flex-wrap:wrap}header h1{font-size:1.25rem;margin:0}input,select,button{background:#121b29;color:inherit;border:1px solid #65758a;border-radius:.45rem;padding:.5rem}input{min-width:12rem;flex:1}a{color:var(--accent)}
.layout{display:grid;grid-template-columns:17rem minmax(0,1fr);max-width:1500px;margin:auto}nav{position:sticky;top:4.5rem;max-height:calc(100vh - 5rem);overflow:auto;padding:1rem}nav a{display:block;padding:.25rem;font:14px monospace;text-decoration:none}main{min-width:0;padding:1.2rem;max-width:1050px}article{scroll-margin-top:7rem;background:var(--panel);padding:1.2rem;margin-bottom:1.1rem;border-radius:.6rem;border:1px solid #38465a}
h2{font-size:1.2rem;margin:0;overflow-wrap:anywhere}h3{font-size:1rem}.badge{font-size:.75rem;border:1px solid;border-radius:.3rem;padding:.13rem .4rem}.core{color:#9fe1b0}.optional{color:#a9c8ff}.experimental{color:#f8cd8f}.quiet{color:var(--muted)}pre{overflow:auto;background:#111826;padding:.9rem;border-radius:.4rem;white-space:pre-wrap;overflow-wrap:anywhere;font-size:.9rem}pre.detail{font-family:inherit}table{border-collapse:collapse;width:100%;overflow-wrap:anywhere}td,th{text-align:left;padding:.4rem;border-bottom:1px solid #3a485d}.sample{position:relative}.copy{float:right;margin:.5rem;cursor:pointer}details{margin:1rem 0}summary{cursor:pointer;color:var(--accent)}[hidden]{display:none!important}
@media(max-width:760px){.layout{display:block}nav{position:static;max-height:16rem;border-bottom:1px solid #38465a}header{position:static}main{padding:.7rem}article{scroll-margin-top:1rem}}
</style></head><body><header><h1>CardWirthRE API v1</h1><input id="search" type="search" placeholder="コマンド・用語を検索" aria-label="API検索"><select id="stability" aria-label="コマンドの区分"><option value="">すべて</option><option value="core">必須</option><option value="optional">任意</option><option value="experimental">試験的</option></select><span id="count"></span></header><div class="layout"><nav aria-label="コマンド一覧">'''+''.join(nav)+'''</nav><main><p>CardWirthREはクライアントから子プロセスとして起動し、UTF-8のJSON Linesで通信します。HTTP APIではありません。まず <a href="#hello">hello</a> で対応する通信バージョンや機能を確認し、<a href="#inn_preflight">inn_preflight</a> で宿の保存形式を確認してください。<a href="https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api-compatibility.md">互換性について</a> · <a href="https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md">詳しい通信仕様（GitHub）</a> · <a href="protocol-v1.schema.json">JSON Schema</a> · <a href="../client-api-manifest.json">コマンド一覧（JSON）</a> · <a href="../llms.txt">AI向け llms.txt</a> · <a href="../llms-full.txt">API資料の全内容</a> · <a href="commands.md">コマンド早見表（Markdown）</a> · <a href="https://github.com/kintsuba/CardWirthRE/blob/main/clients/jsonl-client.mjs">Node.jsサンプル</a></p>
<p class="quiet">掲載している型と応答例は基本的なものです。コマンドの利用条件や試験的な機能、ゲームの進行に伴う応答の変化は、各項目の詳しい仕様を確認してください。</p>'''+''.join(cards)+'''</main></div>
<script>
const search=document.getElementById('search'), stability=document.getElementById('stability'), cards=[...document.querySelectorAll('article')], nav=[...document.querySelectorAll('[data-nav]')];
const index=new Map(cards.map(c=>[c,c.textContent.toLowerCase()]));
function update(){const words=search.value.toLowerCase().trim().split(/\s+/).filter(Boolean);let count=0;
for(const c of cards){const yes=(!stability.value||c.dataset.stability===stability.value)&&words.every(w=>index.get(c).includes(w));c.hidden=!yes;if(yes)count++;}
for(const a of nav)a.hidden=document.getElementById(a.dataset.nav).hidden;document.getElementById('count').textContent=count+'件';}
search.addEventListener('input',update);stability.addEventListener('change',update);update();
document.addEventListener('click',async e=>{const b=e.target.closest('.copy');if(!b)return;const value=b.parentElement.querySelector('pre').textContent;try{await navigator.clipboard.writeText(value);b.textContent='コピー済み'}catch{const r=document.createRange();r.selectNodeContents(b.parentElement.querySelector('pre'));getSelection().removeAllRanges();getSelection().addRange(r);b.textContent='選択しました'}});
</script></body></html>\n'''


def llms_index():
    return f"""# CardWirthRE

> CardWirthRE (RE) is an experimental CardWirth-compatible game engine written in Rust. Clients such as IWA provide the UI, audio and player input. RE runs locally as a child process; its API uses UTF-8 JSON Lines over stdin/stdout, not HTTP.

Base URL: {PUBLIC_URL}

### APIを利用する前に

- 通信プロトコルは v{MAN["protocol"]}。要求は1行のJSONオブジェクトに version と command を含め、改行・flush後、応答を1行読み取ってから次の要求を送ります。
- 接続時は hello で実際のエンジンが対応するバージョン、コマンド、形式、機能を確認してください。宿を変更する前には inn_preflight で保存形式を確認します。
- ゲームの進行、描画用の通知、保存形式には別々の利用条件があります。任意・試験的な機能は対応状況を確認してから利用します。
- version、command、フィールド名、型、IDを変更・推測しないでください。応答のIDをそのまま次の要求に使います。応答が失われた場合、保存や更新の要求を自動再送しません。
- コマンド一覧とJSON Schemaは基本的な要求・応答の形式を示します。状態による条件、エラー、応答の詳細は通信仕様を参照してください。
- 対応状況は開発中です。Classic/NEXT/WSNやPyスキンの完全互換を前提にしないでください。

## API資料

- [コマンド早見表](api/commands.md): 全{len(ROWS)}コマンドの用途、必須・任意の引数、利用条件、保存の有無、JSONの要求例。必要な操作を探すときに使用。
- [クライアントAPIの詳しい仕様](client-api.md): 通信手順、ゲームの進行、応答例、エラー、宿の保存・移行処理。
- [コマンド一覧 JSON](client-api-manifest.json): コマンド名、区分、必須・任意項目と利用条件をプログラムから参照するための一覧。
- [JSON Schema](api/protocol-v1.schema.json): 要求と応答の基本構造を検証するためのDraft 2020-12スキーマ。
- [互換性について](client-api-compatibility.md): 接続、エンジンの差し替え、保存互換性、試験的な機能の扱い。
- [Pyスキンの対応範囲](py-skins.md): 実装済みのスキン機能と、未対応・未検証の機能。

## Optional

- [API資料の全内容](llms-full.txt): コマンド早見表と通信仕様、互換性、Pyスキンの資料をまとめたテキスト。個別のページを取得できない場合や、全体を把握したい場合に使用。
- [検索できるAPIリファレンス](api/): ブラウザ向けの表示。
- [CardWirthRE](https://github.com/kintsuba/CardWirthRE): エンジンのソースコード。
- [Node.jsのサンプルクライアント](https://github.com/kintsuba/CardWirthRE/blob/main/clients/jsonl-client.mjs): 外部ライブラリなしで受注・会話選択・帰宿を行う最小構成の実装例。
- [IWA](https://github.com/kintsuba/IWA): Windowsクライアントの実装例。
"""


def command_markdown():
    """Compact per-command reference without HTML or repeated long subsections."""
    labels = {"core": "必須", "optional": "任意", "experimental": "試験的"}
    lines = [
        "# CardWirthRE コマンド早見表", "",
        f"プロトコル v{MAN['protocol']} / {len(ROWS)} commands.",
        "すべての要求に version と command が必要です。下記の引数にはこの2項目を除いて記載しています。",
        "引数の型・追加条件や詳しい応答は [通信仕様](../client-api.md) と [JSON Schema](protocol-v1.schema.json) を参照してください。",
        "掲載する要求例は通信仕様から取得しています。例だけで利用条件を判断しないでください。", "",
    ]
    for row in ROWS:
        c = row["command"]
        fields = lambda items: ", ".join(f"`{x}`" for x in items) or "なし"
        title, _ = section_for(c)
        slug = re.sub(r"[^\w\- ]", "", title.lower()).replace(" ", "-")
        lines += [
            f"## {c}", "",
            row["summary"],
            f"- 区分: {labels[row['stability']]} / {row['group']}",
            f"- 利用条件: {row['state']}",
            f"- データへの影響: {row['side_effect']}",
            f"- 必須: {fields(row['required'])}",
            f"- 任意（条件によって必要）: {fields(row['optional'])}",
        ]
        if "alternatives" in row:
            lines.append("- いずれかの組み合わせが必要: " + " / ".join(fields(a) for a in row["alternatives"]))
        lines += [f"- [詳しい仕様](https://github.com/kintsuba/CardWirthRE/blob/main/docs/client-api.md#{slug})", ""]
        for example in REQUESTS.get(c, []):
            lines += ["```json", json.dumps(example, ensure_ascii=False, separators=(",", ":")), "```", ""]
    return "\n".join(lines).rstrip() + "\n"


def absolute_markdown_links(text, source_url):
    # Rewrite relative links only in prose, not in JSON/code examples. This makes
    # the bundled text useful when pasted into a chat or saved as a local file.
    fenced = re.split(r"(```.*?```)", text, flags=re.S)
    for i in range(0, len(fenced), 2):
        fenced[i] = re.sub(r"(\]\()([^)]+)(\))",
                           lambda m: m[1] + urljoin(source_url, m[2]) + m[3], fenced[i])
    return "".join(fenced)


def llms_full(index, commands):
    # Include only specified public docs, never local notes or arbitrary files.
    sources = [
        ("api/commands.md", commands),
        ("client-api.md", DOC),
        ("client-api-compatibility.md", (DOCS / "client-api-compatibility.md").read_text(encoding="utf8")),
        ("py-skins.md", (DOCS / "py-skins.md").read_text(encoding="utf8")),
    ]
    parts = [
        "# CardWirthRE API documentation (full text)",
        "API資料をまとめたテキストです。各章は同じ公開ファイルから自動生成します。JSON Schemaとコマンド一覧JSONは冒頭のリンクから取得してください。",
        absolute_markdown_links(index, PUBLIC_URL + "llms.txt"),
    ]
    for path, content in sources:
        url = PUBLIC_URL + path
        parts += [f"---\nSource: {url}", absolute_markdown_links(content, url).rstrip()]
    return "\n\n".join(parts) + "\n"


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--check",action="store_true")
    args=parser.parse_args()
    check_dispatch()
    # Regression: a command's detail must not be confused with the handshake.
    assert section_for("ack_wait")[0]=="シナリオの待機を表示する"
    assert section_for("inn_edit_begin")[0]=="宿の手動編集セッション"
    assert section_for("inspect_member")[0]=="冒険者と所持札の詳細"
    assert all(section_for(row["command"])[0]!="hello" for row in ROWS if row["command"]!="hello")
    schema=make_schema()
    index = llms_index()
    commands = command_markdown()
    files = {
        OUT / "protocol-v1.schema.json": dump(schema) + "\n",
        OUT / "index.html": page(schema),
        OUT / "commands.md": commands,
        DOCS / "llms.txt": index,
        DOCS / "llms-full.txt": llms_full(index, commands),
    }
    # All local files advertised in llms.txt must exist or be generated here.
    for link in re.findall(r"\]\(([^)]+)\)", index):
        if "://" not in link:
            target = DOCS / link
            assert target in files or target.exists(), f"Missing llms.txt link: {link}"
    assert len(re.findall(r"^## [a-z_]+$", commands, re.M)) == len(ROWS)
    if args.check:
        for file, expected in files.items():
            assert file.read_text(encoding="utf8") == expected, f"{file.relative_to(ROOT)} is stale"
    else:
        for file, content in files.items():
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(content, encoding="utf8")
    # Every documented command request should have required keys from the schema;
    # examples omitting optional values are still valid.
    for name,examples in REQUESTS.items():
        assert name in {r["command"] for r in ROWS},name
        for example in examples:
            request=schema["$defs"]["request_"+name]
            assert all(k in example for k in request["required"]), (name,example,request["required"])
            if "anyOf" in request:
                assert any(all(k in example for k in a["required"]) for a in request["anyOf"]), (name,example)
            for key,value in example.items():
                field=request["properties"].get(key,{})
                if "const" in field: assert value == field["const"], (name,key)
                if "enum" in field: assert value in field["enum"], (name,key)
                types=field.get("type")
                if types:
                    types=[types] if isinstance(types,str) else types
                    actual=("null" if value is None else "boolean" if isinstance(value,bool) else
                            "integer" if isinstance(value,int) else "string" if isinstance(value,str) else
                            "array" if isinstance(value,list) else "object" if isinstance(value,dict) else "number")
                    assert actual in types, (name,key,actual,types)
    missing=set(r["command"] for r in ROWS)-set(REQUESTS)
    assert not missing, ("commands missing examples",missing)

    print(f"API reference: {len(ROWS)} commands, {sum(map(len,REQUESTS.values()))} request examples, dispatch and generated files checked")


if __name__=="__main__":
    main()
