import type { HostIO, KernelPack } from "../shims/host_io.ts";

// @ref LLP 0025#32-shared-modules-700900-loc-total-every-file--1500-lines
interface CliOpts {
  mode: string;
  url: string;
  repo: string;
  db: string;
  gzip: boolean;
  mb: number;
  delayMs: number;
  durationMs: number;
  role: string;
}

function parseCliOpts(argv: string[]): CliOpts {
  const opts: CliOpts = {
    mode: "s1",
    url: "http://127.0.0.1:0",
    repo: "",
    db: "",
    gzip: false,
    mb: 64,
    delayMs: 5,
    durationMs: 5000,
    role: "active",
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--mode" && i + 1 < argv.length) opts.mode = argv[++i];
    else if (a === "--url" && i + 1 < argv.length) opts.url = argv[++i];
    else if (a === "--repo" && i + 1 < argv.length) opts.repo = argv[++i];
    else if (a === "--db" && i + 1 < argv.length) opts.db = argv[++i];
    else if (a === "--gzip") opts.gzip = true;
    else if (a === "--mb" && i + 1 < argv.length) opts.mb = Number(argv[++i]) || 64;
    else if (a === "--delay-ms" && i + 1 < argv.length) opts.delayMs = Number(argv[++i]) || 0;
    else if (a === "--duration-ms" && i + 1 < argv.length) opts.durationMs = Number(argv[++i]) || 5000;
    else if (a === "--role" && i + 1 < argv.length) opts.role = argv[++i];
  }
  return opts;
}

// Simple deterministic glob matcher (`*`, `**`, `?`) for tool permission checks.
function globMatch(pattern: string, input: string): boolean {
  let pi = 0;
  let si = 0;
  let starPi = -1;
  let starSi = -1;
  while (si < input.length) {
    if (pi < pattern.length && pattern[pi] === "*") {
      if (pi + 1 < pattern.length && pattern[pi + 1] === "*") {
        pi += 2;
        if (pi < pattern.length && pattern[pi] === "/") pi++;
        starPi = pi;
        starSi = si;
      } else {
        starPi = ++pi;
        starSi = si;
      }
    } else if (pi < pattern.length && (pattern[pi] === "?" || pattern[pi] === input[si])) {
      pi++;
      si++;
    } else if (starPi !== -1) {
      pi = starPi;
      si = ++starSi;
    } else {
      return false;
    }
  }
  while (pi < pattern.length && pattern[pi] === "*") pi++;
  return pi === pattern.length;
}

function checkPermission(tool: string, target: string): boolean {
  const deny = ["**/.env*", "**/*.pem", "**/id_rsa*"];
  for (let i = 0; i < deny.length; i++) {
    if (globMatch(deny[i], target)) return false;
  }
  if (tool === "bash") return target === "/bin/echo";
  return globMatch("pkg*/**", target) || globMatch("*.ts", target);
}

function hexU32(n: number): string {
  return (n >>> 0).toString(16).padStart(8, "0");
}

function percentile(sorted: number[], p: number): number {
  if (sorted.length === 0) return 0;
  const idx = Math.min(sorted.length - 1, Math.floor((sorted.length - 1) * p));
  return sorted[idx];
}

interface StreamResult {
  events: number;
  totalBytes: number;
  fnvHex: string;
  lastPayload: string;
  batchMs: number[];
  totalCpuMs: number;
}

