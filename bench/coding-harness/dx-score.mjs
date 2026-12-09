#!/usr/bin/env node
// @ref LLP 0025#51-primary-continuous-dx-ratchet-soundness-partitioned-frozen-repair-corpus-0-zero-variance
// Soundness-partitioned `$0` `.ibx.ts` authoring & verifier DX scorer.
//
// Invariant:
//   - `dx-corpus/invalid-must-reject/*.ibx.ts` MUST have 0% verified clean (hard soundness gate!).
//   - `dx-corpus/valid-rejected/*.ibx.ts` tracks monotonic `% verified clean` and Farkas discharge rate.

import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, "../..");
const IBEX3C = process.env.IBEX3C || path.join(REPO_ROOT, "target/release/ibex3c");

function runJson(args) {
  const r = spawnSync(IBEX3C, args, { cwd: REPO_ROOT, encoding: "utf8" });
  const raw = (r.stdout || "").trim();
  let parsed = null;
  try {
    parsed = raw ? JSON.parse(raw) : null;
  } catch {
    parsed = null;
  }
  return { status: r.status ?? 1, parsed, stdout: r.stdout || "", stderr: r.stderr || "" };
}

function listDrafts(dir) {
  if (!fs.existsSync(dir)) return [];
  return fs
    .readdirSync(dir)
    .filter((f) => f.endsWith(".ibx.ts"))
    .sort()
    .map((f) => path.join(dir, f));
}

function isActionable(diags) {
  if (!Array.isArray(diags) || diags.length === 0) return false;
  return diags.every(
    (d) =>
      typeof d.code === "string" &&
      d.code.length > 0 &&
      typeof d.why === "string" &&
      d.why.trim().length > 0 &&
      typeof d.fix === "string" &&
      d.fix.trim().length > 0,
  );
}

function scoreFile(filePath, tmpDir) {
  const rel = path.relative(__dirname, filePath);
  const v = runJson(["--ibx", "--verify", "--certify-strict", "--diagnostics-json", filePath]);
  const verifiedClean = v.status === 0 && v.parsed?.ok === true;
  const diags = Array.isArray(v.parsed?.diagnostics) ? v.parsed.diagnostics : [];
  const obligations = Array.isArray(v.parsed?.obligations) ? v.parsed.obligations : [];

  let proved = 0;
  let residual = 0;
  let refuted = 0;
  for (const ob of obligations) {
    if (ob.status === "proved") proved++;
    else if (ob.status === "residual") residual++;
    else if (ob.status === "refuted") refuted++;
  }

  // Test 1-step behavior-preserving `--fix-dry-run` AND opt-in `--fix-dry-run --fix-contracts`
  // separately on rejected drafts (LLP 0026.002 §2.5).
  let fixApplied = false;
  let fixVerifiedClean = false;
  let fixContractsApplied = false;
  let fixContractsVerifiedClean = false;
  if (!verifiedClean) {
    const fix = runJson(["--ibx", "--fix-dry-run", "--diagnostics-json", filePath]);
    if (fix.parsed && fix.parsed.editsApplied > 0 && typeof fix.parsed.fixedSource === "string") {
      fixApplied = true;
      if (fix.status === 0 && fix.parsed.ok === true) {
        const tmpFile = path.join(tmpDir, "fix_" + path.basename(filePath));
        fs.writeFileSync(tmpFile, fix.parsed.fixedSource, "utf8");
        const v2 = runJson(["--ibx", "--verify", "--certify-strict", "--diagnostics-json", tmpFile]);
        fixVerifiedClean = v2.status === 0 && v2.parsed?.ok === true;
      }
    }
    const fixC = runJson([
      "--ibx",
      "--fix-dry-run",
      "--fix-contracts",
      "--diagnostics-json",
      filePath,
    ]);
    if (fixC.parsed && fixC.parsed.editsApplied > 0 && typeof fixC.parsed.fixedSource === "string") {
      fixContractsApplied = true;
      if (fixC.status === 0 && fixC.parsed.ok === true) {
        const tmpFile = path.join(tmpDir, "fixc_" + path.basename(filePath));
        fs.writeFileSync(tmpFile, fixC.parsed.fixedSource, "utf8");
        const v3 = runJson(["--ibx", "--verify", "--certify-strict", "--diagnostics-json", tmpFile]);
        fixContractsVerifiedClean = v3.status === 0 && v3.parsed?.ok === true;
      }
    }
  }

  return {
    file: rel,
    verifiedClean,
    diagCount: diags.length,
    codes: Array.from(new Set(diags.map((d) => d.code))).sort(),
    actionable: verifiedClean ? true : isActionable(diags),
    proved,
    residual,
    refuted,
    fixApplied,
    fixVerifiedClean,
    fixContractsApplied,
    fixContractsVerifiedClean,
  };
}

