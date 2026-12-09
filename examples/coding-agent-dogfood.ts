#!/usr/bin/env ibex
// Minimal real coding-agent dogfood harness for `ibex-standalone` (`LLP 0019`, `LLP 0019.002`).
//
// Exercises the full agent stack in one self-contained TypeScript file with zero external helpers:
//   - Local mock Anthropic Messages API via `Ibex.serve` (or real `ANTHROPIC_API_KEY` + `ANTHROPIC_BASE_URL`)
//   - HTTP/1.1 keep-alive connection reuse across multi-turn tool-use loops
//   - Streaming SSE parsing (`TextDecoderStream`) + incremental `tool_use` JSON assembly
//   - Real local tool execution (`Read`, `List`, `Exec` via `node:fs`, `node:child_process`)
//   - Persistent SQLite WAL session store (`node:sqlite` `DatabaseSync`)
//   - Terminal `SIGWINCH` / `stdout.on("resize")` handling
//
// Usage:
//   ibex run examples/coding-agent-dogfood.ts -- --self-test
//   ibex run examples/coding-agent-dogfood.ts -- "List files in crates/"
//   ibex build --aot-leaves-only examples/coding-agent-dogfood.ts -o /tmp/ibex-agent-dogfood

import * as fs from "node:fs";
import * as path from "node:path";
import * as os from "node:os";
import { spawn } from "node:child_process";
import { DatabaseSync } from "node:sqlite";

interface ToolCall {
  id: string;
  name: string;
  input: Record<string, unknown>;
}

interface TurnResult {
  text: string;
  toolCalls: ToolCall[];
  stopReason: string;
  usage: { input_tokens: number; output_tokens: number };
}

function initSessionDb(dbPath: string): DatabaseSync {
  const db = new DatabaseSync(dbPath);
  db.exec(`
    PRAGMA journal_mode = WAL;
    PRAGMA synchronous = NORMAL;
    CREATE TABLE IF NOT EXISTS turns (
      id INTEGER PRIMARY KEY AUTOINCREMENT,
      session_id TEXT NOT NULL,
      role TEXT NOT NULL,
      content TEXT NOT NULL,
      tokens_in INTEGER NOT NULL DEFAULT 0,
      tokens_out INTEGER NOT NULL DEFAULT 0,
      created_at INTEGER NOT NULL
    );
  `);
  return db;
}

async function execTool(
  workspaceRoot: string,
  call: ToolCall,
): Promise<{ content: string; isError: boolean }> {
  const root = path.resolve(workspaceRoot);
  const safePath = (rel: string): string => {
    const abs = path.resolve(root, rel);
    if (abs !== root && !abs.startsWith(root + path.sep)) {
      throw new Error(`path escapes workspace: ${rel}`);
    }
    return abs;
  };

  try {
    if (call.name === "list_dir") {
      const target = safePath(String(call.input.path ?? "."));
      const entries = fs.readdirSync(target).sort().slice(0, 64);
      return { content: entries.join("\n"), isError: false };
    }
    if (call.name === "read_file") {
      const target = safePath(String(call.input.path ?? ""));
      const text = fs.readFileSync(target, "utf8");
      const lines = text.split("\n").slice(0, 120);
      return { content: lines.join("\n"), isError: false };
    }
    if (call.name === "run_cmd") {
      const cmd = String(call.input.command ?? "");
      const args = Array.isArray(call.input.args) ? call.input.args.map(String) : [];
      const out = await new Promise<string>((resolve, reject) => {
        const ch = spawn(cmd, args, { cwd: root });
        let stdout = "";
        let stderr = "";
        ch.on("error", reject);
        ch.stdout.on("data", (d: unknown) => { stdout += String(d); });
        ch.stderr.on("data", (d: unknown) => { stderr += String(d); });
        ch.on("close", (code: number) => {
          resolve(code === 0 ? stdout.trim() : `exit ${code}: ${stderr.trim() || stdout.trim()}`);
        });
      });
      return { content: out, isError: false };
    }
    return { content: `unknown tool: ${call.name}`, isError: true };
  } catch (e: unknown) {
    return { content: `tool error: ${e instanceof Error ? e.message : String(e)}`, isError: true };
  }
}

