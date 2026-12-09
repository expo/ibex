#![cfg(all(feature = "builder", feature = "net"))]
//! Regression tests for the SDK-compatibility fixes uncovered against real
//! `@anthropic-ai/sdk`, `openai`, `@modelcontextprotocol/sdk`, and `zod`:
//! 1. Strict-mode CJS `module.exports = exports = ...` assignment (`ajv` pattern).
//! 2. Lazy dynamic `import()` subgraph containing unsupported `node:*` built-in
//!    compiles cleanly when unused, throws fail-closed if executed, while static
//!    imports of unsupported `node:*` built-ins still fail closed at compile time.
//! 3. `node:buffer` `isUtf8` / `isAscii` / `kMaxLength` / `constants` + `node:fs/promises` `open()`.
//! 4. `node:stream/web` `TextDecoderStream` / `TextEncoderStream` over `Ibex.serve` SSE.
//! 5. `globalThis.global === globalThis`, `PassThrough` piping, `child_process.spawn` `"spawn"` event.
//! 6. `process.exit(code)` while an `Ibex.serve` server is open exits cleanly with zero TLS panic.

use std::path::{Path, PathBuf};
use std::process::Command;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "ibex_sdk_compat_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ibex_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_ibex"))
}

#[test]
fn strict_cjs_exports_reassignment_and_lazy_dynamic_unsupported_builtin() {
    let tmp = TempDir::new("cjs_and_dyn");

    // 1. Strict CJS module matching `ajv/dist/ajv.js` (`"use strict"; module.exports = exports = Fn;`)
    std::fs::write(
        tmp.path().join("ajv_like.cjs"),
        r#""use strict";
Object.defineProperty(exports, "__esModule", { value: true });
function Validator(x) { return x * 2; }
exports.Validator = Validator;
module.exports = exports = Validator;
exports.default = Validator;
"#,
    )
    .unwrap();

    // 2. Lazy dynamic-import module that statically imports an unsupported `node:worker_threads` built-in
    std::fs::write(
        tmp.path().join("optional_worker.mjs"),
        r#"import { Worker } from "node:worker_threads";
export function makeWorker() { return new Worker(""); }
"#,
    )
    .unwrap();

    // 3. Entry imports both: uses CJS Validator, keeps dynamic import unreachable unless `trigger` is true
    let entry = tmp.path().join("entry.ts");
    std::fs::write(
        &entry,
        r#"
import Validator from "./ajv_like.cjs";
const trigger = process.env.TRIGGER_DYN === "1";
let dynRejected = false;
if (trigger) {
  try {
    await import("./optional_worker.mjs");
  } catch (e: any) {
    dynRejected = String(e?.message || e).includes("node:worker_threads");
  }
}
console.log(JSON.stringify({ val: Validator(21), dynRejected }));
"#,
    )
    .unwrap();

    // Unreached dynamic import succeeds cleanly under `--bundler native`
    let out1 = Command::new(ibex_bin())
        .args(["run", "--bundler", "native", entry.to_str().unwrap()])
        .output()
        .expect("ibex run native");
    assert!(
        out1.status.success(),
        "unreached lazy dynamic import failed: {}",
        String::from_utf8_lossy(&out1.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out1.stdout).trim(),
        r#"{"val":42,"dynRejected":false}"#
    );

    // Executing the dynamic import rejects fail-closed with the unsupported built-in message
    let out2 = Command::new(ibex_bin())
        .env("TRIGGER_DYN", "1")
        .args(["run", "--bundler", "native", entry.to_str().unwrap()])
        .output()
        .expect("ibex run native trigger");
    assert!(
        out2.status.success(),
        "triggered lazy dynamic import crashed: {}",
        String::from_utf8_lossy(&out2.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out2.stdout).trim(),
        r#"{"val":42,"dynRejected":true}"#
    );

    // Static import of unsupported `node:worker_threads` MUST still fail closed at compile time!
    let bad_entry = tmp.path().join("static_bad.ts");
    std::fs::write(
        &bad_entry,
        "import { Worker } from 'node:worker_threads';\nconsole.log(Worker);\n",
    )
    .unwrap();
    let out_bad = Command::new(ibex_bin())
        .args(["run", "--bundler", "native", bad_entry.to_str().unwrap()])
        .output()
        .expect("ibex run static bad");
    assert!(
        !out_bad.status.success(),
        "static unsupported built-in must fail closed at compile time"
    );
    let err_bad = String::from_utf8_lossy(&out_bad.stderr);
    assert!(
        err_bad.contains("node:worker_threads") && err_bad.contains("LLP 0019"),
        "unexpected error: {err_bad}"
    );
}

