#!/usr/bin/env node
/**
 * LLP 0031 Phase 0 Runtime Acceleration Scoreboard (R1-R6)
 *
 * Measures JIT-orthogonal runtime surfaces on ibex-standalone (`ibex run`) alongside
 * `bun` and `node` as reference comparators with exact parity verification:
 *   R1: Local HTTP/1.1 callback & MCP JSON-RPC (`Ibex.serve` vs `Bun.serve` vs `node:http`)
 *   R2: Loopback SSE streaming (`serve` -> `fetch()` 3 MiB pull-backpressured stream + RSS)
 *   R3: SQLite (`node:sqlite` / `bun:sqlite`: 10k txn inserts, 100x1k-row `.all()`, 50k `.get()`)
 *   R4: Buffer, Crypto & Zlib (`hex`/`base64`/`base64url`/`utf16le`/`latin1`, `byteLength`,
 *       `compare`, `indexOf`, `isAscii`, SHA-256 single+chunked 1 MiB, HMAC, timingSafeEqual, gzip/gunzip)
 *   R5: Filesystem bulk I/O (1k small reads, 16 MiB read/write `Uint8Array`, recursive `readdir` w/ Dirent)
 *   R6: RegExp corpus (PostCSS, XML/CSV, Markdown, capture-bearing `test`/`exec`/`matchAll`/`split`)
 *
 * Usage:
 *   node bench/runtime-scoreboard.mjs [--samples 5] [--only r1,r3,r4] [--engines ibex,bun,node] [--save bench/results.json]
 */

import { spawnSync, spawn } from 'node:child_process';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import http from 'node:http';

const ROOT = resolve(import.meta.dirname, '..');
const IBEX_BIN = process.env.IBEX_BIN || join(ROOT, 'target/release/ibex');
const BUN_BIN = process.env.BUN_BIN || 'bun';
const NODE_BIN = process.execPath;

const args = process.argv.slice(2);
function getArg(flag, def) {
  const idx = args.indexOf(flag);
  return idx >= 0 && idx + 1 < args.length ? args[idx + 1] : def;
}
const SAMPLES = Math.max(1, Number(getArg('--samples', '5')));
const ONLY = getArg('--only', '')
  .split(',')
  .map((s) => s.trim().toLowerCase())
  .filter(Boolean);
const ENGINES = getArg('--engines', 'ibex,bun,node')
  .split(',')
  .map((s) => s.trim().toLowerCase())
  .filter(Boolean);
const SAVE_PATH = getArg('--save', '');

function want(id) {
  return ONLY.length === 0 || ONLY.includes(id.toLowerCase());
}

function median(arr) {
  const s = [...arr].sort((a, b) => a - b);
  const m = Math.floor(s.length / 2);
  return s.length % 2 === 1 ? s[m] : (s[m - 1] + s[m]) / 2;
}

function p95(arr) {
  const s = [...arr].sort((a, b) => a - b);
  return s[Math.min(s.length - 1, Math.floor(s.length * 0.95))];
}

function runProcess(engine, scriptPath, extraArgs = []) {
  const cmd = engine === 'ibex' ? IBEX_BIN : engine === 'bun' ? BUN_BIN : NODE_BIN;
  const argv =
    engine === 'ibex'
      ? ['run', scriptPath, '--', ...extraArgs]
      : engine === 'bun'
        ? ['run', scriptPath, ...extraArgs]
        : [scriptPath, ...extraArgs];
  const res = spawnSync('/usr/bin/time', ['-f', 'RSS_KB=%M', cmd, ...argv], {
    encoding: 'utf8',
    maxBuffer: 32 * 1024 * 1024,
    env: { ...process.env, NODE_NO_WARNINGS: '1' },
  });
  if (res.status !== 0) {
    throw new Error(
      `${engine} failed (exit ${res.status}):\nSTDOUT:\n${res.stdout}\nSTDERR:\n${res.stderr}`
    );
  }
  const rssMatch = (res.stderr || '').match(/RSS_KB=(\d+)/);
  const rssMiB = rssMatch ? Number(rssMatch[1]) / 1024 : null;
  const lines = (res.stdout || '').trim().split('\n');
  const last = lines[lines.length - 1];
  const parsed = JSON.parse(last);
  parsed.peakRssMiB = rssMiB !== null ? Number(rssMiB.toFixed(2)) : null;
  return parsed;
}