async function streamAnthropicTurn(
  baseUrl: string,
  apiKey: string,
  model: string,
  messages: unknown[],
  tools: unknown[],
  onDelta?: (text: string) => void,
): Promise<TurnResult> {
  const res = await fetch(`${baseUrl}/v1/messages`, {
    method: "POST",
    headers: {
      "content-type": "application/json",
      "x-api-key": apiKey,
      "anthropic-version": "2023-06-01",
    },
    body: JSON.stringify({
      model,
      max_tokens: 512,
      stream: true,
      tools,
      messages,
    }),
  });
  if (!res.ok || !res.body) {
    throw new Error(`API error ${res.status}: ${await res.text()}`);
  }

  let text = "";
  const toolCalls: ToolCall[] = [];
  let activeTool: { id: string; name: string; json: string } | null = null;
  let stopReason = "end_turn";
  const usage = { input_tokens: 0, output_tokens: 0 };

  const reader = res.body.pipeThrough(new TextDecoderStream()).getReader();
  let buf = "";
  while (true) {
    const { value, done } = await reader.read();
    if (done) break;
    buf += value;
    let sep = buf.indexOf("\n\n");
    while (sep !== -1) {
      const frame = buf.slice(0, sep);
      buf = buf.slice(sep + 2);
      for (const line of frame.split("\n")) {
        if (!line.startsWith("data:")) continue;
        const payload = line.slice(5).trim();
        if (!payload || payload === "[DONE]") continue;
        const ev = JSON.parse(payload);
        if (ev.type === "message_start" && ev.message?.usage) {
          usage.input_tokens = ev.message.usage.input_tokens ?? 0;
        } else if (ev.type === "content_block_start" && ev.content_block?.type === "tool_use") {
          activeTool = { id: ev.content_block.id, name: ev.content_block.name, json: "" };
        } else if (ev.type === "content_block_delta") {
          if (ev.delta?.type === "text_delta") {
            text += ev.delta.text;
            onDelta?.(ev.delta.text);
          } else if (ev.delta?.type === "input_json_delta" && activeTool) {
            activeTool.json += ev.delta.partial_json;
          }
        } else if (ev.type === "content_block_stop" && activeTool) {
          toolCalls.push({
            id: activeTool.id,
            name: activeTool.name,
            input: JSON.parse(activeTool.json || "{}"),
          });
          activeTool = null;
        } else if (ev.type === "message_delta") {
          if (ev.delta?.stop_reason) stopReason = ev.delta.stop_reason;
          if (ev.usage?.output_tokens) usage.output_tokens = ev.usage.output_tokens;
        }
      }
      sep = buf.indexOf("\n\n");
    }
  }
  return { text, toolCalls, stopReason, usage };
}

function startLocalMockApi() {
  let reqNum = 0;
  return Ibex.serve({
    port: 0,
    hostname: "127.0.0.1",
    async fetch(req) {
      const u = new URL(req.url);
      if (u.pathname !== "/v1/messages" || req.method !== "POST") {
        return new Response("not found", { status: 404 });
      }
      reqNum++;
      const body = await req.json();
      const enc = new TextEncoder();
      const emitSse = (events: Array<[string, unknown]>) => {
        let idx = 0;
        return new Response(
          new ReadableStream({
            pull(ctrl) {
              if (idx >= events.length) { ctrl.close(); return; }
              const [name, data] = events[idx++];
              ctrl.enqueue(enc.encode(`event: ${name}\ndata: ${JSON.stringify(data)}\n\n`));
            },
          }),
          { headers: { "content-type": "text/event-stream; charset=utf-8" } },
        );
      };

      // Turn 1: request list_dir + run_cmd tools
      if (reqNum === 1) {
        return emitSse([
          ["message_start", { type: "message_start", message: { id: "msg_1", usage: { input_tokens: 120, output_tokens: 1 } } }],
          ["content_block_start", { type: "content_block_start", index: 0, content_block: { type: "text", text: "" } }],
          ["content_block_delta", { type: "content_block_delta", index: 0, delta: { type: "text_delta", text: "Inspecting workspace..." } }],
          ["content_block_stop", { type: "content_block_stop", index: 0 }],
          ["content_block_start", { type: "content_block_start", index: 1, content_block: { type: "tool_use", id: "toolu_list", name: "list_dir", input: {} } }],
          ["content_block_delta", { type: "content_block_delta", index: 1, delta: { type: "input_json_delta", partial_json: '{"path":"."}' } }],
          ["content_block_stop", { type: "content_block_stop", index: 1 }],
          ["content_block_start", { type: "content_block_start", index: 2, content_block: { type: "tool_use", id: "toolu_cmd", name: "run_cmd", input: {} } }],
          ["content_block_delta", { type: "content_block_delta", index: 2, delta: { type: "input_json_delta", partial_json: '{"command":"/bin/echo","args":["ibex-tool-ok"]}' } }],
          ["content_block_stop", { type: "content_block_stop", index: 2 }],
          ["message_delta", { type: "message_delta", delta: { stop_reason: "tool_use" }, usage: { output_tokens: 48 } }],
          ["message_stop", { type: "message_stop" }],
        ]);
      }

      // Turn 2: inspect tool results and produce final answer
      const lastMsg = body.messages[body.messages.length - 1];
      const toolSummary = Array.isArray(lastMsg?.content)
        ? lastMsg.content.map((b: any) => `${b.tool_use_id}=${String(b.content).split("\n").length}lines`).join(",")
        : "none";
      return emitSse([
        ["message_start", { type: "message_start", message: { id: "msg_2", usage: { input_tokens: 240, output_tokens: 1 } } }],
        ["content_block_start", { type: "content_block_start", index: 0, content_block: { type: "text", text: "" } }],
        ["content_block_delta", { type: "content_block_delta", index: 0, delta: { type: "text_delta", text: `Done (${toolSummary}).` } }],
        ["content_block_stop", { type: "content_block_stop", index: 0 }],
        ["message_delta", { type: "message_delta", delta: { stop_reason: "end_turn" }, usage: { output_tokens: 24 } }],
        ["message_stop", { type: "message_stop" }],
      ]);
    },
  });
}