#[test]
fn sdk_shims_buffer_fs_open_stream_web_spawn_and_exit_with_live_server() {
    let tmp = TempDir::new("shims");
    let scratch_file = tmp.path().join("handle.txt");
    let entry = tmp.path().join("shims.ts");
    std::fs::write(
        &entry,
        format!(
            r#"
import {{ Buffer, isUtf8, isAscii, kMaxLength, constants }} from "node:buffer";
import {{ open }} from "node:fs/promises";
import {{ TextDecoderStream, TextEncoderStream }} from "node:stream/web";
import {{ PassThrough }} from "node:stream";
import {{ spawn }} from "node:child_process";

// 1. node:buffer additions
const utf8Ok = isUtf8(Buffer.from("hello 🚀")) && !isUtf8(new Uint8Array([0xff, 0xfe]));
const asciiOk = isAscii(Buffer.from("hello")) && !isAscii(Buffer.from("café"));
const constsOk = kMaxLength === constants.MAX_LENGTH && kMaxLength > 0;

// 2. node:fs/promises open() FileHandle
const path = {scratch_path:?};
const fhW = await open(path, "w");
await fhW.writeFile("ibex-handle-ok");
await fhW.close();
const fhR = await open(path, "r");
const st = await fhR.stat();
const buf = Buffer.alloc(4);
const {{ bytesRead }} = await fhR.read(buf, 0, 4, 0);
const full = await fhR.readFile("utf8");
await fhR.close();

// 3. global alias + PassThrough forwarding
const globalOk = (global as any) === globalThis;
const pt = new PassThrough();
let ptSeen = "";
pt.on("data", (c: any) => {{ ptSeen += String(c); }});
pt.write("pass-");
pt.end("through");

// 4. child_process.spawn emits "spawn" event
const child = spawn(process.execPath, ["-e", "console.log('child-ok')"]);
let gotSpawn = false;
let childOut = "";
await new Promise<void>((resolve, reject) => {{
  child.on("spawn", () => {{ gotSpawn = true; }});
  child.on("error", reject);
  child.stdout.on("data", (d: any) => {{ childOut += String(d); }});
  child.on("close", () => resolve());
}});

// 5. TextDecoderStream + TextEncoderStream over Ibex.serve SSE
const srv = Ibex.serve({{
  port: 0,
  hostname: "127.0.0.1",
  fetch() {{
    const src = new ReadableStream({{
      start(c) {{
        c.enqueue("data: one\n\n");
        c.enqueue("data: two\n\n");
        c.close();
      }},
    }});
    return new Response(src.pipeThrough(new TextEncoderStream()), {{
      headers: {{ "content-type": "text/event-stream" }},
    }});
  }},
}});
const res = await fetch(srv.url);
const r = res.body!.pipeThrough(new TextDecoderStream()).getReader();
let sseText = "";
while (true) {{
  const {{ value, done }} = await r.read();
  if (done) break;
  sseText += value;
}}

console.log(JSON.stringify({{
  utf8Ok,
  asciiOk,
  constsOk,
  fsSize: st.size,
  bytesRead,
  prefix: buf.toString("utf8"),
  full,
  globalOk,
  ptSeen,
  gotSpawn,
  childOut: childOut.trim(),
  sseOk: sseText === "data: one\n\ndata: two\n\n",
}}));

// 6. Calling process.exit(0) with live Ibex.serve open must NOT panic during TLS drop!
process.exit(0);
"#,
            scratch_path = scratch_file.to_string_lossy()
        ),
    )
    .unwrap();

    let out = Command::new(ibex_bin())
        .args(["run", "--bundler", "native", entry.to_str().unwrap()])
        .output()
        .expect("ibex run shims");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "shims test failed (code {:?}): stdout={stdout} stderr={stderr}",
        out.status.code()
    );
    assert!(
        !stderr.contains("AccessError") && !stderr.contains("panicked"),
        "process.exit with live HTTP server must not panic: {stderr}"
    );
    assert_eq!(
        stdout.trim(),
        r#"{"utf8Ok":true,"asciiOk":true,"constsOk":true,"fsSize":14,"bytesRead":4,"prefix":"ibex","full":"ibex-handle-ok","globalOk":true,"ptSeen":"pass-through","gotSpawn":true,"childOut":"child-ok","sseOk":true}"#
    );
}