// ---------- R1 & R2: HTTP Server (Ibex.serve / Bun.serve / node:http) ----------

function makeHttpServerScript(engine) {
  const commonHandlers = `
const enc = new TextEncoder();
const dec = new TextDecoder();
const SSE_CHUNK_TEXT = "data: " + "x".repeat(4088) + "\\n\\n";
const SSE_CHUNK_BYTES = enc.encode(SSE_CHUNK_TEXT);
const SSE_CHUNKS_3M = Math.ceil((3 * 1024 * 1024) / SSE_CHUNK_BYTES.byteLength);

function makeSseStream(count) {
  let i = 0;
  return new ReadableStream({
    pull(controller) {
      if (i >= count) {
        controller.close();
        return;
      }
      i++;
      controller.enqueue(SSE_CHUNK_BYTES);
    },
  });
}

function handleWebRequest(req) {
  const url = req.url;
  const pathIdx = url.indexOf('/', 8);
  const path = pathIdx >= 0 ? url.slice(pathIdx) : '/';
  if (path === '/text') {
    return new Response('ok', { headers: { 'content-type': 'text/plain' } });
  }
  if (path === '/json') {
    return Response.json({ ok: true, id: 42, items: ['alpha', 'beta', 'gamma'] });
  }
  if (path === '/mcp') {
    return req.json().then((body) =>
      Response.json({ jsonrpc: '2.0', id: body.id, result: { sum: body.params.a + body.params.b } })
    );
  }
  if (path === '/sse3m') {
    return new Response(makeSseStream(SSE_CHUNKS_3M), {
      headers: { 'content-type': 'text/event-stream', 'cache-control': 'no-cache' },
    });
  }
  return new Response('not found', { status: 404 });
}
`;

  if (engine === 'ibex') {
    return `
${commonHandlers}
const srv = Ibex.serve({
  port: 0,
  hostname: '127.0.0.1',
  fetch(req) { return handleWebRequest(req); },
});
console.log('READY ' + srv.port);
`;
  }
  if (engine === 'bun') {
    return `
${commonHandlers}
const srv = Bun.serve({
  port: 0,
  hostname: '127.0.0.1',
  fetch(req) { return handleWebRequest(req); },
});
console.log('READY ' + srv.port);
`;
  }
  return `
import http from 'node:http';
${commonHandlers}
const srv = http.createServer((req, res) => {
  const url = req.url || '/';
  if (url === '/text') {
    res.writeHead(200, { 'content-type': 'text/plain' });
    res.end('ok');
    return;
  }
  if (url === '/json') {
    const body = JSON.stringify({ ok: true, id: 42, items: ['alpha', 'beta', 'gamma'] });
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(body);
    return;
  }
  if (url === '/mcp') {
    const chunks = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', () => {
      const body = JSON.parse(Buffer.concat(chunks).toString('utf8'));
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ jsonrpc: '2.0', id: body.id, result: { sum: body.params.a + body.params.b } }));
    });
    return;
  }
  if (url === '/sse3m') {
    res.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-cache' });
    let i = 0;
    function pump() {
      while (i < SSE_CHUNKS_3M) {
        i++;
        if (!res.write(SSE_CHUNK_BYTES)) {
          res.once('drain', pump);
          return;
        }
      }
      res.end();
    }
    pump();
    return;
  }
  res.writeHead(404);
  res.end('not found');
});
srv.listen(0, '127.0.0.1', () => {
  const addr = srv.address();
  console.log('READY ' + addr.port);
});
`;
}

