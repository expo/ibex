import type { HostIO, KernelPack } from "../shims/host_io.ts";
import {
  BUILTIN_TOOL_SPECS,
  GitIgnoreMatcher,
  PermissionEngine,
  buildSystemPromptFingerprint,
  validateSchema,
} from "./tools_registry.ts";
import { StreamingMarkdownRenderer, TerminalCompositor } from "./markdown_tui.ts";
import { AnthropicStreamAssembler, ContextWindowManager } from "./anthropic_stream.ts";

// @ref LLP 0025#32-shared-modules-700900-loc-total-every-file--1500-lines
interface CliOpts {
  mode: string;
  url: string;
  repo: string;
  db: string;
  mcpScript: string;
  nodeBin: string;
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
    mcpScript: "",
    nodeBin: "node",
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
    else if (a === "--mcp-script" && i + 1 < argv.length) opts.mcpScript = argv[++i];
    else if (a === "--node-bin" && i + 1 < argv.length) opts.nodeBin = argv[++i];
    else if (a === "--gzip") opts.gzip = true;
    else if (a === "--mb" && i + 1 < argv.length) opts.mb = Number(argv[++i]) || 64;
    else if (a === "--delay-ms" && i + 1 < argv.length) opts.delayMs = Number(argv[++i]) || 0;
    else if (a === "--duration-ms" && i + 1 < argv.length) opts.durationMs = Number(argv[++i]) || 5000;
    else if (a === "--role" && i + 1 < argv.length) opts.role = argv[++i];
  }
  return opts;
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
  parsedEvents: number;
  validTools: number;
  renderedLines: number;
  tuiFrames: number;
  tuiAnsiBytes: number;
  tuiHashHex: string;
  tokenHashHex: string;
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
    parseAnthropicJson?: boolean;
    renderTuiEvery?: number;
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

  const assembler = opts.parseAnthropicJson ? new AnthropicStreamAssembler() : null;
  const md = opts.parseAnthropicJson ? new StreamingMarkdownRenderer() : null;
  const tui = opts.renderTuiEvery ? new TerminalCompositor(40, 120) : null;
  const renderEvery = opts.renderTuiEvery ?? 0;

  let events = 0;
  let totalBytes = 0;
  let bytesSinceDelay = 0;
  let eventsInBatch = 0;
  let batchCpuAcc = 0;
  let totalCpuMs = 0;
  let sinceRender = 0;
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
      const clamped = Math.min(n, spansCap);
      if (assembler && clamped > 0) {
        for (let k = 0; k < clamped; k++) {
          const pStart = outSpans[k * 2];
          const pLen = outSpans[k * 2 + 1];
          const payload = td.decode(buf.subarray(pStart, pStart + pLen));
          if (opts.captureLast && k === clamped - 1) lastPayload = payload;
          const textDelta = assembler.feedDataPayload(payload);
          if (textDelta && md) md.appendDelta(textDelta);
          if (tui && md && renderEvery > 0) {
            sinceRender++;
            if (sinceRender >= renderEvery) {
              sinceRender = 0;
              tui.renderFrame(
                kernels,
                md.lines,
                `events=${events + k + 1} tools=${assembler.validToolCalls} chars=${assembler.textChars}`,
              );
            }
          }
        }
      } else if (clamped > 0 && opts.captureLast) {
        const lastIdx = clamped - 1;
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

  if (md) md.flush();
  if (tui && md && assembler) {
    tui.renderFrame(
      kernels,
      md.lines,
      `done events=${events} tools=${assembler.validToolCalls} chars=${assembler.textChars}`,
    );
  }

  return {
    events,
    totalBytes,
    fnvHex: hexU32(outMeta[1]),
    lastPayload,
    batchMs,
    totalCpuMs,
    parsedEvents: assembler?.parsedEvents ?? 0,
    validTools: assembler?.validToolCalls ?? 0,
    renderedLines: md?.lines.length ?? 0,
    tuiFrames: tui?.totalFrames ?? 0,
    tuiAnsiBytes: tui?.totalAnsiBytes ?? 0,
    tuiHashHex: tui ? hexU32(tui.frameHash) : "00000000",
    tokenHashHex: assembler ? hexU32(assembler.tokenDigest) : "00000000",
  };
}