function summarize(items) {
  const total = items.length;
  const verifiedClean = items.filter((x) => x.verifiedClean).length;
  const actionable = items.filter((x) => !x.verifiedClean && x.actionable).length;
  const rejected = total - verifiedClean;
  const fixApplied = items.filter((x) => x.fixApplied).length;
  const fixVerifiedClean = items.filter((x) => x.fixVerifiedClean).length;
  const fixContractsApplied = items.filter((x) => x.fixContractsApplied).length;
  const fixContractsVerifiedClean = items.filter((x) => x.fixContractsVerifiedClean).length;
  const proved = items.reduce((a, x) => a + x.proved, 0);
  const residual = items.reduce((a, x) => a + x.residual, 0);
  const refuted = items.reduce((a, x) => a + x.refuted, 0);
  const denom = proved + residual;
  return {
    total,
    verifiedClean,
    verifiedPct: total ? Number(((verifiedClean * 100) / total).toFixed(1)) : 0,
    actionableOfRejected: rejected ? `${actionable}/${rejected}` : "0/0",
    actionablePct: rejected ? Number(((actionable * 100) / rejected).toFixed(1)) : 100,
    fixApplied,
    fixVerifiedClean,
    fixVerifiedPct: total ? Number(((fixVerifiedClean * 100) / total).toFixed(1)) : 0,
    fixContractsApplied,
    fixContractsVerifiedClean,
    fixContractsVerifiedPct: total
      ? Number(((fixContractsVerifiedClean * 100) / total).toFixed(1))
      : 0,
    obligations: {
      proved,
      residual,
      refuted,
      farkasDischargePct: denom ? Number(((proved * 100) / denom).toFixed(1)) : 0,
    },
  };
}

function main() {
  if (!fs.existsSync(IBEX3C)) {
    throw new Error(`Missing ${IBEX3C} — run cargo build --release -p ibex-compiler-cli --bin ibex3c first.`);
  }
  const asJson = process.argv.includes("--json");
  const save = process.argv.includes("--save");
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "ibex-0025-dx-"));

  try {
    const t0 = process.hrtime.bigint();
    const validFiles = listDrafts(path.join(__dirname, "dx-corpus/valid-rejected"));
    const invalidFiles = listDrafts(path.join(__dirname, "dx-corpus/invalid-must-reject"));
    const validItems = validFiles.map((f) => scoreFile(f, tmpDir));
    const invalidItems = invalidFiles.map((f) => scoreFile(f, tmpDir));
    const elapsedMs = Number(process.hrtime.bigint() - t0) / 1e6;

    const validSummary = summarize(validItems);
    const invalidSummary = summarize(invalidItems);
    const falseAccepts = invalidItems.filter((x) => x.verifiedClean);
    const soundnessPass = falseAccepts.length === 0;

    const report = {
      timestamp: new Date().toISOString(),
      elapsedMs: Number(elapsedMs.toFixed(1)),
      soundnessGatePass: soundnessPass,
      falseAccepts: falseAccepts.map((x) => x.file),
      validRejected: { summary: validSummary, items: validItems },
      invalidMustReject: { summary: invalidSummary, items: invalidItems },
    };

    if (save) {
      const histDir = path.join(__dirname, "history");
      fs.mkdirSync(histDir, { recursive: true });
      const dateStr = new Date().toISOString().slice(0, 10);
      const outPath = path.join(histDir, `dx-${dateStr}.json`);
      fs.writeFileSync(outPath, JSON.stringify(report, null, 2) + "\n", "utf8");
    }

    if (asJson) {
      console.log(JSON.stringify(report, null, 2));
    } else {
      console.log(`\n=== LLP 0025 .ibx.ts Soundness-Partitioned DX Scorecard (${report.elapsedMs} ms, $0) ===`);
      console.log(`Soundness Gate (invalid-must-reject 0% verified clean): ${soundnessPass ? "PASS (0 false accepts)" : "FAIL!"}`);
      console.log("");
      console.log(
        `[valid-rejected]      ${validSummary.verifiedClean}/${validSummary.total} verified clean (${validSummary.verifiedPct}%) | Farkas discharge: ${validSummary.obligations.proved}/${validSummary.obligations.proved + validSummary.obligations.residual} (${validSummary.obligations.farkasDischargePct}%) | actionable: ${validSummary.actionableOfRejected} (${validSummary.actionablePct}%) | --fix: ${validSummary.fixVerifiedClean}/${validSummary.total - validSummary.verifiedClean} | --fix-contracts: ${validSummary.fixContractsVerifiedClean}/${validSummary.total - validSummary.verifiedClean}`,
      );
      console.log(
        `[invalid-must-reject] ${invalidSummary.verifiedClean}/${invalidSummary.total} verified clean (MUST BE 0%) | actionable: ${invalidSummary.actionableOfRejected} (${invalidSummary.actionablePct}%) | --fix: ${invalidSummary.fixApplied}/${invalidSummary.total} (clean ${invalidSummary.fixVerifiedClean}) | --fix-contracts: ${invalidSummary.fixContractsApplied}/${invalidSummary.total} (clean ${invalidSummary.fixContractsVerifiedClean})`,
      );
      console.log("");
      console.log("Per-specimen breakdown:");
      for (const [label, list] of [
        ["VALID  ", validItems],
        ["INVALID", invalidItems],
      ]) {
        for (const it of list) {
          const st = it.verifiedClean ? "CLEAN " : "REJECT";
          const fx = it.fixVerifiedClean ? "fix->CLEAN" : it.fixApplied ? "fix->PATCH" : "no-fix";
          const fxc = it.fixContractsVerifiedClean
            ? "fc->CLEAN"
            : it.fixContractsApplied
              ? "fc->PATCH"
              : "no-fc";
          console.log(
            `  ${label} | ${st} | ${it.file.padEnd(56)} | ob=${it.proved}p/${it.residual}r/${it.refuted}x | ${fx.padEnd(10)} | ${fxc.padEnd(9)} | codes=${it.codes.join(",") || "-"}`,
          );
        }
      }
      console.log("");
    }

    if (!soundnessPass) {
      console.error("SOUNDNESS GATE FAILURE: invalid-must-reject accepted:", falseAccepts.map((x) => x.file));
      process.exit(1);
    }
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}

main();