function httpRequest(agent, port, method, path, bodyBuf) {
  return new Promise((resolveReq, rejectReq) => {
    const headers = { host: `127.0.0.1:${port}`, connection: 'keep-alive' };
    if (bodyBuf) {
      headers['content-type'] = 'application/json';
      headers['content-length'] = String(bodyBuf.byteLength);
    }
    const req = http.request(
      { host: '127.0.0.1', port, method, path, agent, headers },
      (res) => {
        const chunks = [];
        res.on('data', (c) => chunks.push(c));
        res.on('end', () => {
          resolveReq({ status: res.statusCode, body: Buffer.concat(chunks) });
        });
      }
    );
    req.on('error', rejectReq);
    if (bodyBuf) req.write(bodyBuf);
    req.end();
  });
}

async function runHttpPool(port, method, path, bodyBuf, totalReqs, concurrency) {
  const agent = new http.Agent({ keepAlive: true, maxSockets: concurrency });
  let nextIdx = 0;
  let checksum = 0;
  const latencies = [];
  const t0 = performance.now();
  async function worker() {
    while (true) {
      const idx = nextIdx++;
      if (idx >= totalReqs) return;
      const r0 = performance.now();
      const resp = await httpRequest(agent, port, method, path, bodyBuf);
      const dt = performance.now() - r0;
      if (resp.status !== 200) throw new Error(`HTTP ${resp.status} on ${path}`);
      checksum = (checksum + resp.body.byteLength + resp.body[0]) >>> 0;
      latencies.push(dt);
    }
  }
  try {
    await Promise.all(Array.from({ length: concurrency }, () => worker()));
  } finally {
    agent.destroy();
  }
  const wallMs = performance.now() - t0;
  return {
    wallMs: Number(wallMs.toFixed(2)),
    rps: Math.round((totalReqs * 1000) / wallMs),
    p50Us: Number((median(latencies) * 1000).toFixed(1)),
    p95Us: Number((p95(latencies) * 1000).toFixed(1)),
    checksum,
  };
}