function applyEditedFile(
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
): { patched: string; hunks: number; opCount: number; unifiedDiff: string } {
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
  const diffLines: string[] = [];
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
        diffLines.push(`@@ -${idx + 1},1 +${lines.length + 1},1 @@`);
      }
      const s = scratch.aStarts[idx];
      const l = scratch.aLens[idx];
      diffLines.push("-" + td.decode(aBytes.subarray(s, s + l)));
    } else if (kind === 2) {
      if (!inChange) {
        hunks++;
        inChange = true;
        diffLines.push(`@@ -${idx + 1},1 +${lines.length + 1},1 @@`);
      }
      const s = scratch.bStarts[idx];
      const l = scratch.bLens[idx];
      const txt = td.decode(bBytes.subarray(s, s + l));
      lines.push(txt);
      diffLines.push("+" + txt);
    }
  }
  const patched = lines.join("\n") + "\n";
  if (patched !== newText) {
    throw new Error(`patched mismatch (len ${patched.length} vs ${newText.length})`);
  }
  return { patched, hunks, opCount, unifiedDiff: diffLines.join("\n") };
}

async function runS1(io: HostIO, kernels: KernelPack, opts: CliOpts): Promise<void> {
  // Boot realistic Claude Code startup state: tool schemas, permission policy, .gitignore, config.
  const promptMeta = buildSystemPromptFingerprint();
  const perms = new PermissionEngine();
  const gitignore = new GitIgnoreMatcher(io.readFileUtf8(`${opts.repo}/.gitignore`));
  const targetRel = "pkg00/mod00/file0000.ts";
  if (gitignore.isIgnored(targetRel)) throw new Error("unexpectedly ignored");
  if (!perms.evaluate("Read", targetRel).allowed) throw new Error("permission denied");

  const streamRes = await consumeSseStream(io, kernels, `${opts.url}/s1`, {
    captureLast: true,
    parseAnthropicJson: true,
    renderTuiEvery: 2,
  });
  const content = io.readFileUtf8(`${opts.repo}/${targetRel}`);
  const readSha = io.sha256Hex(content);
  const digestSha256 = io.sha256Hex(
    JSON.stringify({
      promptMeta,
      events: streamRes.events,
      parsedEvents: streamRes.parsedEvents,
      validTools: streamRes.validTools,
      fnvHex: streamRes.fnvHex,
      tuiHashHex: streamRes.tuiHashHex,
      readLen: content.length,
      readSha,
    }),
  );
  io.writeOut(
    JSON.stringify({
      mode: "s1",
      events: streamRes.events,
      validTools: streamRes.validTools,
      fnvHex: streamRes.fnvHex,
      readLen: content.length,
      digestSha256,
    }) + "\n",
  );
}

