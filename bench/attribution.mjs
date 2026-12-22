#!/usr/bin/env node
/**
 * Reproducible attribution benchmark suite for LLP 0029 (`ibex-ssa` dual-driver AOT / JIT).
 *
 * Measures:
 *   1. `micro-s2a`: isolated S2a hot-loop primitives (`charCodeAt`, `mixHash`, `slice+Set.has`,
 *      `alloc_obj2_push`, `appendDelta`, `try_json_parse`) on `ibex3` interp, optional `full AOT`,
 *      and `bun`.
 *   2. `j4-schema`: schema-validator closure-inlining + allocation-sinking canonical workload.
 *   3. `s2a-split`: real `bench/coding-harness/core/` `AnthropicStreamAssembler` +
 *      `StreamingMarkdownRenderer` + `highlightCodeLine` split across JSON.parse vs JS stages.
 *   4. `real-apps`: optional JS-vs-Native CPU-profile attribution + wall-time summary across the
 *      10 cached real-world apps (`~/.cache/ibex3-real-apps/work/*.{bundle.mjs,ibc}`).
 *
 * Usage:
 *   node bench/attribution.mjs --optimizer spatial|prettier --bundle APP.mjs --out NEW_DIR --runtime RELEASE.a --census DIAGNOSTIC.a [--samples 7] [--bun]
 *   node bench/attribution.mjs [--samples 5] [--bun] [--aot] [--real-apps] [--json out.json]
 */

import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { runInNewContext } from 'node:vm';
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const IBEX3 = process.env.IBEX3_BIN || join(ROOT, 'target/release/ibex3');
const IBEX3C = process.env.IBEX3C_BIN || join(ROOT, 'target/release/ibex3c');
const BUN_BIN = process.env.BUN_BIN
  || (existsSync(join(homedir(), '.bun-1.4.5/bin/bun'))
    ? join(homedir(), '.bun-1.4.5/bin/bun')
    : 'bun');
const REAL_APPS_WORK = join(homedir(), '.cache', 'ibex3-real-apps', 'work');
const WORK = join(tmpdir(), 'ibex3-llp0029-attribution');

const args = process.argv.slice(2);
if (args[0] === '--optimizer') {
  investigate(args.slice(1));
  process.exit(0);
}
let samples = 5;
let runBun = false;
let runAot = false;
let runRealApps = false;
let jsonOut = null;

for (let i = 0; i < args.length; i++) {
  const a = args[i];
  if (a === '--samples') samples = Math.max(1, Number(args[++i] || 5));
  else if (a === '--bun') runBun = true;
  else if (a === '--aot') runAot = true;
  else if (a === '--real-apps') runRealApps = true;
  else if (a === '--json') jsonOut = args[++i];
}

if (!existsSync(IBEX3) || !existsSync(IBEX3C)) {
  console.error('Missing release binaries. Run: cargo build --release -p ibex-cli --features inspect -p ibex-compiler-cli -p ibex-aot-rt');
  process.exit(1);
}

mkdirSync(WORK, { recursive: true });

function median(arr) {
  const s = [...arr].sort((a, b) => a - b);
  const m = Math.floor(s.length / 2);
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
}