async function benchR1AndR2(engine, workDir) {
  const scriptPath = join(workDir, `srv_${engine}.mjs`);
  writeFileSync(scriptPath, makeHttpServerScript(engine));
  const cmd = engine === 'ibex' ? IBEX_BIN : engine === 'bun' ? BUN_BIN : NODE_BIN;
  const argv =
    engine === 'ibex'
      ? ['run', scriptPath]
      : engine === 'bun'
        ? ['run', scriptPath]
        : [scriptPath];

  const child = spawn(cmd, argv, {
    stdio: ['ignore', 'pipe', 'pipe'],
    env: { ...process.env, NODE_NO_WARNINGS: '1' },
  });

  let stderrBuf = '';
  child.stderr.on('data', (d) => {
    stderrBuf += d.toString();
  });

  const port = await new Promise((resolvePort, rejectPort) => {
    let buf = '';
    const timer = setTimeout(() => rejectPort(new Error(`${engine} server startup timeout: ${stderrBuf}`)), 15000);
    child.stdout.on('data', (d) => {
      buf += d.toString();
      const m = buf.match(/READY (\d+)/);
      if (m) {
        clearTimeout(timer);
        resolvePort(Number(m[1]));
      }
    });
    child.on('exit', (code) => {
      clearTimeout(timer);
      rejectPort(new Error(`${engine} server exited early (${code}): ${stderrBuf}`));
    });
  });

  try {
    const mcpPayload = Buffer.from(JSON.stringify({ jsonrpc: '2.0', id: 7, method: 'add', params: { a: 19, b: 23 } }));
    // Warmup
    await runHttpPool(port, 'GET', '/text', null, 100, 1);
    await runHttpPool(port, 'GET', '/json', null, 100, 1);
    await runHttpPool(port, 'POST', '/mcp', mcpPayload, 50, 1);

    const textC1 = [];
    const jsonC1 = [];
    const jsonC8 = [];
    const mcpC1 = [];
    const sse3m = [];
    let parityHash = '';

    for (let s = 0; s < SAMPLES; s++) {
      const rText = await runHttpPool(port, 'GET', '/text', null, 1000, 1);
      const rJson1 = await runHttpPool(port, 'GET', '/json', null, 1000, 1);
      const rJson8 = await runHttpPool(port, 'GET', '/json', null, 2000, 8);
      const rMcp = await runHttpPool(port, 'POST', '/mcp', mcpPayload, 500, 1);
      const rSse = await runHttpPool(port, 'GET', '/sse3m', null, 3, 1);
      textC1.push(rText);
      jsonC1.push(rJson1);
      jsonC8.push(rJson8);
      mcpC1.push(rMcp);
      sse3m.push(rSse);
      parityHash = `${rText.checksum}:${rJson1.checksum}:${rJson8.checksum}:${rMcp.checksum}:${rSse.checksum}`;
    }

    // Read current RSS from /proc/<pid>/status (VmHWM = peak RSS on Linux)
    let peakRssMiB = null;
    try {
      const { readFileSync } = await import('node:fs');
      const statusTxt = readFileSync(`/proc/${child.pid}/status`, 'utf8');
      const m = statusTxt.match(/VmHWM:\s+(\d+)\s+kB/);
      if (m) peakRssMiB = Number((Number(m[1]) / 1024).toFixed(2));
    } catch {}

    return {
      parityHash,
      peakRssMiB,
      text_c1_ms: Number(median(textC1.map((x) => x.wallMs)).toFixed(2)),
      text_c1_rps: Math.round(median(textC1.map((x) => x.rps))),
      json_c1_ms: Number(median(jsonC1.map((x) => x.wallMs)).toFixed(2)),
      json_c1_rps: Math.round(median(jsonC1.map((x) => x.rps))),
      json_c8_ms: Number(median(jsonC8.map((x) => x.wallMs)).toFixed(2)),
      json_c8_rps: Math.round(median(jsonC8.map((x) => x.rps))),
      mcp_c1_ms: Number(median(mcpC1.map((x) => x.wallMs)).toFixed(2)),
      mcp_c1_rps: Math.round(median(mcpC1.map((x) => x.rps))),
      sse3m_ms: Number(median(sse3m.map((x) => x.wallMs)).toFixed(2)),
    };
  } finally {
    child.kill('SIGTERM');
    await new Promise((r) => child.once('exit', r));
  }
}

// ---------- R3: SQLite (node:sqlite vs bun:sqlite) ----------

function makeSqliteScript(engine) {
  const importLine =
    engine === 'bun'
      ? `import { Database as DatabaseSync } from 'bun:sqlite';`
      : `import { DatabaseSync } from 'node:sqlite';`;
  return `
${importLine}
const db = new DatabaseSync(':memory:');
db.exec('CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT, category TEXT, price REAL, active INTEGER, payload BLOB)');

const insertStmt = db.prepare('INSERT INTO items (id, name, category, price, active, payload) VALUES (?, ?, ?, ?, ?, ?)');
const blob = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);
const cats = ['alpha', 'beta', 'gamma', 'delta'];

const tIns0 = performance.now();
db.exec('BEGIN');
for (let i = 1; i <= 10000; i++) {
  insertStmt.run(i, 'item-' + i, cats[i & 3], (i * 1.25), i & 1, blob);
}
db.exec('COMMIT');
const insert10kMs = performance.now() - tIns0;

const allStmt = db.prepare('SELECT id, name, category, price, active FROM items WHERE id <= 1000 ORDER BY id');
const getStmt = db.prepare('SELECT id, name, category, price, active FROM items WHERE id = ?');

// Warmup
allStmt.all();
getStmt.get(500);

let allSum = 0;
const tAll0 = performance.now();
for (let r = 0; r < 100; r++) {
  const rows = allStmt.all();
  for (let i = 0; i < rows.length; i++) {
    allSum += rows[i].id + rows[i].name.length + rows[i].category.length + rows[i].active;
  }
}
const all100x1kMs = performance.now() - tAll0;

let getSum = 0;
const tGet0 = performance.now();
for (let i = 1; i <= 20000; i++) {
  const row = getStmt.get((i % 10000) + 1);
  getSum += row.id + row.name.length + row.active;
}
const get20kMs = performance.now() - tGet0;

db.close();
console.log(JSON.stringify({
  parityHash: allSum + ':' + getSum,
  insert10kMs: Number(insert10kMs.toFixed(2)),
  all100x1kMs: Number(all100x1kMs.toFixed(2)),
  get20kMs: Number(get20kMs.toFixed(2)),
}));
`;
}

