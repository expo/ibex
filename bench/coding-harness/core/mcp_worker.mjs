// Deterministic stdio JSON-RPC 2.0 MCP worker script (executed by both Bun and Ibex arms
// via a persistent stdio child process to benchmark live bidirectional pipe RPC).
import * as readline from "node:readline";
import { createHash } from "node:crypto";

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });

rl.on("line", (line) => {
  const trimmed = line.trim();
  if (!trimmed) return;
  let req;
  try {
    req = JSON.parse(trimmed);
  } catch {
    return;
  }
  const id = req.id;
  if (req.method === "initialize") {
    process.stdout.write(
      JSON.stringify({
        jsonrpc: "2.0",
        id,
        result: { protocolVersion: "2025-03-26", serverInfo: { name: "mock-mcp", version: "1.0.0" } },
      }) + "\n",
    );
  } else if (req.method === "tools/list") {
    process.stdout.write(
      JSON.stringify({
        jsonrpc: "2.0",
        id,
        result: { tools: [{ name: "symbol_lookup" }, { name: "checksum_slice" }] },
      }) + "\n",
    );
  } else if (req.method === "tools/call") {
    const args = (req.params && req.params.arguments) || {};
    const digest = createHash("sha256")
      .update(String(req.params?.name || "") + ":" + JSON.stringify(args))
      .digest("hex")
      .slice(0, 16);
    process.stdout.write(
      JSON.stringify({
        jsonrpc: "2.0",
        id,
        result: { ok: true, digest, seq: Number(args.seq || 0) },
      }) + "\n",
    );
  } else if (req.method === "shutdown") {
    process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id, result: { bye: true } }) + "\n");
    process.exit(0);
  }
});