function runTimedMs(cmd, cmdArgs) {
  const t0 = performance.now();
  const out = execFileSync(cmd, cmdArgs, { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  return { ms: performance.now() - t0, stdout: out.trim() };
}

function compileIbc(srcPath, ibcPath) {
  execFileSync(IBEX3C, [srcPath, '-o', ibcPath], { stdio: 'inherit' });
}

function compileFullAot(srcPath, aotPath) {
  const t0 = performance.now();
  execFileSync(IBEX3C, [srcPath, '--aot', '-o', aotPath], { stdio: 'inherit' });
  return performance.now() - t0;
}

const MICRO_S2A_SRC = `"use strict";
const sampleCode = [
  "\`\`\`ts\\n",
  "export function highlightToken(src: string, idx: number): number {\\n",
  "  // scan identifier or numeric literal\\n",
  "  let h = 2166136261 | 0;\\n",
  "  for (let i = idx; i < src.length; i++) {\\n",
  "    const c = src.charCodeAt(i);\\n",
  "    if (c === 34 || c === 39) return h;\\n",
  "    h = Math.imul(h ^ c, 16777619) | 0;\\n",
  "  }\\n",
  "  return h;\\n",
  "}\\n",
  "\`\`\`\\n",
  "Summary: checked **12 files** and \`validateSchema\` passed cleanly.\\n",
];
const TS_KEYWORDS = new Set([
  "import", "export", "from", "const", "let", "var", "function", "return", "if", "else",
  "for", "while", "switch", "case", "break", "continue", "async", "await", "try", "catch",
  "finally", "throw", "new", "class", "interface", "type", "extends", "implements", "typeof",
  "true", "false", "null", "undefined", "void", "number", "string", "boolean", "fn", "pub",
  "struct", "enum", "match", "impl", "use", "mut",
]);
function bench(name, fn) {
  const t0 = Date.now();
  const r = fn();
  return [name, Date.now() - t0, r];
}
const r1 = bench("charCodeAt_800k", () => {
  let s = 0;
  for (let k = 0; k < 20000; k++) {
    const line = sampleCode[k % sampleCode.length];
    for (let i = 0; i < line.length; i++) s += line.charCodeAt(i);
  }
  return s;
});
const r2 = bench("mixHash_25k", () => {
  let h = 2166136261 | 0;
  for (let k = 0; k < 25000; k++) {
    const s = sampleCode[k % sampleCode.length];
    const step = s.length > 64 ? 4 : 1;
    for (let i = 0; i < s.length; i += step) h = Math.imul(h ^ s.charCodeAt(i), 16777619) | 0;
  }
  return h;
});
const r3 = bench("slice_set_has_200k", () => {
  let hits = 0;
  const line = sampleCode[1];
  for (let k = 0; k < 200000; k++) {
    const w = line.slice(0, 6);
    if (TS_KEYWORDS.has(w)) hits++;
  }
  return hits;
});
const r4 = bench("alloc_obj2_push_200k", () => {
  let tot = 0;
  const line = sampleCode[1];
  for (let k = 0; k < 20000; k++) {
    const spans = [];
    for (let j = 0; j < 10; j++) spans.push({ text: line, style: j });
    tot += spans.length;
  }
  return tot;
});
const r5 = bench("appendDelta_str_20k", () => {
  let partial = "";
  let lines = 0;
  for (let k = 0; k < 20000; k++) {
    partial += sampleCode[k % sampleCode.length];
    let nl = partial.indexOf("\\n");
    while (nl !== -1) {
      const raw = partial.slice(0, nl);
      partial = partial.slice(nl + 1);
      lines += raw.length;
      nl = partial.indexOf("\\n");
    }
  }
  return lines;
});
const p = JSON.stringify({ type: "content_block_delta", delta: { type: "text_delta", text: sampleCode[1] } });
const r6 = bench("try_json_parse_25k", () => {
  let c = 0;
  for (let k = 0; k < 25000; k++) {
    try {
      const ev = JSON.parse(p);
      if (ev.type === "content_block_delta") c += ev.delta.text.length;
    } catch {}
  }
  return c;
});
console.log(JSON.stringify([r1, r2, r3, r4, r5, r6]));
`;

const J4_SCHEMA_SRC = `"use strict";
function vStr(min, max) {
  return (v, path) => {
    if (typeof v !== "string" || v.length < min || v.length > max) return { ok: false, path };
    return { ok: true, value: v };
  };
}
function vNum(min, max) {
  return (v, path) => {
    if (typeof v !== "number" || v < min || v > max) return { ok: false, path };
    return { ok: true, value: v };
  };
}
function vBool() {
  return (v, path) => {
    if (typeof v !== "boolean") return { ok: false, path };
    return { ok: true, value: v };
  };
}
function vObj(shape) {
  const keys = Object.keys(shape);
  return (v, path) => {
    if (typeof v !== "object" || v === null) return { ok: false, path };
    const out = {};
    for (let i = 0; i < keys.length; i++) {
      const k = keys[i];
      const r = shape[k](v[k], path + "." + k);
      if (!r.ok) return r;
      out[k] = r.value;
    }
    return { ok: true, value: out };
  };
}
const Schema = vObj({
  id: vNum(0, 1000000),
  name: vStr(3, 64),
  active: vBool(),
  meta: vObj({ platform: vNum(1, 16), minute: vNum(0, 59), code: vStr(2, 16) }),
});
const RECORDS = new Array(10000);
for (let i = 0; i < 10000; i++) {
  RECORDS[i] = {
    id: i,
    name: "train_" + i,
    active: (i & 1) === 0,
    meta: { platform: (i & 7) + 1, minute: i % 60, code: "CT" + (i & 15) },
  };
}
const t0 = Date.now();
let okCount = 0;
let idSum = 0;
for (let i = 0; i < RECORDS.length; i++) {
  const r = Schema(RECORDS[i], "root");
  if (r.ok) {
    okCount++;
    idSum += r.value.id + r.value.meta.platform;
  }
}
console.log(JSON.stringify({ ms: Date.now() - t0, checksum: okCount * 100000000 + idSum }));
`;

const S2A_SPLIT_SRC = `
import { AnthropicStreamAssembler } from ${JSON.stringify(join(ROOT, 'bench/coding-harness/core/anthropic_stream.ts'))};
import { StreamingMarkdownRenderer, highlightCodeLine } from ${JSON.stringify(join(ROOT, 'bench/coding-harness/core/markdown_tui.ts'))};

const payloads = [];
const sampleCode = [
  "\`\`\`ts\\n",
  "export function highlightToken(src: string, idx: number): number {\\n",
  "  // scan identifier or numeric literal\\n",
  "  let h = 2166136261 | 0;\\n",
  "  for (let i = idx; i < src.length; i++) {\\n",
  "    const c = src.charCodeAt(i);\\n",
  "    if (c === 34 || c === 39) return h;\\n",
  "    h = Math.imul(h ^ c, 16777619) | 0;\\n",
  "  }\\n",
  "  return h;\\n",
  "}\\n",
  "\`\`\`\\n",
  "Summary: checked **12 files** and \`validateSchema\` passed cleanly.\\n",
];
for (let i = 0; i < 25000; i++) {
  const m = i % 25;
  if (m === 0) {
    payloads.push(JSON.stringify({ type: "content_block_start", content_block: { type: "tool_use", id: "toolu_" + i, name: "Read" } }));
  } else if (m === 1) {
    payloads.push(JSON.stringify({ type: "content_block_delta", delta: { type: "input_json_delta", partial_json: '{"file_path":"/src/app_' + i + '.ts",' } }));
  } else if (m === 2) {
    payloads.push(JSON.stringify({ type: "content_block_delta", delta: { type: "input_json_delta", partial_json: '"offset":1,"limit":200}' } }));
  } else if (m === 3) {
    payloads.push(JSON.stringify({ type: "content_block_stop" }));
  } else if (m % 5 === 0) {
    payloads.push(JSON.stringify({ type: "content_block_delta", delta: { type: "thinking_delta", thinking: "Inspecting module graph edge #" + i + " for cycle safety." } }));
  } else {
    payloads.push(JSON.stringify({ type: "content_block_delta", delta: { type: "text_delta", text: sampleCode[i % sampleCode.length] } }));
  }
}
let t0 = Date.now();
let cnt = 0;
for (let i = 0; i < payloads.length; i++) { const o = JSON.parse(payloads[i]); if (o.type) cnt++; }
const jsonParseMs = Date.now() - t0;

t0 = Date.now();
const asm = new AnthropicStreamAssembler();
const texts = [];
for (let i = 0; i < payloads.length; i++) {
  const txt = asm.feedDataPayload(payloads[i]);
  if (txt) texts.push(txt);
}
const asmMs = Date.now() - t0;

t0 = Date.now();
const md = new StreamingMarkdownRenderer();
for (let i = 0; i < texts.length; i++) md.appendDelta(texts[i]);
md.flush();
const mdMs = Date.now() - t0;

t0 = Date.now();
let spans = 0;
for (let i = 0; i < 20000; i++) spans += highlightCodeLine(sampleCode[i % sampleCode.length], "ts").length;
const hlMs = Date.now() - t0;

console.log(JSON.stringify({ jsonParseMs, asmMs, mdMs, hlMs, totalAsmPlusMd: asmMs + mdMs, cnt, lines: md.lines.length, spans }));
`;

const microJs = join(WORK, 'micro_s2a.js');
const microIbc = join(WORK, 'micro_s2a.ibc');
const j4Js = join(WORK, 'j4_schema.js');
const j4Ibc = join(WORK, 'j4_schema.ibc');
const s2aTs = join(WORK, 's2a_split.ts');
const s2aBundle = join(WORK, 's2a_split.bundle.mjs');
const s2aIbc = join(WORK, 's2a_split.ibc');

writeFileSync(microJs, MICRO_S2A_SRC);
writeFileSync(j4Js, J4_SCHEMA_SRC);
writeFileSync(s2aTs, S2A_SPLIT_SRC);

compileIbc(microJs, microIbc);
compileIbc(j4Js, j4Ibc);

const hasS2a = existsSync(join(ROOT, 'bench/coding-harness/core/anthropic_stream.ts'));
if (hasS2a) {
  const b = spawnSync(BUN_BIN, ['build', s2aTs, '--outfile', s2aBundle, '--target=browser'], { stdio: 'inherit' });
  if (b.status === 0) compileIbc(s2aBundle, s2aIbc);
}

const results = { host: `${process.platform}/${process.arch}`, samples, microS2a: {}, j4Schema: {}, s2aSplit: {}, realApps: {} };

function measureMicro(label, cmd, cmdArgs) {
  const byKey = new Map();
  let checksums = null;
  for (let i = 0; i < samples; i++) {
    const { stdout } = runTimedMs(cmd, cmdArgs);
    const rows = JSON.parse(stdout.split('\n').pop());
    if (!checksums) checksums = Object.fromEntries(rows.map(([k, , v]) => [k, v]));
    for (const [k, ms, v] of rows) {
      if (v !== checksums[k]) throw new Error(`checksum mismatch in ${label}/${k}: ${v} != ${checksums[k]}`);
      if (!byKey.has(k)) byKey.set(k, []);
      byKey.get(k).push(ms);
    }
  }
  const med = {};
  for (const [k, vals] of byKey.entries()) med[k] = median(vals);
  results.microS2a[label] = med;
  return checksums;
}

const microChecks = measureMicro('ibex3_interp', IBEX3, [microIbc]);
if (runAot) {
  const aotBin = join(WORK, 'micro_s2a.aot');
  results.microS2a.aotCompileMs = Math.round(compileFullAot(microJs, aotBin));
  measureMicro('ibex3_full_aot', aotBin, []);
}
if (runBun) {
  const bunChecks = measureMicro('bun', BUN_BIN, [microJs]);
  for (const k of Object.keys(microChecks)) {
    if (bunChecks[k] !== microChecks[k]) throw new Error(`Bun parity mismatch on ${k}`);
  }
}

function measureJ4(label, cmd, cmdArgs) {
  const wall = [];
  const inner = [];
  let chk = null;
  for (let i = 0; i < samples; i++) {
    const r = runTimedMs(cmd, cmdArgs);
    const parsed = JSON.parse(r.stdout.split('\n').pop());
    if (chk === null) chk = parsed.checksum;
    else if (parsed.checksum !== chk) throw new Error(`j4 checksum drift in ${label}`);
    wall.push(Number(r.ms.toFixed(2)));
    inner.push(parsed.ms);
  }
  results.j4Schema[label] = { innerMs: median(inner), wallMs: Number(median(wall).toFixed(2)), checksum: chk };
}

measureJ4('ibex3_interp', IBEX3, [j4Ibc]);
if (runAot) {
  const aotBin = join(WORK, 'j4_schema.aot');
  results.j4Schema.aotCompileMs = Math.round(compileFullAot(j4Js, aotBin));
  measureJ4('ibex3_full_aot', aotBin, []);
}
if (runBun) measureJ4('bun', BUN_BIN, [j4Js]);

if (existsSync(s2aIbc)) {
  function measureS2a(label, cmd, cmdArgs) {
    const keys = ['jsonParseMs', 'asmMs', 'mdMs', 'hlMs', 'totalAsmPlusMd'];
    const buckets = Object.fromEntries(keys.map((k) => [k, []]));
    for (let i = 0; i < samples; i++) {
      const { stdout } = runTimedMs(cmd, cmdArgs);
      const parsed = JSON.parse(stdout.split('\n').pop());
      for (const k of keys) buckets[k].push(parsed[k]);
    }
    results.s2aSplit[label] = Object.fromEntries(keys.map((k) => [k, median(buckets[k])]));
  }
  measureS2a('ibex3_interp', IBEX3, [s2aIbc]);
  if (runAot) {
    const aotBin = join(WORK, 's2a_split.aot');
    results.s2aSplit.aotCompileMs = Math.round(compileFullAot(s2aBundle, aotBin));
    measureS2a('ibex3_full_aot', aotBin, []);
  }
  if (runBun) measureS2a('bun', BUN_BIN, [s2aBundle]);
}

if (runRealApps && existsSync(REAL_APPS_WORK)) {
  const apps = [
    'react-tsx-native', 'react-dom-ssr', 'edge-api-hono', 'graphql-engine',
    'search-etl-minisearch', 'css-linter-postcss', 'prettier-format-js',
    'protocols-msgpack-xml-csv', 'spatial-delaunay-rbush', 'async-sse-pipeline',
  ];
  for (const app of apps) {
    const ibc = join(REAL_APPS_WORK, `${app}.ibc`);
    const bundle = join(REAL_APPS_WORK, `${app}.bundle.mjs`);
    if (!existsSync(ibc)) continue;
    const ibexMs = [];
    let check = '';
    for (let i = 0; i < samples; i++) {
      const { stdout } = runTimedMs(IBEX3, [ibc]);
      const parsed = JSON.parse(stdout.split('\n').pop());
      ibexMs.push(parsed.ms);
      check = parsed.check;
    }
    const entry = { ibex3Ms: median(ibexMs), check };
    const profPath = join(WORK, `${app}.cpuprofile`);
    const profRun = spawnSync(IBEX3, ['--cpu-profile', profPath, ibc], { encoding: 'utf8' });
    if (profRun.status === 0 && existsSync(profPath)) {
      // Forward-interval V8 `.cpuprofile` convention (`ibex-inspect/src/profiler.rs`):
      // duration(samples[i]) = timeDeltas[i + 1] (and final interval ends at endTime).
      const prof = JSON.parse(readFileSync(profPath, 'utf8'));
      const byId = new Map((prof.nodes || []).map((n) => [n.id, n]));
      let jsUs = 0;
      let natUs = 0;
      const samps = prof.samples || [];
      const deltas = prof.timeDeltas || [];
      let sumD = 0;
      for (const d of deltas) sumD += d || 0;
      const tailUs = Math.max(0, ((prof.endTime || 0) - (prof.startTime || 0)) - sumD);
      for (let si = 0; si < samps.length; si++) {
        const n = byId.get(samps[si]);
        const dt = (si + 1 < deltas.length) ? (deltas[si + 1] || 0) : tailUs;
        if ((n?.callFrame?.url || '') === '[native]') natUs += dt;
        else jsUs += dt;
      }
      const totUs = jsUs + natUs;
      if (totUs > 0) {
        entry.jsPct = Number(((100 * jsUs) / totUs).toFixed(1));
        entry.nativePct = Number(((100 * natUs) / totUs).toFixed(1));
      }
    }
    if (runBun && existsSync(bundle)) {
      const bunMs = [];
      for (let i = 0; i < samples; i++) {
        const { stdout } = runTimedMs(BUN_BIN, [bundle]);
        const parsed = JSON.parse(stdout.split('\n').pop());
        if (parsed.check !== check) throw new Error(`real-app parity mismatch on ${app}`);
        bunMs.push(parsed.ms);
      }
      entry.bunMs = median(bunMs);
    }
    results.realApps[app] = entry;
  }
}

console.log(JSON.stringify(results, null, 2));
if (jsonOut) writeFileSync(jsonOut, JSON.stringify(results, null, 2) + '\n');


// @ref LLP 0037.000#19 — compare identical JS inputs against a separately
// compiled reference and keep enough evidence to inspect each decision.
function investigate(argv) {
  const usage = 'node bench/attribution.mjs --optimizer spatial|prettier --bundle APP.mjs --out NEW_DIR --runtime RELEASE.a --census DIAGNOSTIC.a [--samples 7] [--bun]';
  const [name, ...rest] = argv;
  const prepare = name === 'spatial' ? prepareSpatial : name === 'prettier' ? preparePrettier : null;
  const options = {};
  for (let i = 0; i < rest.length; i++) {
    const arg = rest[i];
    if (arg === '--bun') options.bun = true;
    else if (['--bundle', '--out', '--runtime', '--census', '--samples'].includes(arg) && rest[i + 1])
      options[arg.slice(2)] = rest[++i];
    else throw Error(usage);
  }
  const rounds = Number(options.samples ?? 7);
  if (!prepare || !options.out || !options.bundle || !options.runtime || !options.census ||
      !Number.isSafeInteger(rounds) || rounds <= 0) throw Error(usage);
  if (process.platform !== 'darwin' || process.arch !== 'arm64')
    throw Error('These counters and the disassembly require macOS arm64');
  const dir = resolve(options.out);
  const compiler = resolve(IBEX3C);
  const runtime = resolve(options.runtime), diagnostic = resolve(options.census);
  const bundle = resolve(options.bundle);
  const sha = path => createHash('sha256').update(readFileSync(path)).digest('hex');
  const inputs = { compiler: sha(compiler), runtime: sha(runtime), diagnostic: sha(diagnostic), bundle: sha(bundle) };
  assert.notEqual(inputs.runtime, inputs.diagnostic, 'Keep instrumentation out of the timed build');
  mkdirSync(dir); // Never combine profiles, code or counters from different runs.
  const file = key => join(dir, key);
  const write = (key, value) => writeFileSync(file(key), value);
  const json = (key, obj) => write(key, JSON.stringify(obj, null, 2) + '\n');
  const load = key => JSON.parse(readFileSync(file(key), 'utf8'));
  // Both preparations run code from the supplied application. Use a trusted local bundle.
  write('application.mjs', readFileSync(bundle));
  const path = prepare(file('application.mjs'), dir);
  for (const cpp of name === 'spatial' ? ['find.cpp', 'main.cpp'] : ['native.cpp'])
    write(cpp, readFileSync(join(ROOT, 'bench', 'optimizer', name, cpp)));
  const delta = path.high - path.low;
  assert(delta > 0 && inputs.bundle === path.bundleSha256);
  const env = { ...process.env, LC_ALL: 'C' };
  for (const k of Object.keys(env)) if (k.startsWith('IBEX_')) delete env[k];
  function run(cmd, args, extra = {}) {
    const child = spawnSync(cmd, args, { cwd: dir, env: { ...env, ...extra }, encoding: 'utf8',
      timeout: 120000, maxBuffer: 64 << 20 });
    if (child.status !== 0) throw Error(`${cmd} ${args.join(' ')} failed\n${child.error ?? child.stderr}`);
    return child;
  }
  const bun = process.env.BUN_BIN || 'bun';
  const meta = { inputs, path, rounds, delta, compiler, runtime, diagnostic, bundle, node: process.version,
    clang: run('clang++', ['--version']).stdout.split('\n')[0],
    bun: options.bun ? run(bun, ['--revision']).stdout.trim() : null, builds: {}, runs: [] };
  const variants = { selected: {}, baseline: {}, recovery: { IBEX_AOT_RECOVERY: '1' } };
  const tags = ['native', ...Object.keys(variants)];
  if (options.bun) tags.push('bun');
  const levels = ['low', 'high'];
  const expected = {};
  json('none.json', []);
  for (const level of levels) {
    const src = level + '.mjs';
    const answer = expected[level] = run(process.execPath, [src]).stdout;
    assert.equal(run('./' + level + '.native', []).stdout, answer);
    write(level + '.native.asm', run('otool', ['-tvV', level + '.native']).stdout);
    const levelInfo = meta.builds[level] = { source: sha(file(src)), answer, native: sha(file(level + '.native')) };
    if (options.bun) {
      const result = run(bun, ['build', '--compile', '--aot', src, '--outfile', level + '.bun']);
      write(level + '.bun.log', result.stdout + result.stderr);
      assert.equal(run('./' + level + '.bun', []).stdout, answer);
      levelInfo.bun = sha(file(level + '.bun'));
    }
    let reference;
    for (const [tag, switches] of Object.entries({ vm: {}, ...variants })) {
      const key = level + '.' + tag, obj = key + '.o', trace = key + '.ssa';
      const pick = tag === 'selected' ? [] : ['--aot-select', tag === 'vm' ? 'none.json' : 'all'];
      const ibc = tag === 'vm' ? ['-o', level + '.ibc'] : [];
      run(compiler, [src, ...pick, ...ibc, '--emit-obj', obj, '--aot-inspect', trace], switches);
      const report = load(trace + '/index.json');
      assert.equal(report.objectSha256, sha(file(obj)));
      assert.equal(report.ibcSha256, sha(file(level + '.ibc')));
      const entries = report.functions.filter(f => f.emitted);
      if (tag === 'vm') assert.equal(entries.length, 0);
      else if (tag !== 'selected') for (const target of path.functions)
        assert(entries.some(f => f.name === target), 'missing target ' + target);
      const link = (lib, exe) => run('clang', [obj, lib, '-Wl,-dead_strip', '-o', exe]);
      link(runtime, key);
      if (tag !== 'vm') link(diagnostic, key + '.diag');
      const stats = {};
      for (const [mode, flags] of [['normal', []], ['stepped', ['--step-fuel', '4096']]]) {
        const r = run('./' + key, ['--print-fuel', ...flags]);
        assert.equal(r.stdout, answer);
        assert(!r.stderr.includes('IBEX_AOT_SUMMARY'), 'timed runtime includes the census');
        const count = r.stderr.match(/^fuel_spent=(\d+)$/m);
        assert(count, 'missing fuel count');
        stats[mode] = Number(count[1]);
        if (flags.length) {
          const pauses = r.stderr.match(/^pauses=(\d+)$/m);
          assert(pauses && Number(pauses[1]) > 0, 'step run never paused');
          stats.pauses = Number(pauses[1]);
        }
      }
      assert.equal(stats.normal, stats.stepped, 'stepping changed fuel');
      const row = levelInfo[tag] = { selection: pick.at(-1) ?? 'default', ibc: report.ibcSha256, object: report.objectSha256, switches, fuel: stats,
        text: entries.reduce((n, f) => n + f.textBytes, 0) };
      if (tag === 'vm') { reference = row; continue; }
      assert.equal(row.ibc, reference.ibc);
      assert.deepEqual(row.fuel, reference.fuel, 'selection changed fuel');
      const diagnosticRun = run('./' + key + '.diag', ['--print-fuel', '--stats']);
      assert.equal(diagnosticRun.stdout, answer);
      const log = diagnosticRun.stderr;
      assert(log.includes('IBEX_AOT_SUMMARY '), 'pass an aot-census runtime as --census');
      assert.equal(Number(log.match(/^fuel_spent=(\d+)$/m)?.[1]), stats.normal);
      write(key + '.log', log);
      const rows = type => log.split('\n').filter(line => line.startsWith(type + ' '))
        .map(line => JSON.parse(line.slice(type.length + 1)));
      const counts = rows('IBEX_AOT_CENSUS'), exits = rows('IBEX_AOT_EXIT');
      const asm = run('otool', ['-tvV', obj]).stdout;
      write(key + '.asm', asm);
      row.functions = [];
      row.declinedTargets = report.functions.filter(f => path.functions.includes(f.name) && !f.emitted);
      row.runtimeStats = Object.fromEntries([...(log.match(/^stats:.*$/m)?.[0] ?? '').matchAll(/(\w+)=(\d+)/g)]
        .map(([,k,v]) => [k, Number(v)]));
      for (const { fnId, name } of entries) {
        const ir = load(trace + '/' + fnId + '.json');
        const observed = counts.find(c => c.module_id === 0 && c.fn_id === fnId);
        const sites = exits.filter(c => c.module_id === 0 && c.fn_id === fnId).sort((a,b) => b.hits - a.hits);
        assert.equal(sites.reduce((n, s) => n + s.hits, 0), observed?.exits ?? 0, 'incomplete exit census');
        const live = ir.recovery.filter(m => m.referenced);
        const recipes = {};
        for (const e of ir.exits) for (const [, kind] of e.recipes)
          recipes[kind] = (recipes[kind] ?? 0) + 1;
        const symbol = '_ibex_ssa_fn_' + fnId + ':';
        const body = asm.split(symbol)[1]?.split(/\n_ibex_ssa_fn_\d+:/)[0] ?? '';
        const staticMemoryOps = body ? (body.match(/^[0-9a-f]+\s+(?:ld|st)\w+\s/gm) ?? []).length : null;
        const opportunities = [];
        if (sites.length) opportunities.push(`Trace the ${sites[0].op} exit at PC ${sites[0].pc} (${sites[0].hits} hits)`);
        if (observed?.completed) opportunities.push('Compare the successful path with the native reference');
        if (ir.rootSlots) opportunities.push('Check which roots must survive calls and moving GC');
        row.functions.push({ fnId, name, observed, sites, recipes, symbol, staticMemoryOps, opportunities,
          file: trace + '/' + fnId + '.json', maps: live.length, hot: ir.hotBytes, cold: ir.coldBytes });
      }
    }
  }
  // Deduplicate by emitted bytes at both sizes, before timing. Retain the
  // reports for every policy, including the reason a target was skipped.
  meta.aliases = {};
  for (const tag of Object.keys(variants)) {
    const same = Object.keys(variants).find(other =>
      levels.every(level => meta.builds[level][tag].object === meta.builds[level][other].object));
    if (same !== tag) {
      meta.aliases[tag] = same;
      tags.splice(tags.indexOf(tag), 1);
    }
  }
  json('verified.json', meta);
  // Each pair repeats setup, varying only the number of trips through the target.
  // Do not include the diagnostic process or native trace in timed samples.
  function measure(level, tag) {
    const before = process.hrtime.bigint();
    const p = run('/usr/bin/time', ['-l', './' + level + '.' + tag]);
    const ns = Number(process.hrtime.bigint() - before);
    assert.equal(p.stdout, expected[level]);
    const counter = key => {
      const value = Number(p.stderr.match(new RegExp('([0-9]+)\\s+' + key))?.[1]);
      assert(Number.isSafeInteger(value) && value > 0, 'missing counter ' + key);
      return value;
    };
    return { ns, instructions: counter('instructions retired'), cycles: counter('cycles elapsed'),
      peakBytes: counter('peak memory footprint') };
  }
  for (let i = 0; i < rounds; i++) {
    const order = tags.slice(i % tags.length).concat(tags.slice(0, i % tags.length));
    const block = {};
    for (const tag of order) {
      const pair = block[tag] = {};
      for (const level of (i % 2 ? ['high', 'low'] : levels)) pair[level] = measure(level, tag);
    }
    meta.runs.push(block);
  }
  meta.perOperation = {};
  for (const tag of tags) {
    const summary = meta.perOperation[tag] = {};
    for (const metric of ['instructions','cycles','ns']) {
      const values = meta.runs.map(r => (r[tag].high[metric] - r[tag].low[metric]) / delta);
      summary[metric] = { median: median(values), min: Math.min(...values), max: Math.max(...values) };
    }
  }
  // Recommendations are for follow-up experiments only. Use independent inputs
  // before promoting a policy. The two replay sizes share one input distribution.
  const policies = Object.keys(variants).filter(tag => !meta.aliases[tag]);
  meta.screen = policies.map(tag => {
    const m = meta.perOperation[tag];
    const candidate = { tag, textBytes: meta.builds.high[tag].text };
    candidate.dominatedBy = policies.filter(other => {
      const a = meta.perOperation[other];
      return ['instructions', 'cycles', 'ns'].every(key => a[key].median > 0 && a[key].median < m[key].median)
        && meta.builds.high[other].text <= candidate.textBytes;
    });
    return candidate;
  });
  meta.limitations = ['Wall time includes process launch and measurement overhead before subtraction.',
    'Peak footprint and static memory instructions are not allocation or memory traffic counters.',
    'Eligibility and timings cover only these two replay sizes. No production policy is promoted.'];
  meta.allocations = null;
  meta.memoryTraffic = null;
  meta.identicalCandidate = levels.every(k => meta.builds[k].baseline.object === meta.builds[k].recovery.object);
  json('results.json', meta);
  console.log(JSON.stringify({ path: path.name, unit: path.unit, dir,
    aliases: meta.aliases, screen: meta.screen, perOperation: meta.perOperation }, null, 2));
}

// @ref LLP 0037.000#19 — freeze the graph once and count edges only in a separate validation pass.
function prepareSpatial(bundle, outputDir) {
  const cwd = resolve(outputDir);
  const native = fileURLToPath(new URL('./optimizer/spatial/', import.meta.url));
  const source = readFileSync(bundle, 'utf8');
  const start = source.indexOf('  find(x, y, i = 0) {');
  const end = source.indexOf('  render(context) {', start);
  const main = source.indexOf('function benchRun()');
  assert(start >= 0 && start < end && end < main, 'expected the Spatial d3-delaunay bundle');
  const methods = source.slice(start, end);
  const counted = methods
    .replace('_step(i, x, y) {', '_step(i, x, y) { ++calls;')
    .replace('let t = triangles[e];', '++visits; let t = triangles[e];');
  const fixture = runInNewContext(source.slice(0, main).replace(methods, counted) + `
    const del = new Delaunay(COORDS);
    let visits = 0, calls = 0, total = 0, weighted = 0;
    const trace = [];
    for (let i = 0; i < 600; ++i) {
      const value = del.find(i * 73 % 1000 + 0.5, i * 137 % 1000 + 0.5);
      trace.push([value, calls, visits].join(' '));
      total += value;
      weighted += (i + 1) * value;
    }
    ({del, trace, visits, calls, total, weighted});
  `);
  const { del, trace, visits, calls, total, weighted } = fixture;
  assert.deepEqual([visits, calls, total, weighted], [137243, 20710, 1346504, 400956852],
    'the frozen Spatial workload changed');

  mkdirSync(cwd, { recursive: true });
  const write = (name, data) => writeFileSync(join(cwd, name), data);
  const run = (exe, ...args) => execFileSync(exe, args, { cwd, encoding: 'utf8' });
  const types = { Float64Array: 'double', Int32Array: 'int32_t', Uint32Array: 'uint32_t' };
  let header = '#include <stdint.h>\n';
  let arrays = '#include "arrays.h"\n';
  let js = `var pow = Math.pow;\nclass Delaunay {\n${methods}}\nconst del = new Delaunay();\n`;
  for (const key of ['points', 'inedges', 'triangles', 'halfedges', 'hull', '_hullIndex']) {
    const a = del[key];
    const type = a.constructor.name;
    assert(types[type], `unexpected ${key} array type ${type}`);
    const declaration = `const ${types[type]} ${key.replace(/^_/, '')}[${a.length}]`;
    const values = a.join(',');
    header += `extern ${declaration};\n`;
    arrays += `${declaration} = {${values}};\n`;
    js += `del.${key} = new ${type}([${values}]);\n`;
  }
  write('arrays.h', header);
  write('arrays.cpp', arrays);

  const flags = ['-std=c++17', '-O3', '-ffp-contract=off', '-fno-lto', '-I.'];
  const clang = (...args) => run('clang++', ...flags, ...args);
  const find = join(native, 'find.cpp');
  const driver = join(native, 'main.cpp');
  clang('-c', 'arrays.cpp', find);
  clang('-DSPATIAL_TRACE', '-DNTRIPS=1', driver, find, 'arrays.o', '-o', 'trace.native');
  const rows = run('./trace.native').trimEnd().split('\n');
  assert.equal(rows.length, trace.length + 1);
  for (const [i, expected] of trace.entries()) {
    assert.equal(rows[i], expected, `Spatial query ${i} (answer, steps, edges)`);
  }
  assert.equal(rows.at(-1), `${total} ${weighted}`);

  const passes = { low: 7, high: 21 };
  const checks = {};
  for (const [label, n] of Object.entries(passes)) {
    write(`${label}.mjs`, js + `
function run(del, n) {
  let sum = 0, weighted = 0;
  for (let pass = 0; pass < n; ++pass) {
    for (let i = 0; i < 600; ++i) {
      const value = del.find(i * 73 % 1000 + 0.5, i * 137 % 1000 + 0.5);
      sum += value;
      weighted += (i + 1) * value;
    }
  }
  console.log(sum, weighted);
}
run(del, ${n});
`);
    clang(`-DNTRIPS=${n}`, driver, 'find.o', 'arrays.o', '-o', `${label}.native`);
    checks[label] = `${total * n} ${weighted * n}`;
    assert.equal(run(process.execPath, `${label}.mjs`), checks[label] + '\n');
    assert.equal(run(`./${label}.native`), checks[label] + '\n');
  }
  const info = {
    name: 'spatial', unit: 'edge visit', functions: ['find', '_step'],
    low: passes.low * visits, high: passes.high * visits, passes, checks,
    queriesPerPass: trace.length, stepsPerPass: calls, visitsPerPass: visits,
    bundleSha256: createHash('sha256').update(source).digest('hex'),
    clang: run('clang++', '--version').split('\n')[0], flags,
  };
  write('path.json', JSON.stringify(info, null, 2) + '\n');
  return info;
}

// @ref LLP 0037.000#19 — keep setup fixed while changing only the number of replays.
// @ref LLP 0037.006#7 — the classifier, order of visits and checks come from one format.
function preparePrettier(bundle, outputDir) {
  const digest = data => createHash('sha256').update(data).digest('hex');
  const out = resolve(outputDir);
  mkdirSync(out, { recursive: true });
  const write = (file, data) => writeFileSync(join(out, file), data);
  const run = (command, args, input) =>
    execFileSync(command, args, { cwd: out, encoding: 'utf8', input, maxBuffer: 4 << 20 });
  const runJS = source => run(process.execPath, ['--input-type=module', '-'], source);

  const source = readFileSync(bundle, 'utf8');
  function extract(start, end) {
    const begin = source.indexOf(start);
    const limit = source.indexOf(end, begin);
    assert(begin >= 0 && limit > begin, 'Unrecognized Prettier bundle near ' + start);
    return source.slice(begin, limit);
  }
  const head = 'function Ju(t) {';
  const classifier = extract('var K = "string";', 'function _r(') + extract(head, 'var X = Ju;');
  assert(classifier.includes('Array.isArray(t)') && classifier.includes('Ge.has(e)'));
  const stop = Math.max(source.lastIndexOf('const __time = '),
    source.lastIndexOf('var t0 = Date.now();'));
  assert(stop > source.indexOf('async function benchRun()'), 'Missing Prettier benchmark driver');

  // Record successful calls and check each result, including tags of equal length.
  // Skip bundle initialization and run the original formatting workload once.
  const traced = source.slice(0, stop).replace(head, `
function Ju(t) {
  const result = __classifyDoc(t);
  if (__capturing) {
    const doc = typeof t === 'string' ? ['string'] : Array.isArray(t)
      ? ['array'] : ['obj', t.type, Object.keys(t)];
    if (result !== (doc[1] ?? doc[0])) throw Error('Unexpected document classification');
    const key = JSON.stringify(doc);
    if (!__ids.has(key)) {
      __ids.set(key, __classes.length);
      __classes.push(doc);
    }
    __stream.push(__ids.get(key));
  }
  return result;
}
function __classifyDoc(t) {`);
  const trace = JSON.parse(runJS(`
let __capturing = false;
const __ids = new Map(), __classes = [], __stream = [];
${traced}
__capturing = true;
const __answer = await benchRun();
process.stdout.write(JSON.stringify([__answer, [...Ge], __classes, __stream]));
`));
  const [answer, types, classes, stream] = trace;
  assert.equal(answer, 'len=17270 lines=705 head=export async function handle_0(r');
  assert.equal(types.length, 13);
  const traceSha256 = digest(JSON.stringify([classes, stream]));
  assert.equal(traceSha256, '81cc988c86d04e32c6ef7a916b3ed021e15aee9f85fbb8c67bf910db4ee9b4c7',
    'Prettier category, ordered keys or visit order changed since LLP 0037.006');

  const palette = classes.map(([kind, tag, keys]) => {
    if (kind === 'string') return 'x';
    if (kind === 'array') return [];
    return Object.fromEntries(keys.map(key => [key, key === 'type' ? tag : 0]));
  });
  const expected = classes.map(([kind, tag]) => tag ?? kind);
  const sequence = stream.map(i => String.fromCharCode(65 + i)).join('');
  const sum = 759646, weighted = 49741329337;
  const setup = `${classifier}
const palette = ${JSON.stringify(palette)};
const sequence = "${sequence}";
const docs = [];
for (let i = 0; i < sequence.length; ++i) docs.push(palette[sequence.charCodeAt(i) - 65]);
`;
  runJS(setup + `
const expected = ${JSON.stringify(expected)};
for (let i = 0; i < docs.length; ++i) {
  if (Ju(docs[i]) !== expected[sequence.charCodeAt(i) - 65]) throw Error('Bad input at ' + i);
}
if (Ju({ type: 'unknown' }) !== undefined) throw Error('Missing membership test');
`);

  const names = { array: 'Array', string: 'String', obj: 'Record' };
  const nativeDocs = classes.map(([kind, tag]) =>
    `Document{Kind::${names[kind]}, ${JSON.stringify(tag ?? '')}}`);
  const literals = list => list.map(s => JSON.stringify(s)).join(',\n');
  write('trace.inc', `
constexpr std::array<Text, ${types.length}> valid_types = {${literals(types)}};
constexpr std::array<Document, ${classes.length}> palette = {${nativeDocs.join(',\n')}};
constexpr std::array<Text, ${expected.length}> expected = {${literals(expected)}};
constexpr Text sequence[] = {${literals(sequence.match(/.{1,4096}/g))}};
constexpr std::size_t visit_count = ${stream.length};
constexpr std::uint64_t expected_sum = ${sum}, expected_weighted = ${weighted};
`);

  const native = fileURLToPath(new URL('./optimizer/prettier/native.cpp', import.meta.url));
  // Magnify classification above process startup and counter noise.
  const passes = { low: 3, high: 35 };
  const flags = ['-std=c++17', '-O3', '-DNDEBUG'];
  for (const [name, count] of Object.entries(passes)) {
    write(name + '.mjs', setup + `
function run(docs, passes) {
  let sum = 0, weighted = 0;
  for (let pass = 0; pass < passes; ++pass) {
    for (let i = 0; i < docs.length; ++i) {
      const length = Ju(docs[i]).length;
      sum += length;
      weighted += (i + 1) * length;
    }
  }
  console.log(sum / passes, weighted / passes);
}
run(docs, ${count});
`);
    run('clang++', [...flags, '-I', out, '-DPASSES=' + count, native, '-o', name + '.native']);
    const line = `${sum} ${weighted}\n`;
    assert.equal(run(process.execPath, [name + '.mjs']), line);
    assert.equal(run(join(out, name + '.native'), []), line);
  }

  const info = {
    name: 'prettier', unit: 'classification', functions: ['Ju'],
    low: passes.low * stream.length, high: passes.high * stream.length,
    passes, sum, weighted, answer, traceSha256, bundleSha256: digest(source),
    classifierSha256: digest(classifier), types, flags,
    categories: classes.map((doc, i) => ({ doc, visits: stream.filter(j => j === i).length })),
    input: 'One representative per category, tag and ordered key list. Original payloads and identities are discarded.',
    native: 'Pointers to fixed-layout tagged representatives with direct type access and std::unordered_set<string_view> membership. No JS object lookup, proxies or GC.',
  };
  write('path.json', JSON.stringify(info, null, 2) + '\n');
  return info;
}