async function consumeSseStream(
  io: HostIO,
  kernels: KernelPack,
  url: string,
  opts: {
    checkpointEvery?: number;
    delayEveryBytes?: number;
    delayMs?: number;
    captureLast?: boolean;
    signal?: AbortSignal;
  },
): Promise<StreamResult> {
  const stream = await io.fetchStream(url, opts.signal);
  const td = new TextDecoder();
  let buf = new Uint8Array(131072);
  let used = 0;
  const spansCap = 32768;
  const outSpans = new Int32Array(spansCap * 2);
  const outMeta = new Int32Array(2);
  outMeta[0] = 0;
  outMeta[1] = -2128831035;

  let events = 0;
  let totalBytes = 0;
  let bytesSinceDelay = 0;
  let eventsInBatch = 0;
  let batchCpuAcc = 0;
  let totalCpuMs = 0;
  const batchMs: number[] = [];
  let lastPayload = "";
  const checkpointEvery = opts.checkpointEvery ?? 0;
  const delayEveryBytes = opts.delayEveryBytes ?? 0;
  const delayMs = opts.delayMs ?? 0;

  const iter = stream[Symbol.asyncIterator]();
  try {
    while (true) {
      const step = await iter.next();
      if (step.done) break;
      const chunk = step.value;
      totalBytes += chunk.byteLength;
      bytesSinceDelay += chunk.byteLength;

      const t0 = io.hrtimeMs();
      if (used + chunk.byteLength > buf.length) {
        let nextCap = buf.length;
        while (nextCap < used + chunk.byteLength) nextCap *= 2;
        const grown = new Uint8Array(nextCap);
        if (used > 0) grown.set(buf.subarray(0, used), 0);
        buf = grown;
      }
      buf.set(chunk, used);
      used += chunk.byteLength;

      const n = kernels.scanSseFrames(buf, used, outSpans, spansCap, outMeta);
      const consumed = outMeta[0];
      if (n > 0 && opts.captureLast) {
        const lastIdx = Math.min(n, spansCap) - 1;
        const pStart = outSpans[lastIdx * 2];
        const pLen = outSpans[lastIdx * 2 + 1];
        lastPayload = td.decode(buf.subarray(pStart, pStart + pLen));
      }
      if (consumed > 0) {
        const rem = used - consumed;
        if (rem > 0) buf.copyWithin(0, consumed, used);
        used = rem;
      }
      const dt = io.hrtimeMs() - t0;
      totalCpuMs += dt;
      events += n;

      if (checkpointEvery > 0) {
        batchCpuAcc += dt;
        eventsInBatch += n;
        if (eventsInBatch >= checkpointEvery) {
          const completed = Math.floor(eventsInBatch / checkpointEvery);
          const perBatch = batchCpuAcc / completed;
          for (let c = 0; c < completed; c++) {
            batchMs.push(perBatch);
          }
          batchCpuAcc = 0;
          eventsInBatch -= completed * checkpointEvery;
        }
      }

      if (delayEveryBytes > 0 && delayMs > 0 && bytesSinceDelay >= delayEveryBytes) {
        bytesSinceDelay = 0;
        await io.sleepMs(delayMs);
      }
    }
  } finally {
    if (iter.return) await iter.return();
  }

  return {
    events,
    totalBytes,
    fnvHex: hexU32(outMeta[1]),
    lastPayload,
    batchMs,
    totalCpuMs,
  };
}

function applyEditedFile(
  io: HostIO,
  kernels: KernelPack,
  oldText: string,
  newText: string,
  te: TextEncoder,
  td: TextDecoder,
  scratch: {
    aHashes: Int32Array;
    aStarts: Int32Array;
    aLens: Int32Array;
    bHashes: Int32Array;
    bStarts: Int32Array;
    bLens: Int32Array;
    scratchV: Int32Array;
    trace: Int32Array;
    outOps: Int32Array;
    maxD: number;
  },
): { patched: string; hunks: number; opCount: number } {
  const aBytes = te.encode(oldText);
  const bBytes = te.encode(newText);
  const n = kernels.hashLines(aBytes, aBytes.length, scratch.aHashes, scratch.aStarts, scratch.aLens, scratch.aHashes.length);
  const m = kernels.hashLines(bBytes, bBytes.length, scratch.bHashes, scratch.bStarts, scratch.bLens, scratch.bHashes.length);
  const opCount = kernels.myersDiffLines(
    scratch.aHashes,
    n,
    scratch.bHashes,
    m,
    scratch.scratchV,
    scratch.trace,
    scratch.maxD,
    scratch.outOps,
    scratch.outOps.length,
  );
  if (opCount < 0) {
    throw new Error(`myersDiffLines overflow (n=${n}, m=${m})`);
  }
  const lines: string[] = [];
  let hunks = 0;
  let inChange = false;
  for (let i = 0; i < opCount; i++) {
    const op = scratch.outOps[i];
    const kind = op >>> 24;
    const idx = op & 0xffffff;
    if (kind === 0) {
      inChange = false;
      const s = scratch.aStarts[idx];
      const l = scratch.aLens[idx];
      lines.push(td.decode(aBytes.subarray(s, s + l)));
    } else if (kind === 1) {
      if (!inChange) {
        hunks++;
        inChange = true;
      }
    } else if (kind === 2) {
      if (!inChange) {
        hunks++;
        inChange = true;
      }
      const s = scratch.bStarts[idx];
      const l = scratch.bLens[idx];
      lines.push(td.decode(bBytes.subarray(s, s + l)));
    }
  }
  const patched = lines.join("\n") + "\n";
  if (patched !== newText) {
    throw new Error(`patched mismatch (len ${patched.length} vs ${newText.length})`);
  }
  void io;
  return { patched, hunks, opCount };
}