async function runS2a(io: HostIO, kernels: KernelPack, opts: CliOpts): Promise<void> {
  // 25,000 Anthropic-format SSE JSON events: text_delta (with Markdown + fenced TS/diff),
  // thinking_delta, and multi-chunk tool_use input_json_delta validated against JSON Schema,
  // with 120x40 ANSI TUI frame diffing every 250 events (100 full rendered frames).
  const tStart = io.hrtimeMs();
  const streamRes = await consumeSseStream(io, kernels, `${opts.url}/s2a`, {
    checkpointEvery: 250,
    captureLast: true,
    parseAnthropicJson: true,
    renderTuiEvery: 250,
  });
  const wallMs = io.hrtimeMs() - tStart;
  const sorted = streamRes.batchMs.slice().sort((a, b) => a - b);
  const digestSha256 = io.sha256Hex(
    JSON.stringify({
      events: streamRes.events,
      parsedEvents: streamRes.parsedEvents,
      validTools: streamRes.validTools,
      renderedLines: streamRes.renderedLines,
      tuiFrames: streamRes.tuiFrames,
      tuiAnsiBytes: streamRes.tuiAnsiBytes,
      tuiHashHex: streamRes.tuiHashHex,
      tokenHashHex: streamRes.tokenHashHex,
      totalBytes: streamRes.totalBytes,
      fnvHex: streamRes.fnvHex,
      lastPayload: streamRes.lastPayload,
    }),
  );
  io.writeOut(
    JSON.stringify({
      mode: "s2a",
      events: streamRes.events,
      parsedEvents: streamRes.parsedEvents,
      validTools: streamRes.validTools,
      tuiFrames: streamRes.tuiFrames,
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
  const perms = new PermissionEngine();
  const gitignore = new GitIgnoreMatcher(io.readFileUtf8(`${opts.repo}/.gitignore`));

  // 1. Walk 5,000-file repo + apply .gitignore + 20 fuzzy-find queries
  const tFuzzy0 = io.hrtimeMs();
  const rawPaths = io.readdirRecursive(opts.repo);
  const relPaths: string[] = [];
  for (let i = 0; i < rawPaths.length; i++) {
    const rp = rawPaths[i];
    if (!gitignore.isIgnored(rp, false)) relPaths.push(rp);
  }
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

  // 2. Full-repo content grep across 1,000 source files (literal kernel + JS regex filter)
  const tGrep0 = io.hrtimeMs();
  const grepNeedles = [
    { needle: "export function compute_", ignoreCase: 0 },
    { needle: "TOKEN_BUDGET_GUARD", ignoreCase: 1 },
    { needle: "retryWithBackoff", ignoreCase: 0 },
  ];
  const encodedNeedles = grepNeedles.map((g) => ({
    bytes: te.encode(g.needle),
    ignoreCase: g.ignoreCase,
  }));
  const grepLineBuf = new Int32Array(64);
  const regexFilter = /export\s+(?:async\s+)?function\s+(compute|retryWithBackoff)\w*\(/;
  let grepHits = 0;
  let regexHits = 0;
  let grepBytesRead = 0;
  const grepStride = Math.max(1, Math.floor(numPaths / 1000));
  for (let i = 0; i < numPaths; i += grepStride) {
    const rel = relPaths[i];
    if (!rel.endsWith(".ts")) continue;
    const raw = io.readFileBytes(`${opts.repo}/${rel}`);
    grepBytesRead += raw.byteLength;
    for (let ni = 0; ni < encodedNeedles.length; ni++) {
      const g = encodedNeedles[ni];
      const cnt = kernels.grepLiteralLines(raw, raw.byteLength, g.bytes, g.bytes.byteLength, g.ignoreCase, grepLineBuf, 64);
      grepHits += cnt;
      if (ni === 0 && cnt > 0) {
        if (regexFilter.test(td.decode(raw))) regexHits++;
      }
    }
  }
  const grepMs = io.hrtimeMs() - tGrep0;
  const grepDigest = io.sha256Hex(`${grepHits}:${regexHits}:${grepBytesRead}`);

  // 3. 50 multi-hunk unified diffs + patch writes + TUI diff rendering
  const tDiff0 = io.hrtimeMs();
  const maxD = 64;
  const width = 2 * maxD + 3;
  const diffScratch = {
    aHashes: new Int32Array(1024),
    aStarts: new Int32Array(1024),
    aLens: new Int32Array(1024),
    bHashes: new Int32Array(1024),
    bStarts: new Int32Array(1024),
    bLens: new Int32Array(1024),
    scratchV: new Int32Array(width),
    trace: new Int32Array((maxD + 1) * width),
    outOps: new Int32Array(2048),
    maxD,
  };
  const diffMd = new StreamingMarkdownRenderer();
  const diffTui = new TerminalCompositor(40, 120);
  const patchedRecords: string[] = [];
  let totalHunks = 0;
  const tsPaths = relPaths.filter((p) => p.endsWith(".ts"));
  const step = Math.max(1, Math.floor(tsPaths.length / 50));
  const editSpec = BUILTIN_TOOL_SPECS.find((t) => t.name === "Edit")!;
  for (let k = 0; k < 50 && k * step < tsPaths.length; k++) {
    const rel = tsPaths[k * step];
    if (!perms.evaluate("Edit", rel).allowed) throw new Error("edit denied: " + rel);
    const fullPath = `${opts.repo}/${rel}`;
    const oldText = io.readFileUtf8(fullPath);
    const oldLines = oldText.endsWith("\n") ? oldText.slice(0, -1).split("\n") : oldText.split("\n");
    const newLines = oldLines.slice();
    newLines[0] = `// patched-header-${k}: ${rel}`;
    const mid = Math.min(newLines.length - 1, 60);
    newLines[mid] = `  const revised_${k} = value + ${(k + 1) * 7};`;
    newLines.splice(mid + 1, 0, `  const audit_${k} = revised_${k} ^ 0x5a5a;`);
    newLines.push(`export const PATCH_TAG_${k} = ${k};`);
    const newText = newLines.join("\n") + "\n";

    // Validate tool call schema like Claude Code's tool runner
    const issues = validateSchema(editSpec.inputSchema, {
      file_path: rel,
      old_string: oldLines[0],
      new_string: newLines[0],
    });
    if (issues.length !== 0) throw new Error("schema validation failed");

    const res = applyEditedFile(kernels, oldText, newText, te, td, diffScratch);
    totalHunks += res.hunks;
    io.writeFileUtf8(fullPath, res.patched);
    diffMd.appendDelta("```diff\n" + res.unifiedDiff + "\n```\n");
    if ((k + 1) % 5 === 0) {
      diffTui.renderFrame(kernels, diffMd.lines, `diff ${k + 1}/50 hunks=${totalHunks}`);
    }
    patchedRecords.push(`${rel}:${res.hunks}:${res.opCount}:${io.sha256Hex(res.patched)}`);
  }
  const diffMs = io.hrtimeMs() - tDiff0;
  const patchedSha256 = io.sha256Hex(patchedRecords.join("\n") + "|" + hexU32(diffTui.frameHash));

  // 4. Concurrent tool spawns (2 batches of 5 parallel `/bin/echo`) + live stdio JSON-RPC MCP worker (25 RPC calls)
  const tSpawn0 = io.hrtimeMs();
  const spawnOuts: string[] = [];
  for (let batch = 0; batch < 2; batch++) {
    const jobs: Array<Promise<{ stdout: string; exitCode: number }>> = [];
    for (let i = 0; i < 5; i++) {
      const idx = batch * 5 + i;
      if (!perms.evaluate("Bash", "/bin/echo").allowed) throw new Error("bash denied");
      jobs.push(io.spawn("/bin/echo", [`tool-step-${idx}`, `ok-${idx * 13}`]));
    }
    const results = await Promise.all(jobs);
    for (let i = 0; i < results.length; i++) {
      if (results[i].exitCode !== 0) throw new Error(`spawn exit ${results[i].exitCode}`);
      spawnOuts.push(results[i].stdout.trim());
    }
  }
  let mcpDigest = "none";
  if (opts.mcpScript) {
    const mcp = io.spawnStdio(opts.nodeBin, [opts.mcpScript]);
    const mcpResults: string[] = [];
    mcp.writeLine(JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: {} }));
    const initLine = await mcp.readLine();
    if (!initLine) throw new Error("mcp initialize EOF");
    mcpResults.push(JSON.parse(initLine).result.serverInfo.name);

    mcp.writeLine(JSON.stringify({ jsonrpc: "2.0", id: 2, method: "tools/list", params: {} }));
    const listLine = await mcp.readLine();
    if (!listLine) throw new Error("mcp tools/list EOF");
    mcpResults.push(String(JSON.parse(listLine).result.tools.length));

    for (let seq = 1; seq <= 25; seq++) {
      mcp.writeLine(
        JSON.stringify({
          jsonrpc: "2.0",
          id: seq + 2,
          method: "tools/call",
          params: {
            name: seq % 2 === 0 ? "symbol_lookup" : "checksum_slice",
            arguments: { seq, file: relPaths[(seq * 37) % numPaths], line: seq * 3 },
          },
        }),
      );
      const reply = await mcp.readLine();
      if (!reply) throw new Error(`mcp tools/call EOF at seq=${seq}`);
      const parsed = JSON.parse(reply);
      mcpResults.push(`${parsed.id}:${parsed.result.digest}`);
    }
    mcp.writeLine(JSON.stringify({ jsonrpc: "2.0", id: 999, method: "shutdown" }));
    await mcp.readLine();
    await mcp.close();
    mcpDigest = io.sha256Hex(mcpResults.join("|"));
  }
  const spawnMs = io.hrtimeMs() - tSpawn0;
  const spawnDigest = io.sha256Hex(spawnOuts.join("\n") + "|" + mcpDigest);

  // 5. 300-turn SQLite session persistence + realistic in-memory context window + compaction every 50 turns
  const tSql0 = io.hrtimeMs();
  const db = io.openDb(opts.db);
  db.exec(
    "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;" +
      "CREATE TABLE IF NOT EXISTS turns (id INTEGER PRIMARY KEY, role TEXT NOT NULL, tool TEXT NOT NULL, content TEXT NOT NULL, tokens INTEGER NOT NULL);" +
      "CREATE TABLE IF NOT EXISTS summaries (id INTEGER PRIMARY KEY AUTOINCREMENT, upto_turn INTEGER NOT NULL, digest TEXT NOT NULL);",
  );
  const insTurn = db.prepare("INSERT INTO turns (id, role, tool, content, tokens) VALUES (?, ?, ?, ?, ?)");
  const insSummary = db.prepare("INSERT INTO summaries (upto_turn, digest) VALUES (?, ?)");
  const selWindow = db.prepare("SELECT id, role, tool, content, tokens FROM turns WHERE id <= ? ORDER BY id ASC");
  const delWindow = db.prepare("DELETE FROM turns WHERE id <= ?");

  const ctxWin = new ContextWindowManager(48000);
  let markPauseMs = 0;
  for (let turn = 1; turn <= 300; turn++) {
    const role: "user" | "assistant" = turn % 2 === 1 ? "user" : "assistant";
    const tool = turn % 5 === 0 ? "Edit" : turn % 3 === 0 ? "Grep" : "Read";
    const file = relPaths[(turn * 19) % numPaths];
    const bodyText = `turn=${turn}|role=${role}|tool=${tool}|file=${file}|body=${"delta-token-payload-".repeat(24)}${turn}`;
    const toks = 180 + (turn % 95);
    ctxWin.push({
      turn,
      role,
      tool,
      file,
      tokens: toks,
      blocks: [
        { type: "text", text: bodyText },
        { type: "tool_result", text: `ok:${file}:${turn}` },
      ],
    });
    insTurn.run(turn, role, tool, bodyText, toks);

    if (turn % 50 === 0 && turn < 300) {
      const rows = selWindow.all(turn);
      const compactInput = rows.map((r) => `${r.id}:${r.role}:${r.tool}:${r.tokens}:${r.content}`).join("\n");
      insSummary.run(turn, io.sha256Hex(compactInput));
      delWindow.run(turn);
    }

    if (turn === 10 || turn === 300) {
      const mp0 = io.hrtimeMs();
      await pingMark(io, opts.url, turn === 10 ? "turn10" : "turn200");
      markPauseMs += io.hrtimeMs() - mp0;
    }
  }
  db.close();
  const sqliteMs = io.hrtimeMs() - tSql0 - markPauseMs;

  // 6. Cold reopen & transcript verification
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
      ctxCompactions: ctxWin.compactions,
      ctxTail: ctxWin.snapshotDigestSource(),
    }),
  );
  const resumeMs = io.hrtimeMs() - tRes0;
  const totalMs = io.hrtimeMs() - tAll0 - markPauseMs;

  const digestSha256 = io.sha256Hex(
    JSON.stringify({ numPaths, totalHunks, fuzzyDigest, grepDigest, patchedSha256, spawnDigest, transcriptSha256 }),
  );
  io.writeOut(
    JSON.stringify({
      mode: "s3",
      numPaths,
      grepHits,
      regexHits,
      totalHunks,
      fuzzyMs: Number(fuzzyMs.toFixed(3)),
      grepMs: Number(grepMs.toFixed(3)),
      diffMs: Number(diffMs.toFixed(3)),
      spawnMs: Number(spawnMs.toFixed(3)),
      sqliteMs: Number(sqliteMs.toFixed(3)),
      resumeMs: Number(resumeMs.toFixed(3)),
      totalMs: Number(totalMs.toFixed(3)),
      fuzzyDigest,
      grepDigest,
      patchedSha256,
      spawnDigest,
      transcriptSha256,
      digestSha256,
    }) + "\n",
  );
}