const TOOLS = [
  {
    name: "list_dir",
    description: "List directory entries inside workspace",
    input_schema: { type: "object", properties: { path: { type: "string" } } },
  },
  {
    name: "read_file",
    description: "Read up to 120 lines of a workspace file",
    input_schema: { type: "object", properties: { path: { type: "string" } }, required: ["path"] },
  },
  {
    name: "run_cmd",
    description: "Run an executable with argv",
    input_schema: {
      type: "object",
      properties: { command: { type: "string" }, args: { type: "array", items: { type: "string" } } },
      required: ["command"],
    },
  },
];

async function main() {
  const args = process.argv.slice(2);
  const selfTest = args.includes("--self-test") || !process.env.ANTHROPIC_API_KEY;
  const prompt = args.filter((a) => a !== "--self-test").join(" ") || "Inspect workspace and echo status.";

  let resizeCount = 0;
  const onResize = () => { resizeCount++; };
  process.stdout.on("resize", onResize);

  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "ibex-agent-dogfood-"));
  const dbPath = path.join(tmpDir, "session.sqlite");
  const db = initSessionDb(dbPath);
  const insertTurn = db.prepare(
    "INSERT INTO turns (session_id, role, content, tokens_in, tokens_out, created_at) VALUES (?, ?, ?, ?, ?, ?)",
  );

  const mockServer = selfTest ? startLocalMockApi() : null;
  const baseUrl = mockServer
    ? mockServer.url.slice(0, -1)
    : (process.env.ANTHROPIC_BASE_URL || "https://api.anthropic.com").replace(/\/$/, "");
  const apiKey = selfTest ? "sk-ant-local-mock" : (process.env.ANTHROPIC_API_KEY || "");
  const model = process.env.ANTHROPIC_MODEL || "claude-sonnet-4-6";
  const sessionId = crypto.randomUUID();
  const workspaceRoot = process.cwd();

  const messages: unknown[] = [{ role: "user", content: prompt }];
  insertTurn.run(sessionId, "user", prompt, 0, 0, Date.now());

  const t0 = performance.now();
  let finalText = "";
  let toolExecs = 0;
  let totalTurns = 0;

  try {
    for (let step = 0; step < 6; step++) {
      totalTurns++;
      const turn = await streamAnthropicTurn(
        baseUrl,
        apiKey,
        model,
        messages,
        TOOLS,
        selfTest ? undefined : (d) => process.stdout.write(d),
      );
      if (!selfTest && turn.text) process.stdout.write("\n");
      finalText = turn.text;
      insertTurn.run(sessionId, "assistant", turn.text, turn.usage.input_tokens, turn.usage.output_tokens, Date.now());

      if (turn.toolCalls.length === 0) break;

      const assistantBlocks: unknown[] = [];
      if (turn.text) assistantBlocks.push({ type: "text", text: turn.text });
      for (const tc of turn.toolCalls) {
        assistantBlocks.push({ type: "tool_use", id: tc.id, name: tc.name, input: tc.input });
      }
      messages.push({ role: "assistant", content: assistantBlocks });

      const toolResults: unknown[] = [];
      for (const tc of turn.toolCalls) {
        toolExecs++;
        const r = await execTool(workspaceRoot, tc);
        toolResults.push({ type: "tool_result", tool_use_id: tc.id, content: r.content, is_error: r.isError });
      }
      messages.push({ role: "user", content: toolResults });
    }

    const row = db.prepare("SELECT COUNT(*) as n FROM turns WHERE session_id = ?").get(sessionId) as { n: number };
    const elapsedMs = Number((performance.now() - t0).toFixed(2));
    if (selfTest) {
      console.log(JSON.stringify({
        ok: true,
        turns: totalTurns,
        toolExecs,
        dbTurns: row.n,
        finalText,
        resizeCount,
        windowSize: process.stdout.getWindowSize(),
        elapsedMs,
      }));
    }
  } finally {
    process.stdout.off("resize", onResize);
    db.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
    if (mockServer) await mockServer.stop(true);
  }
}

await main();
