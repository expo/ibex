# Panel Review — LLP 0025 (Pass 1, Blind)

- **Seat:** Seat 5 (wt 5) — Grok (`grok -p -m grok-4.7 --effort xhigh`)
- **Date:** 2026-12-08
- **Target:** `llp/0025-coding-harness-benchmark.rfc.md`
- **Verbatim output:**

---

I'll review LLP 0025 against the repo and the related LLPs, and report only load-bearing problems.The fairness contract does not hold, and the headline hybrid arm does not measure the stack it names. Three further choices would make the scorecard decide the wrong thing.

**1. Bun does not run `.ibx.ts` source.** Section 2 says both products execute one codebase with no translation, and section 3.2 says the kernels run as TypeScript on `bun-aot` and `ibex-interp`. That is not how Ibex TS works. A kernel such as `bench/v02-kernels/fuzzy-bm25-search.ibx.ts` calls `SlabView`, `StrSlice`, `bytes()`, `u32()`, and `strContainsAsciiFold`. LLP 0020 declares those as erased ambient types. The behavior comes from TypedIR: C11, or `--target js` zero-runtime JavaScript. `bench/ibx-bench.mjs` already times Bun on that emitted JavaScript. Bytecode `ibex run` / `ibex build` does the same through `emit_js` (LLP 0020.027). `bun build --compile` on the `.ibx.ts` file has no runtime for those calls.

This is the comparison. The expected speedup is in these kernels. Building the Bun arm from source fails. Shipping a prelude so the source runs would time a library the native arm compiles away. The interpreter arm is emitted JavaScript too, so both non-native arms score `emit_js`.

Treat one `.ibx.ts` source as two checked emitters. The hybrid arm links the C11 leaves. `bun-aot` and `ibex-interp` both consume `--target js` output. Ordinary `.ts` stays shared source. Parity is differential equality of those artifacts, which tier 1 already requires.

**2. `ibex-hybrid-128` is not the four-tier stack, and the interp-to-hybrid delta isolates nothing.** The tier table puts about 1,200 lines of TUI, agent loop, patch, policy, and compaction into selective AOT under a 128 KiB `.text` budget. LLP 0024 measured that budget packing 4–9 functions on real apps. `auto@128` was often flat against the interpreter, and full AOT made `graphql-engine` and `prettier-format-js` slower. `.ibx.ts` leaves are a separate C pipeline. They are not what `--aot-text-budget-kb` selects. Section 2.2 still says interp versus `ibex-hybrid-128` isolates nativization and selective AOT together. There is no leaves-only arm and no AOT-only arm.

A win from five C kernels and a loss from AOT trampolines will land in one number, and the scorecard will attribute it to a tier the budget does not compile.

Make the shipping arm the Rust host, certified `.ibx.ts` leaves, and the interpreter. Report selective JS AOT only as an ablation, and only after a profile of this harness shows packed functions beating the interpreter. Split the arms if you still want an isolation claim.

**3. S5 builds a sandbox LLP 0019 kept out of standalone, then times it against a subprocess.** Phase 0 adds in-process `evalSandboxed` on `ibex-standalone`. LLP 0019 left capability sandboxes on `ibex-agent` and limited standalone to trusted CLIs. `ibex run` rejects `--sandbox` and points at `ibex3`. A fuel-capped child VM also cannot perform this harness's own tools: filesystem, spawn, SQLite, and fetch are the rights the sandbox is there to deny. S5 then publishes that in-process call's latency next to Bun's subprocess runner. The gap is mostly process spawn.

Keep S5 as pass/fail containment. Measure hook latency with the same subprocess arrangement on every arm. If in-process object-capability hooks are a product requirement, specify them against the agent sandbox in their own RFC.

**4. The T1–T5 token row cannot decide developer-experience changes.** Quarterly `N = 3` sessions pin a model and a prompt, and leave the agent loop unpinned. Token use is dominated by that loop. LLP 0020.024 already ran this kind of study: one harness typo on `a1-logpipe` inflated two arms into the millions of tokens, and hybrid authoring cost was often higher than pure TypeScript on the same tasks. The stable signal in section 5.1 is already `ibx_subset_or_verifier_retries` from diagnostics JSON.

A row that cannot separate a verifier change from harness noise will be used to accept or reject language work.

Score a frozen corpus of near-miss `.ibx.ts` programs by diagnostic code, hint replay, and attempts until green. If you still want a live bakeoff, run it once with one pinned agent product and a pre-registered comparison. Do not put it on the quarterly scorecard beside RSS.

**5. Phase 1 builds a second coding product.** The blind spots are stream backpressure, frame latency, session RSS, multi-process footprint, and kernel authoring. Section 3.3 then settles a live OpenAI/Anthropic TUI, slash commands, prompts, and policy into Phase 1, while the scope fence says this must not become a product. The live adapter and the command surface will. The offline suite has to stay byte-identical with them. Most of that 3,200 lines sits in the interpreted tier and does not answer the performance questions.

Phase 1 should be the five kernels, `HostIO`, the loopback SSE fixture, a PTY frame sink, the SQLite transcript, and the S1–S5 driver. Add a live dogfood only after that scorecard has a baseline worth keeping.