async function runS4(io: HostIO, kernels: KernelPack, opts: CliOpts): Promise<void> {
  // Both idle and active tabs boot the full tool registry, .gitignore, and a realistic warm
  // in-memory context window (~200 recent turns) like real long-lived Claude Code tabs.
  const gitignore = new GitIgnoreMatcher(opts.repo ? io.readFileUtf8(`${opts.repo}/.gitignore`) : "");
  const ctx = new ContextWindowManager(64000);
  if (opts.role === "idle") {
    const rawFiles = opts.repo ? io.readdirRecursive(opts.repo) : [];
    const files = rawFiles.filter((f) => !gitignore.isIgnored(f, false));
    for (let t = 1; t <= 40; t++) {
      ctx.push({
        turn: t,
        role: t % 2 === 1 ? "user" : "assistant",
        tool: "Read",
        file: files[t % Math.max(1, files.length)] || "index.ts",
        tokens: 240,
        blocks: [{ type: "text", text: `idle-session-turn-${t}-` + "context-".repeat(16) }],
      });
    }
    io.writeOut(`READY idle ${files.length}\n`);
    await io.sleepMs(opts.durationMs);
    io.writeOut(JSON.stringify({ mode: "s4", role: "idle", files: files.length, ctx: ctx.size() }) + "\n");
    return;
  }

  io.writeOut("READY active\n");
  const deadline = io.hrtimeMs() + opts.durationMs;
  let totalEvents = 0;
  let totalBytes = 0;
  let lastFnv = "";
  let totalTuiFrames = 0;
  while (io.hrtimeMs() < deadline) {
    const res = await consumeSseStream(io, kernels, `${opts.url}/s4`, {
      delayEveryBytes: 64 * 1024,
      delayMs: 10,
      captureLast: false,
      parseAnthropicJson: true,
      renderTuiEvery: 200,
    });
    totalEvents += res.events;
    totalBytes += res.totalBytes;
    totalTuiFrames += res.tuiFrames;
    lastFnv = res.fnvHex;
  }
  io.writeOut(
    JSON.stringify({ mode: "s4", role: "active", totalEvents, totalBytes, totalTuiFrames, lastFnv }) + "\n",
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
