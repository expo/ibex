import { createBunHostIO } from "./shims/io-bun.ts";
import { runHarness } from "./core/harness.ts";
import { scanSseFrames } from "./kernels-idiomatic/sse_frame.ts";
import { hashLines, myersDiffLines } from "./kernels-idiomatic/myers_diff.ts";
import { scoreFuzzyBatch } from "./kernels-idiomatic/fuzzy_rank.ts";
import { grepLiteralLines, diffTerminalGrid } from "./kernels-idiomatic/grep_tui.ts";

// @ref LLP 0025#22-five-isolated-headless-arms
const io = createBunHostIO();
await runHarness(io, {
  scanSseFrames,
  hashLines,
  myersDiffLines,
  scoreFuzzyBatch,
  grepLiteralLines,
  diffTerminalGrid,
});