async function runS1(io: HostIO, kernels: KernelPack, opts: CliOpts): Promise<void> {
  const targetRel = "pkg00/mod00/file0000.ts";
  if (!checkPermission("read", targetRel)) throw new Error("permission denied");
  const streamRes = await consumeSseStream(io, kernels, `${opts.url}/s1`, { captureLast: true });
  const content = io.readFileUtf8(`${opts.repo}/${targetRel}`);
  const readSha = io.sha256Hex(content);
  const digestSha256 = io.sha256Hex(
    JSON.stringify({
      events: streamRes.events,
      fnvHex: streamRes.fnvHex,
      lastPayload: streamRes.lastPayload,
      readLen: content.length,
      readSha,
    }),
  );
  io.writeOut(
    JSON.stringify({
      mode: "s1",
      events: streamRes.events,
      fnvHex: streamRes.fnvHex,
      readLen: content.length,
      digestSha256,
    }) + "\n",
  );
}

async function runS2a(io: HostIO, kernels: KernelPack, opts: CliOpts): Promise<void> {
  const tStart = io.hrtimeMs();
  const streamRes = await consumeSseStream(io, kernels, `${opts.url}/s2a`, {
    checkpointEvery: 250,
    captureLast: true,
  });
  const wallMs = io.hrtimeMs() - tStart;
  const sorted = streamRes.batchMs.slice().sort((a, b) => a - b);
  const digestSha256 = io.sha256Hex(
    JSON.stringify({
      events: streamRes.events,
      totalBytes: streamRes.totalBytes,
      fnvHex: streamRes.fnvHex,
      lastPayload: streamRes.lastPayload,
    }),
  );
  io.writeOut(
    JSON.stringify({
      mode: "s2a",
      events: streamRes.events,
      totalBytes: streamRes.totalBytes,
      fnvHex: streamRes.fnvHex,
      batches: sorted.length,
      p50Ms: Number(percentile(sorted, 0.5).toFixed(4)),
      p95Ms: Number(percentile(sorted, 0.95).toFixed(4)),
      p99Ms: Number(percentile(sorted, 0.99).toFixed(4)),
      totalCpuMs: Number(streamRes.totalCpuMs.toFixed(3)),
      wallMs: Number(wallMs.toFixed(3)),
      digestSha256,
    }) + "\n",
  );
}

async function runS2b(io: HostIO, kernels: KernelPack, opts: CliOpts): Promise<void> {
  const tStart = io.hrtimeMs();
  const url = `${opts.url}/s2b?mb=${opts.mb}&gzip=${opts.gzip ? 1 : 0}`;
  const streamRes = await consumeSseStream(io, kernels, url, {
    delayEveryBytes: 512 * 1024,
    delayMs: opts.delayMs,
    captureLast: false,
  });
  const wallMs = io.hrtimeMs() - tStart;
  const digestSha256 = io.sha256Hex(
    JSON.stringify({
      mb: opts.mb,
      gzip: opts.gzip,
      events: streamRes.events,
      totalBytes: streamRes.totalBytes,
      fnvHex: streamRes.fnvHex,
    }),
  );
  io.writeOut(
    JSON.stringify({
      mode: "s2b",
      mb: opts.mb,
      gzip: opts.gzip,
      events: streamRes.events,
      totalBytes: streamRes.totalBytes,
      fnvHex: streamRes.fnvHex,
      totalCpuMs: Number(streamRes.totalCpuMs.toFixed(3)),
      wallMs: Number(wallMs.toFixed(3)),
      digestSha256,
    }) + "\n",
  );
}