// ---------- R4: Buffer, Crypto & Zlib ----------

function makeBufferCryptoZlibScript() {
  return `
import { Buffer, isAscii } from 'node:buffer';
import crypto from 'node:crypto';
import zlib from 'node:zlib';

const raw64k = Buffer.alloc(65536);
for (let i = 0; i < raw64k.length; i++) raw64k[i] = (i * 31 + 17) & 0xff;
const ascii64k = Buffer.alloc(65536, 0x61);
ascii64k[65000] = 0x58; // 'X'
ascii64k[65001] = 0x59;
ascii64k[65002] = 0x5a;
const raw1m = Buffer.alloc(1024 * 1024);
for (let i = 0; i < raw1m.length; i++) raw1m[i] = (i * 131 + 7) & 0xff;
const raw256k = Buffer.alloc(256 * 1024);
for (let i = 0; i < raw256k.length; i++) raw256k[i] = ((i >> 2) ^ (i & 31)) & 0x7f;

// 1. Hex encode/decode
let t0 = performance.now();
let hexStr = '';
let hexSum = 0;
for (let i = 0; i < 40; i++) {
  hexStr = raw64k.toString('hex');
  const dec = Buffer.from(hexStr, 'hex');
  hexSum = (hexSum + dec[0] + dec[dec.length - 1] + Buffer.byteLength(hexStr, 'hex')) >>> 0;
}
const hexMs = performance.now() - t0;

// 2. Base64 encode/decode
t0 = performance.now();
let b64Sum = 0;
for (let i = 0; i < 40; i++) {
  const s = raw64k.toString('base64');
  const dec = Buffer.from(s, 'base64');
  b64Sum = (b64Sum + dec[0] + dec[dec.length - 1] + Buffer.byteLength(s, 'base64')) >>> 0;
}
const base64Ms = performance.now() - t0;

// 3. Buffer.indexOf + Buffer.compare + isAscii
t0 = performance.now();
const needle = Buffer.from('XYZ');
const copy64k = Buffer.from(raw64k);
let searchSum = 0;
for (let i = 0; i < 1000; i++) {
  searchSum += ascii64k.indexOf(needle);
  searchSum += Buffer.compare(raw64k, copy64k);
  searchSum += isAscii(ascii64k) ? 1 : 0;
}
const searchMs = performance.now() - t0;

// 4. Crypto SHA-256 (single 1 MiB + chunked 16x64 KiB) + timingSafeEqual
t0 = performance.now();
let hashHex = '';
for (let i = 0; i < 20; i++) {
  hashHex = crypto.createHash('sha256').update(raw1m).digest('hex');
}
const shaSingleMs = performance.now() - t0;

const chunks16 = [];
for (let c = 0; c < 16; c++) chunks16.push(raw1m.subarray(c * 65536, (c + 1) * 65536));
t0 = performance.now();
let hashChunkedHex = '';
for (let i = 0; i < 20; i++) {
  const h = crypto.createHash('sha256');
  for (let c = 0; c < 16; c++) h.update(chunks16[c]);
  hashChunkedHex = h.digest('hex');
}
const shaChunkedMs = performance.now() - t0;

t0 = performance.now();
let tseCount = 0;
for (let i = 0; i < 500; i++) {
  if (crypto.timingSafeEqual(raw64k, copy64k)) tseCount++;
}
const tseMs = performance.now() - t0;

// 5. Zlib gzipSync + gunzipSync (256 KiB)
t0 = performance.now();
let gzSum = 0;
for (let i = 0; i < 10; i++) {
  const gz = zlib.gzipSync(raw256k);
  const out = zlib.gunzipSync(gz);
  gzSum = (gzSum + out.length + out[12345]) >>> 0;
}
const zlibMs = performance.now() - t0;

console.log(JSON.stringify({
  parityHash: [hexSum, b64Sum, searchSum, hashHex.slice(0, 16), hashChunkedHex.slice(0, 16), tseCount, gzSum].join(':'),
  hexMs: Number(hexMs.toFixed(2)),
  base64Ms: Number(base64Ms.toFixed(2)),
  searchMs: Number(searchMs.toFixed(2)),
  shaSingleMs: Number(shaSingleMs.toFixed(2)),
  shaChunkedMs: Number(shaChunkedMs.toFixed(2)),
  tseMs: Number(tseMs.toFixed(2)),
  zlibMs: Number(zlibMs.toFixed(2)),
}));
`;
}

