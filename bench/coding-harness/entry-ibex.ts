import { createIbexHostIO } from "./shims/io-ibex.ts";
import { runHarness } from "./core/harness.ts";
import { scanSseFrames } from "./kernels/sse_frame.ibx.ts";
import { hashLines, myersDiffLines } from "./kernels/myers_diff.ibx.ts";
import { scoreFuzzyBatch } from "./kernels/fuzzy_rank.ibx.ts";
import { grepLiteralLines, diffTerminalGrid } from "./kernels/grep_tui.ibx.ts";

// @ref LLP 0025#22-five-isolated-headless-arms
const io = createIbexHostIO();
await runHarness(io, {
  scanSseFrames,
  hashLines,
  myersDiffLines,
  scoreFuzzyBatch,
  grepLiteralLines,
  diffTerminalGrid,
});