async function pingMark(io: HostIO, baseUrl: string, phase: string): Promise<void> {
  if (!baseUrl || baseUrl.endsWith(":0")) return;
  const s = await io.fetchStream(`${baseUrl}/mark?phase=${phase}`);
  const it = s[Symbol.asyncIterator]();
  while (!(await it.next()).done) {
    // drain tiny ok response
  }
}

async function runS3(io: HostIO, kernels: KernelPack, opts: CliOpts): Promise<void> {
  const tAll0 = io.hrtimeMs();
  const te = new TextEncoder();
  const td = new TextDecoder();

  // 1. Walk 5,000-file repo + 20 fuzzy-find queries
  const tFuzzy0 = io.hrtimeMs();
  const relPaths = io.readdirRecursive(opts.repo);
  const numPaths = relPaths.length;
  let totalPathBytes = 0;
  for (let i = 0; i < numPaths; i++) totalPathBytes += relPaths[i].length + 1;
  const pathsBuf = new Uint8Array(totalPathBytes);
  const pathStarts = new Int32Array(numPaths);
  const pathLens = new Int32Array(numPaths);
  let off = 0;
  for (let i = 0; i < numPaths; i++) {
    const encoded = te.encode(relPaths[i]);
    pathsBuf.set(encoded, off);
    pathStarts[i] = off;
    pathLens[i] = encoded.length;
    off += encoded.length + 1;
  }
  const queries = [
    "pkg00/mod00/file0000", "pkg04/mod02/file", "file0123", "mod09/file", "p02m03f",
    "pkg07/mod04", "file4999", "pkg01/file05", "mod05/file25", "pkg09/mod09/f",
    "p00f0010", "pkg03/mod01/file15", "file3333", "mod08/file4", "pkg06/mod06",
    "file0042.ts", "pkg08/mod03", "mod00/file00", "pkg05/mod07", "file2048.ts",
  ];
  const outScores = new Int32Array(numPaths);
  const fuzzyTops: string[] = [];
  for (let qi = 0; qi < queries.length; qi++) {
    const qb = te.encode(queries[qi]);
    const matchCount = kernels.scoreFuzzyBatch(pathsBuf, pathStarts, pathLens, numPaths, qb, qb.length, outScores);
    // Select top 5 deterministically (score desc, index asc)
    const topIdx = [-1, -1, -1, -1, -1];
    const topScr = [-1, -1, -1, -1, -1];
    for (let i = 0; i < numPaths; i++) {
      const sc = outScores[i];
      if (sc < 0) continue;
      for (let k = 0; k < 5; k++) {
        if (sc > topScr[k]) {
          for (let j = 4; j > k; j--) {
            topScr[j] = topScr[j - 1];
            topIdx[j] = topIdx[j - 1];
          }
          topScr[k] = sc;
          topIdx[k] = i;
          break;
        }
      }
    }
    const winners = topIdx.filter((i) => i >= 0).map((i, k) => `${relPaths[i]}:${topScr[k]}`);
    fuzzyTops.push(`${queries[qi]}=${matchCount}[${winners.join(",")}]`);
  }
  const fuzzyMs = io.hrtimeMs() - tFuzzy0;
  const fuzzyDigest = io.sha256Hex(fuzzyTops.join("\n"));

  // 2. 50 multi-hunk unified diffs + patch writes
  const tDiff0 = io.hrtimeMs();
  const maxD = 64;
  const width = 2 * maxD + 3;
  const diffScratch = {
    aHashes: new Int32Array(512),
    aStarts: new Int32Array(512),
    aLens: new Int32Array(512),
    bHashes: new Int32Array(512),
    bStarts: new Int32Array(512),
    bLens: new Int32Array(512),
    scratchV: new Int32Array(width),
    trace: new Int32Array((maxD + 1) * width),
    outOps: new Int32Array(1024),
    maxD,
  };
  const patchedRecords: string[] = [];
  let totalHunks = 0;
  const step = Math.max(1, Math.floor(numPaths / 50));
  for (let k = 0; k < 50 && k * step < numPaths; k++) {
    const rel = relPaths[k * step];
    if (!checkPermission("edit", rel)) throw new Error("edit denied: " + rel);
    const fullPath = `${opts.repo}/${rel}`;
    const oldText = io.readFileUtf8(fullPath);
    const oldLines = oldText.endsWith("\n") ? oldText.slice(0, -1).split("\n") : oldText.split("\n");
    const newLines = oldLines.slice();
    // 3 deterministic hunks: header, middle edit + insert, footer append
    newLines[0] = `// patched-header-${k}: ${rel}`;
    const mid = Math.min(newLines.length - 1, 18);
    newLines[mid] = `  const revised_${k} = value + ${(k + 1) * 7};`;
    newLines.splice(mid + 1, 0, `  const audit_${k} = revised_${k} ^ 0x5a5a;`);
    newLines.push(`export const PATCH_TAG_${k} = ${k};`);
    const newText = newLines.join("\n") + "\n";

    const res = applyEditedFile(io, kernels, oldText, newText, te, td, diffScratch);
    totalHunks += res.hunks;
    io.writeFileUtf8(fullPath, res.patched);
    patchedRecords.push(`${rel}:${res.hunks}:${res.opCount}:${io.sha256Hex(res.patched)}`);
  }
  const diffMs = io.hrtimeMs() - tDiff0;
  const patchedSha256 = io.sha256Hex(patchedRecords.join("\n"));

  // 3. 10 async bash/tool spawn calls
  const tSpawn0 = io.hrtimeMs();
  const spawnOuts: string[] = [];
  for (let i = 0; i < 10; i++) {
    if (!checkPermission("bash", "/bin/echo")) throw new Error("bash denied");
    const r = await io.spawn("/bin/echo", [`tool-step-${i}`, `ok-${i * 13}`]);
    if (r.exitCode !== 0) throw new Error(`spawn exit ${r.exitCode}`);
    spawnOuts.push(r.stdout.trim());
  }
  const spawnMs = io.hrtimeMs() - tSpawn0;
  const spawnDigest = io.sha256Hex(spawnOuts.join("\n"));

  // 4. 200-turn SQLite session persistence + compaction every 50 turns
  const tSql0 = io.hrtimeMs();
  const db = io.openDb(opts.db);
  db.exec(
    "PRAGMA journal_mode = WAL;" +
      "CREATE TABLE IF NOT EXISTS turns (id INTEGER PRIMARY KEY, role TEXT NOT NULL, tool TEXT NOT NULL, content TEXT NOT NULL, tokens INTEGER NOT NULL);" +
      "CREATE TABLE IF NOT EXISTS summaries (id INTEGER PRIMARY KEY AUTOINCREMENT, upto_turn INTEGER NOT NULL, digest TEXT NOT NULL);",
  );
  const insTurn = db.prepare("INSERT INTO turns (id, role, tool, content, tokens) VALUES (?, ?, ?, ?, ?)");
  const insSummary = db.prepare("INSERT INTO summaries (upto_turn, digest) VALUES (?, ?)");
  const selWindow = db.prepare("SELECT id, role, tool, content, tokens FROM turns WHERE id <= ? ORDER BY id ASC");
  const delWindow = db.prepare("DELETE FROM turns WHERE id <= ?");

  let markPauseMs = 0;
  for (let turn = 1; turn <= 200; turn++) {
    const role = turn % 2 === 1 ? "user" : "assistant";
    const tool = turn % 5 === 0 ? "edit" : turn % 3 === 0 ? "search" : "read";
    const payload = `turn=${turn}|role=${role}|tool=${tool}|file=${relPaths[(turn * 19) % numPaths]}|body=${"delta-token-".repeat(8)}${turn}`;
    insTurn.run(turn, role, tool, payload, 40 + (turn % 25));

    if (turn % 50 === 0 && turn < 200) {
      const rows = selWindow.all(turn);
      const compactInput = rows.map((r) => `${r.id}:${r.role}:${r.tool}:${r.tokens}:${r.content}`).join("\n");
      insSummary.run(turn, io.sha256Hex(compactInput));
      delWindow.run(turn);
    }

    if (turn === 10 || turn === 200) {
      const mp0 = io.hrtimeMs();
      await pingMark(io, opts.url, turn === 10 ? "turn10" : "turn200");
      markPauseMs += io.hrtimeMs() - mp0;
    }
  }
  db.close();
  const sqliteMs = io.hrtimeMs() - tSql0 - markPauseMs;

  // 5. Cold reopen & transcript verification
  const tRes0 = io.hrtimeMs();
  const db2 = io.openDb(opts.db);
  const summaries = db2.prepare("SELECT upto_turn, digest FROM summaries ORDER BY upto_turn ASC").all();
  const tailTurns = db2.prepare("SELECT id, role, tool, content, tokens FROM turns ORDER BY id ASC").all();
  db2.close();
  const transcriptSha256 = io.sha256Hex(
    JSON.stringify({
      summaries: summaries.map((s) => [s.upto_turn, s.digest]),
      tailCount: tailTurns.length,
      tail: tailTurns.map((t) => [t.id, t.role, t.tool, t.tokens, t.content]),
    }),
  );
  const resumeMs = io.hrtimeMs() - tRes0;
  const totalMs = io.hrtimeMs() - tAll0 - markPauseMs;

  const digestSha256 = io.sha256Hex(
    JSON.stringify({ numPaths, totalHunks, fuzzyDigest, patchedSha256, spawnDigest, transcriptSha256 }),
  );
  io.writeOut(
    JSON.stringify({
      mode: "s3",
      numPaths,
      totalHunks,
      fuzzyMs: Number(fuzzyMs.toFixed(3)),
      diffMs: Number(diffMs.toFixed(3)),
      spawnMs: Number(spawnMs.toFixed(3)),
      sqliteMs: Number(sqliteMs.toFixed(3)),
      resumeMs: Number(resumeMs.toFixed(3)),
      totalMs: Number(totalMs.toFixed(3)),
      fuzzyDigest,
      patchedSha256,
      spawnDigest,
      transcriptSha256,
      digestSha256,
    }) + "\n",
  );
}