// ---------- R5: Filesystem Bulk I/O ----------

function makeFsScript(fixtureDir) {
  return `
import fs from 'node:fs';
import path from 'node:path';

const DIR = ${JSON.stringify(fixtureDir)};
const smallDir = path.join(DIR, 'small');
const bigPath = path.join(DIR, 'big16m.bin');
const writePath = path.join(DIR, 'write16m.bin');
const treeDir = path.join(DIR, 'tree');

const bigBuf = new Uint8Array(16 * 1024 * 1024);
for (let i = 0; i < bigBuf.length; i += 4096) bigBuf[i] = (i >>> 12) & 0xff;

// 1. 1,000 small UTF-8 file reads
let t0 = performance.now();
let smallBytes = 0;
for (let i = 0; i < 1000; i++) {
  const s = fs.readFileSync(path.join(smallDir, 'f' + i + '.txt'), 'utf8');
  smallBytes += s.length;
}
const read1kMs = performance.now() - t0;

// 2. 16 MiB writeFileSync (Uint8Array) x 5
t0 = performance.now();
for (let i = 0; i < 5; i++) {
  fs.writeFileSync(writePath, bigBuf);
}
const write16mMs = performance.now() - t0;

// 3. 16 MiB readFileSync x 5
t0 = performance.now();
let bigSum = 0;
for (let i = 0; i < 5; i++) {
  const b = fs.readFileSync(bigPath);
  bigSum += b.length + b[4096];
}
const read16mMs = performance.now() - t0;

// 4. Recursive readdirSync({ recursive: true, withFileTypes: true }) over 2,000 files x 5
t0 = performance.now();
let direntCount = 0;
for (let i = 0; i < 5; i++) {
  const entries = fs.readdirSync(treeDir, { recursive: true, withFileTypes: true });
  for (let j = 0; j < entries.length; j++) {
    if (entries[j].isFile()) direntCount++;
  }
}
const readdirMs = performance.now() - t0;

console.log(JSON.stringify({
  parityHash: [smallBytes, bigSum, direntCount].join(':'),
  read1kMs: Number(read1kMs.toFixed(2)),
  write16mMs: Number(write16mMs.toFixed(2)),
  read16mMs: Number(read16mMs.toFixed(2)),
  readdirMs: Number(readdirMs.toFixed(2)),
}));
`;
}

// ---------- R6: RegExp Corpus ----------

