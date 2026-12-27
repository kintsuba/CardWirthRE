// Example independent JSON Lines v1 client. Node.js standard library only.
// It uses the public API, not Rust types or the inn file format.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline/promises";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve, dirname } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import assert from "node:assert/strict";

const VERSION = 1;
const MAX_LINE = 64 * 1024 * 1024;
const MINIMUM = [
  "hello", "list", "inn_preflight", "inn_get", "scenario_image",
  "start", "choose", "click", "scenario_material"
];
const object = value => value !== null && typeof value === "object" && !Array.isArray(value);
const strings = value => Array.isArray(value) && value.every(x => typeof x === "string");
const own = (o, k) => Object.hasOwn(o, k);

export class EngineError extends Error {
  constructor(message, code, args) {
    super(message);
    this.name = "EngineError";
    this.code = code;
    this.args = args;
  }
}

export class JsonlEngine {
  #child; #exit; #pending; #buffer = Buffer.alloc(0); #poisoned = false; #closed = false;
  #hello; #timeout;
  constructor(executable, {cwd = process.cwd(), timeout = 15000, stderr = "inherit", env = process.env, args = []} = {}) {
    this.#timeout = timeout;
    // The caller selects a trusted executable. Never invoke a shell.
    this.#child = spawn(resolve(executable), args, {cwd, env, stdio: ["pipe", "pipe", stderr], windowsHide: true});
    this.#exit = new Promise(resolve => {
      this.#child.once("close", (code, signal) => {
        if (this.#pending || this.#buffer.length) this.#fail(new Error("Unexpected engine EOF"));
        resolve({ code, signal });
      });
    });
    this.#child.on("error", error => this.#fail(error));
    this.#child.stdin.on("error", error => this.#fail(error));
    this.#child.stdout.on("data", chunk => this.#receive(chunk));
  }
  #fail(error) {
    this.#poisoned = true;
    const pending = this.#pending;
    this.#pending = undefined;
    if (pending) {
      clearTimeout(pending.timer);
      pending.reject(error);
    }
    if (this.#child.exitCode === null) this.#child.kill();
  }
  #receive(chunk) {
    if (this.#poisoned || this.#closed) {
      if (this.#closed && chunk.length) this.#fail(new Error("Unexpected output after EOF"));
      return;
    }
    const data = Buffer.concat([this.#buffer, chunk]);
    let start = 0;
    for (;;) {
      const end = data.indexOf(10, start);
      if (end === -1) break;
      if (end - start > MAX_LINE || !this.#pending) {
        this.#fail(new Error("Oversized or unsolicited engine response"));
        return;
      }
      let reply;
      try {
        // Reject malformed UTF-8 instead of silently inserting replacements.
        reply = JSON.parse(new TextDecoder("utf-8", {fatal: true, ignoreBOM: true}).decode(data.subarray(start, end)));
        if (!object(reply) || reply.version !== VERSION || own(reply, "result") === own(reply, "error"))
          throw new Error("Invalid protocol response envelope");
        if (own(reply, "result") && !object(reply.result)) throw new Error("Invalid engine result");
        if (own(reply, "error") && (
            typeof reply.error !== "string" ||
            (own(reply, "error_code") && typeof reply.error_code !== "string") ||
            (own(reply, "error_args") && !object(reply.error_args))))
          throw new Error("Invalid engine error");
        if (own(reply, "result") && own(reply.result, "phase")) {
          const supported = new Set(["area", "message", "battle", "battle_defeat", "capture_stage",
            "defeat_accepted", "effect_booster_playback", "game_over", "member_selection",
            "skill_learning", "skin_system_cancelled", "skin_system_closed", "suspended", "wait", "finished"]);
          if (!supported.has(reply.result.phase)) throw new Error("Unknown engine phase");
        }
      } catch (error) {
        this.#fail(error);
        return;
      }
      const pending = this.#pending;
      // Exactly one complete response for one request.
      this.#pending = undefined;
      clearTimeout(pending.timer);
      if (own(reply, "error")) pending.reject(new EngineError(reply.error, reply.error_code, reply.error_args));
      else pending.resolve(reply.result);
      start = end + 1;
    }
    this.#buffer = Buffer.from(data.subarray(start));
    if (this.#buffer.length > MAX_LINE || (this.#buffer.length && !this.#pending))
      this.#fail(new Error("Oversized or unsolicited engine output"));
  }
  async request(command, fields = {}, timeout = this.#timeout) {
    if (this.#closed || this.#poisoned || this.#child.exitCode !== null) throw new Error("Engine connection is closed");
    if (this.#pending) throw new Error("Only one request may be in flight");
    if (this.#hello && !this.#hello.commands.includes(command)) throw new Error("Unsupported command: " + command);
    if (command !== "hello" && !this.#hello) throw new Error("Negotiate hello first");
    const line = JSON.stringify({...fields, command, version: VERSION}) + "\n";
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => this.#fail(new Error("Engine response timed out; outcome unknown")), timeout);
      this.#pending = {resolve, reject, timer};
      this.#child.stdin.write(line, "utf8", error => { if (error) this.#fail(error); });
    });
  }
  async negotiate(required = MINIMUM) {
    try {
      const hello = await this.request("hello", {supported_versions: [VERSION], client_capabilities: []});
      if (hello.selected_version !== VERSION || !Array.isArray(hello.protocol_versions) ||
          !hello.protocol_versions.every(Number.isInteger) || !hello.protocol_versions.includes(VERSION) ||
          typeof hello.engine_version !== "string" || !hello.engine_version.trim() ||
          !["commands", "scenario_formats", "capabilities", "selected_capabilities"].every(key => strings(hello[key])) ||
          hello.selected_capabilities.length !== 0)
        throw new Error("Incompatible hello response");
      const missing = required.filter(command => !hello.commands.includes(command));
      if (missing.length) throw new Error("Missing required commands: " + missing.join(", "));
      this.#hello = hello;
      return hello;
    } catch (error) {
      this.#fail(error);
      throw error;
    }
  }
  async close() {
    if (this.#closed) return this.#exit;
    if (this.#pending) this.#fail(new Error("Connection closed during a request"));
    this.#closed = true;
    this.#child.stdin.end();
    let timer;
    try {
      const result = await Promise.race([this.#exit, new Promise(resolve => {
        timer = setTimeout(() => { this.#child.kill(); resolve(null); }, 2000);
      })]);
      return result ?? await this.#exit;
    } finally { clearTimeout(timer); }
  }
}

function options(scene) {
  if (typeof scene.finished !== "boolean") throw new Error("Invalid scene finished flag");
  if (scene.finished === true) return [];
  const kind = scene.phase === "message" ? "choices" : scene.phase === "area" ? "cards" : null;
  if (!kind) throw new Error("This small client cannot display phase: " + scene.phase);
  const choices = scene[kind];
  if (!Array.isArray(choices) || !choices.length || choices.some(c =>
      !object(c) || !Number.isSafeInteger(c.id) || c.id < 0 || typeof c.label !== "string") ||
      new Set(choices.map(c => c.id)).size !== choices.length)
    throw new Error("Invalid scene choices");
  return choices;
}

async function preflight(engine, inn) {
  const result = await engine.request("inn_preflight", {inn_path: inn});
  if (result.compatible !== true || typeof result.revision !== "string" ||
      result.editing !== false || !own(result, "checkpoint") || result.checkpoint !== null)
    throw new Error("This example only opens an idle, compatible inn (no edit or interrupted adventure)");
  return result;
}

function paths(scenario) {
  if (!object(scenario) || typeof scenario.path !== "string" || !scenario.path) throw new Error("Invalid scenario path");
  const fields = {path: scenario.path};
  for (const key of ["archive_member", "archive_revision"])
    if (typeof scenario[key] === "string") fields[key] = scenario[key];
  return fields;
}

export async function play(engine, inn, scenario, select) {
  await preflight(engine, inn);
  const image = await engine.request("scenario_image", paths(scenario));
  if (!Array.isArray(image.image)) throw new Error("Invalid scenario image response");
  let scene = await engine.request("start", {inn_path: inn, ...paths(scenario)}, 90000);
  for (let steps = 0; scene.finished !== true; steps++) {
    if (steps > 1000) throw new Error("Example client step limit reached");
    const available = options(scene);
    if (scene.phase === "message") console.log(scene.message);
    // The ID comes from the engine, not from the row index.
    const id = await select(scene, available, steps);
    if (!available.some(item => item.id === id)) throw new Error("Unknown choice ID");
    scene = await engine.request(scene.phase === "message" ? "choose" : "click", {id}, 90000);
  }
  // A terminal response is not necessarily a successful return to the inn.
  // Defeat requires explicit player confirmation in full clients; this sample
  // never sends accept_defeat or claims that an uncommitted result was saved.
  if (scene.phase === "game_over" || scene.phase === "battle_defeat")
    throw new Error("ゲームオーバー：敗北を確定せず、宿に保存しないで終了します。");
  if ((scene.phase !== undefined && scene.phase !== "finished") || scene.inn_saved !== true)
    throw new Error("宿への保存を確認できないため終了します。");
  return scene;
}

const fixture = join(dirname(fileURLToPath(import.meta.url)), "Scenario", "検証用", "イベントと画面", "API接続確認");

async function demo(executable) {
  // mkdtemp creates a fresh inn and cache; no real user's save is opened.
  const scratch = await mkdtemp(join(tmpdir(), "cwre-jsonl-"));
  const inn = join(scratch, "通信確認の宿.json");
  let engine;
  try {
    engine = new JsonlEngine(executable, {env: {...process.env, CARDWIRTHRE_CATALOG_CACHE: join(scratch, "catalog.sqlite3")}});
    const hello = await engine.negotiate([...MINIMUM, "inn_create", "inn_add_member"]);
    assert(hello.scenario_formats.includes("WSN"));
    const created = await engine.request("inn_create", {inn_path: inn, name: "通信確認の宿"});
    await engine.request("inn_add_member", {inn_path: inn, name: "通信確認の冒険者", revision: created.revision});
    const before = await readFile(inn);
    await preflight(engine, inn);
    assert.deepEqual(await readFile(inn), before, "preflight must not modify the inn");
    const listed = await engine.request("list", {directory: fixture, inn_path: inn});
    assert(Array.isArray(listed.scenarios));
    const scenario = listed.scenarios.find(s => s.title === "API接続確認");
    assert(scenario && scenario.requirements_met === true);
    const poster = await engine.request("scenario_image", paths(scenario));
    assert(poster.image.length > 0);
    const expected = ["引き受けます", "依頼を完了"];
    const finished = await play(engine, inn, scenario, async (scene, available, step) => {
      if (step === 0) {
        const material = await engine.request("scenario_material", {path: "Material/marker.bmp", kind: "image"});
        assert.deepEqual(Buffer.from(material.image), Buffer.from(poster.image));
        await assert.rejects(engine.request("choose", {id: 999999}), EngineError);
      }
      const choice = available.find(item => item.label === expected[step]);
      assert(choice, "expected choice: " + expected[step]);
      console.log("> " + choice.label);
      return choice.id;
    });
    assert.equal(finished.inn_saved, true);
    const saved = await engine.request("inn_get", {inn_path: inn});
    assert.equal(saved.members[0].name, "通信確認の冒険者");
    assert.equal(saved.has_checkpoint, false);
    assert.notDeepEqual(await readFile(inn), before, "completed scenario persisted");
    const exit = await engine.close();
    assert.equal(exit.code, 0);
    console.log("JSON Lines v1: 接続・宿作成・受注・会話選択・帰宿・EOF OK");
  } finally {
    if (engine) await engine.close();
    await rm(scratch, {recursive: true, force: true});
  }
}

async function interactive(executable, inn, directory) {
  const engine = new JsonlEngine(executable);
  const terminal = createInterface({input: process.stdin, output: process.stdout});
  try {
    const hello = await engine.negotiate();
    await preflight(engine, inn);
    const listed = await engine.request("list", {directory, inn_path: inn});
    const candidates = listed.scenarios.filter(s => !s.error && s.requirements_met !== false && hello.scenario_formats.includes(s.format));
    if (!candidates.length) throw new Error("遊べる作品がありません");
    candidates.forEach((s, i) => console.log(i + ": " + s.title));
    const input = (await terminal.question("作品の番号: ")).trim();
    if (!/^\d+$/.test(input)) throw new Error("作品の番号が不正です");
    const index = Number(input);
    const scenario = candidates[index];
    if (!Number.isInteger(index) || !scenario) throw new Error("作品を選択できません");
    await play(engine, inn, scenario, async (_scene, available) => {
      available.forEach(item => console.log(item.id + ": " + item.label));
      const input = (await terminal.question("選択肢のID: ")).trim();
      if (!/^\d+$/.test(input)) throw new Error("選択肢のIDが不正です");
      return Number(input);
    });
    console.log("帰宿しました。");
  } finally { terminal.close(); await engine.close(); }
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) {
  try {
    const [mode, executable, inn, directory, ...extra] = process.argv.slice(2);
    if (mode === "--demo" && executable && !inn) await demo(executable);
    else if (mode === "--play" && executable && inn && directory && !extra.length)
      await interactive(executable, resolve(inn), resolve(directory));
    else {
      console.error("使い方: node clients/jsonl-client.mjs --demo <RE実行ファイル>\n" +
        "または: node clients/jsonl-client.mjs --play <RE実行ファイル> <宿.json> <シナリオフォルダー>");
      process.exitCode = 2;
    }
  } catch (error) {
    console.error(error.code ? error.code + ": " + error.message : error.message);
    process.exitCode = 1;
  }
}