async function runS4(io: HostIO, kernels: KernelPack, opts: CliOpts): Promise<void> {
  if (opts.role === "idle") {
    const files = opts.repo ? io.readdirRecursive(opts.repo) : [];
    io.writeOut(`READY idle ${files.length}\n`);
    await io.sleepMs(opts.durationMs);
    io.writeOut(JSON.stringify({ mode: "s4", role: "idle", files: files.length }) + "\n");
    return;
  }

  io.writeOut("READY active\n");
  const deadline = io.hrtimeMs() + opts.durationMs;
  let totalEvents = 0;
  let totalBytes = 0;
  let lastFnv = "";
  while (io.hrtimeMs() < deadline) {
    const res = await consumeSseStream(io, kernels, `${opts.url}/s4`, {
      delayEveryBytes: 64 * 1024,
      delayMs: 10,
      captureLast: false,
    });
    totalEvents += res.events;
    totalBytes += res.totalBytes;
    lastFnv = res.fnvHex;
  }
  io.writeOut(
    JSON.stringify({ mode: "s4", role: "active", totalEvents, totalBytes, lastFnv }) + "\n",
  );
}

export async function runHarness(io: HostIO, kernels: KernelPack): Promise<void> {
  const opts = parseCliOpts(io.argv());
  if (opts.mode === "s1") {
    await runS1(io, kernels, opts);
  } else if (opts.mode === "s2a") {
    await runS2a(io, kernels, opts);
  } else if (opts.mode === "s2b") {
    await runS2b(io, kernels, opts);
  } else if (opts.mode === "s3") {
    await runS3(io, kernels, opts);
  } else if (opts.mode === "s4") {
    await runS4(io, kernels, opts);
  } else {
    throw new Error(`Unknown --mode: ${opts.mode}`);
  }
}