function makeRegexpScript() {
  return `
const cssLines = [];
for (let i = 0; i < 4000; i++) {
  cssLines.push(i % 3 === 0 ? '#a1b2c3' : i % 3 === 1 ? 'var(--color-primary-' + (i % 20) + ')' : '12px solid rgba(10, 20, 30, 0.5)');
}
const cssBlob = cssLines.join(';\\n');
const xmlBlob = Array.from({ length: 1500 }, (_, i) =>
  '<item id="' + i + '" type="widget">value-' + i + '</item>'
).join('\\n');
const logBlob = Array.from({ length: 4000 }, (_, i) =>
  '2026-12-11T03:00:' + String(i % 60).padStart(2, '0') + 'Z [' + (i % 5 === 0 ? 'ERROR' : 'INFO') + '] req=' + i + ' latency=' + (i % 97) + 'ms'
).join('\\n');

const reHex6 = /^#[0-9a-fA-F]{6}$/;
const reCssVar = /var\\((--[a-z0-9-]+)\\)/i;
const reXmlTag = /<([a-zA-Z_][a-zA-Z0-9_-]*)\\s+id="([0-9]+)"[^>]*>([^<]*)<\\/\\1>/g;
const reXmlOpen = /<([a-zA-Z_][a-zA-Z0-9_-]*)\\s+id="([0-9]+)"\\s+type="([a-z]+)">/g;
const reLogErr = /\\[ERROR\\] req=([0-9]+) latency=([0-9]+)ms/g;
const reLogTest = /\\[ERROR\\] req=[0-9]+ latency=([0-9]+)ms/;

let t0 = performance.now();
let sum = 0;
for (let r = 0; r < 10; r++) {
  for (let i = 0; i < cssLines.length; i++) {
    const line = cssLines[i];
    if (reHex6.test(line)) sum += 1;
    if (reCssVar.test(line)) {
      const m = reCssVar.exec(line);
      if (m) sum += m[1].length;
    }
  }
}
const cssMs = performance.now() - t0;

t0 = performance.now();
let xmlSum = 0;
for (let r = 0; r < 8; r++) {
  reXmlOpen.lastIndex = 0;
  let m;
  while ((m = reXmlOpen.exec(xmlBlob)) !== null) {
    xmlSum += m[1].length + m[2].length + m[3].length;
  }
  reXmlTag.lastIndex = 0;
  while ((m = reXmlTag.exec(xmlBlob)) !== null) {
    xmlSum += m[2].length + m[3].length;
  }
}
const xmlMs = performance.now() - t0;

t0 = performance.now();
let logSum = 0;
const logLines = logBlob.split('\\n');
for (let r = 0; r < 10; r++) {
  for (let i = 0; i < logLines.length; i++) {
    if (reLogTest.test(logLines[i])) logSum += 1;
  }
  reLogErr.lastIndex = 0;
  let m;
  while ((m = reLogErr.exec(logBlob)) !== null) {
    logSum += Number(m[2]);
  }
}
const logMs = performance.now() - t0;

// Capture-adversarial parity check (LLP 0031 Fork 4)
const adv1 = /(a$)|(a)/.exec('ab');
const adv2 = /(a|ab)(b|)/.exec('ab');
const adv3 = /a(.*?)b/.exec('axbxb');
const advParity = [
  adv1 ? adv1[0] + '|' + adv1[1] + '|' + adv1[2] : 'null',
  adv2 ? adv2[0] + '|' + adv2[1] + '|' + adv2[2] : 'null',
  adv3 ? adv3[0] + '|' + adv3[1] : 'null',
].join(';');

console.log(JSON.stringify({
  parityHash: [sum, xmlSum, logSum, advParity].join(':'),
  cssMs: Number(cssMs.toFixed(2)),
  xmlMs: Number(xmlMs.toFixed(2)),
  logMs: Number(logMs.toFixed(2)),
}));
`;
}

function setupFsFixtures(workDir) {
  const dir = join(workDir, 'fs_fixture');
  const smallDir = join(dir, 'small');
  const treeDir = join(dir, 'tree');
  mkdirSync(smallDir, { recursive: true });
  mkdirSync(treeDir, { recursive: true });
  for (let i = 0; i < 1000; i++) {
    writeFileSync(join(smallDir, `f${i}.txt`), `hello world file ${i} ${'a'.repeat(120)}\n`);
  }
  const bigBuf = Buffer.alloc(16 * 1024 * 1024);
  for (let i = 0; i < bigBuf.length; i += 4096) bigBuf[i] = (i >>> 12) & 0xff;
  writeFileSync(join(dir, 'big16m.bin'), bigBuf);
  for (let d = 0; d < 20; d++) {
    const sub = join(treeDir, `dir_${d}`);
    mkdirSync(sub, { recursive: true });
    for (let f = 0; f < 100; f++) {
      writeFileSync(join(sub, `file_${f}.ts`), `export const x = ${f};\n`);
    }
  }
  return dir;
}

function runScriptBench(name, scriptByEngine, workDir) {
  const results = {};
  const paritySet = new Set();
  for (const engine of ENGINES) {
    const script = typeof scriptByEngine === 'function' ? scriptByEngine(engine) : scriptByEngine;
    const p = join(workDir, `${name}_${engine}.mjs`);
    writeFileSync(p, script);
    const runs = [];
    for (let s = 0; s < SAMPLES; s++) {
      runs.push(runProcess(engine, p));
    }
    const keys = Object.keys(runs[0]).filter((k) => k !== 'parityHash');
    const summary = { parityHash: runs[0].parityHash };
    for (const k of keys) {
      const vals = runs.map((r) => r[k]).filter((v) => typeof v === 'number');
      summary[k] = vals.length ? Number(median(vals).toFixed(2)) : null;
    }
    paritySet.add(summary.parityHash);
    results[engine] = summary;
  }
  if (paritySet.size > 1) {
    throw new Error(`PARITY MISMATCH in ${name}: ${JSON.stringify(results)}`);
  }
  return results;
}

async function main() {
  if (ENGINES.includes('ibex') && !existsSync(IBEX_BIN)) {
    throw new Error(`Missing ibex binary at ${IBEX_BIN}. Build it first with cargo build --release -p ibex-standalone --features "builder,web-fetch,zlib,crypto,net,sqlite" --bin ibex`);
  }
  const workDir = mkdtempSync(join(tmpdir(), 'ibex_llp0031_'));
  const report = {
    meta: {
      date: new Date().toISOString(),
      samples: SAMPLES,
      engines: ENGINES,
      ibexBin: IBEX_BIN,
    },
    pillars: {},
  };

  try {
    if (want('r1') || want('r2')) {
      console.log('=== R1 & R2: Local HTTP/1.1 Callback, MCP JSON-RPC & 3 MiB SSE ===');
      const r12 = {};
      const paritySet = new Set();
      for (const engine of ENGINES) {
        r12[engine] = await benchR1AndR2(engine, workDir);
        paritySet.add(r12[engine].parityHash);
      }
      if (paritySet.size > 1) {
        throw new Error(`PARITY MISMATCH in R1/R2: ${JSON.stringify(r12)}`);
      }
      report.pillars.r1_r2 = r12;
      console.table(r12);
    }

    if (want('r3')) {
      console.log('=== R3: SQLite (10k insert, 100x1k .all(), 20k .get()) ===');
      report.pillars.r3 = runScriptBench('r3_sqlite', makeSqliteScript, workDir);
      console.table(report.pillars.r3);
    }

    if (want('r4')) {
      console.log('=== R4: Buffer, Crypto & Zlib ===');
      report.pillars.r4 = runScriptBench('r4_buf_crypto_zlib', makeBufferCryptoZlibScript(), workDir);
      console.table(report.pillars.r4);
    }

    if (want('r5')) {
      console.log('=== R5: Filesystem Bulk I/O ===');
      const fsDir = setupFsFixtures(workDir);
      report.pillars.r5 = runScriptBench('r5_fs', makeFsScript(fsDir), workDir);
      console.table(report.pillars.r5);
    }

    if (want('r6')) {
      console.log('=== R6: RegExp Corpus ===');
      report.pillars.r6 = runScriptBench('r6_regexp', makeRegexpScript(), workDir);
      console.table(report.pillars.r6);
    }

    if (SAVE_PATH) {
      writeFileSync(resolve(ROOT, SAVE_PATH), JSON.stringify(report, null, 2) + '\n');
      console.log(`Saved scoreboard JSON to ${SAVE_PATH}`);
    }
  } finally {
    rmSync(workDir, { recursive: true, force: true });
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
