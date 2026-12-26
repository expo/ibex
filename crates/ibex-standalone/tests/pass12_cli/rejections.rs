//! @ref LLP 0019.003#4-scheduling — exercise the process hooks in the real
//! runner. The identity checks also cover moves while listeners allocate.
use super::{Command, TempDir, ibex_bin};

#[test]
fn fatal_exit_status_changes_do_not_hide_the_diagnostic() {
    let dir = TempDir::new("fatal_exit");
    let entry = dir.path().join("exit.cjs");
    let exe = dir.path().join("exit");
    std::fs::write(&entry, r#"
const mode = process.env.IBEX_EXIT_TEST;
process.exitCode = 17;
process.on("uncaughtExceptionMonitor",() => console.log("monitor"));
process.on("exit",code => {
  console.log("exit",code);
  if (mode === "before") process.exitCode = 0;
  if (mode === "entry" || mode === "tick") process.exitCode = 51;
});
function fail() { throw new Error("original failure"); }
if (mode === "entry") fail();
if (mode === "tick") process.nextTick(fail);
if (mode === "timer") setTimeout(fail,1);
if (mode === "before") process.once("beforeExit",fail);
"#).unwrap();
    let build = crate::compat::trusted(Command::new(ibex_bin()))
        .args(["build", "--bundler", "native", "--stub", env!("CARGO_BIN_EXE_ibex-stub")])
        .arg(&entry)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    let mut source = crate::compat::trusted(Command::new(ibex_bin()));
    source.arg(&entry);
    for mut command in [source, Command::new(&exe)] {
        for (mode, status) in [("before", 0), ("entry", 51), ("tick", 51), ("timer", 1)] {
            let out = command
                .env("IBEX_EXIT_TEST", mode)
                .env("IBEX_GC_STRESS", "1")
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(status), "{mode}: {out:?}");
            assert_eq!(out.stdout, b"monitor\nexit 1\n");
            assert!(String::from_utf8_lossy(&out.stderr).contains("original failure"), "{out:?}");
        }
    }
}

// @ref LLP 0019.003#6-source-loader — apply report options before user code.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn uncaught_report_preserves_the_original_failure() {
    use std::fs;
    let dir = TempDir::new("report");
    fs::create_dir(dir.path().join("logs")).unwrap();
    fs::write(
        dir.path().join("emit.cjs"),
        r#"const {report:r} = require("node:process");
const assert = require("node:assert/strict");
assert.equal(r.excludeEnv,true);
assert.equal(r.excludeNetwork,true);
assert.equal(r.directory,"logs");
assert.equal(r.compact,true);
assert.equal(r.reportOnUncaughtException,true);
assert.equal(r.filename,"exit.json");
assert.equal(process.execArgv.includes("--report-exclude-env"),false);
const err = Object.assign(new Error("fixture failure"),{code:"SAMPLE"});
assert.equal(r.writeReport("first.json",err),"first.json");
setImmediate(()=>{throw err});
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("read.cjs"),
        r#"const fs = require("node:fs");
const assert = require("node:assert/strict");
for (const name of ["first.json","exit.json"]) {
  const raw = fs.readFileSync("logs/"+name,"utf8");
  assert.equal(raw.trim().split("\n").length,1);
  const {header:h,javascriptStack:s,...rest} = JSON.parse(raw);
  assert.equal(h.filename,name);
  assert.equal(h.trigger,name==="first.json"?"API":"Exception");
  assert(!("environmentVariables" in rest));
  assert(!("networkInterfaces" in h));
  assert.equal(s.errorProperties.code,"SAMPLE");
  assert.equal(s.message,"Error: fixture failure");
}
console.log("ok");
"#,
    )
    .unwrap();
    let out = crate::compat::trusted(Command::new(ibex_bin()))
        .current_dir(dir.path())
        .env_clear()
        .env("NODE_OPTIONS", "--report-exclude-env --report-exclude-network --report-filename=ignore.json --no-report-compact")
        .args(["--report-dir", "logs", "--report-filename=exit.json", "--report-compact",
            "--report-uncaught-exception", "emit.cjs"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("fixture failure"), "{out:?}");
    let check = crate::compat::trusted(Command::new(ibex_bin()))
        .current_dir(dir.path())
        .env_clear()
        .arg("read.cjs")
        .output()
        .unwrap();
    assert!(check.status.success() && check.stderr.is_empty(), "{check:?}");
    assert_eq!(check.stdout, b"ok\n");
}

fn check(name: &str, script: &str, flags: &[&str], args: &[&str], code: i32, expected: &str) {
    let dir = TempDir::new("rejection");
    std::fs::write(dir.path().join(name), script).unwrap();
    let out = crate::compat::trusted(Command::new(ibex_bin()))
        .current_dir(dir.path())
        .env("IBEX_GC_STRESS", "1")
        .args(flags)
        .arg(name)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(code), "{flags:?} {args:?} {out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        expected,
        "{flags:?} {args:?}"
    );
}

#[test]
fn rejects_after_ticks_and_reports_each_late_catch_once() {
    check(
        "turn.mjs",
        r#"
import assert from 'node:assert/strict';
import {AsyncLocalStorage} from 'node:async_hooks';
const store = new AsyncLocalStorage();
const trace = [];
let p, other;
const late = [];
process.on('unhandledRejection',(reason,promise) => {
  if (promise === other) {
    trace.push('also reported');
    return;
  }
  assert.equal(store.getStore(),reason.request);
  assert.equal(promise,p[reason.index]);
  trace.push(reason.index);
  late.push(promise);
  if (!reason.index) {
    other.catch(() => {});
    const nested = Promise.reject('caught on next tick');
    process.nextTick(() => nested.catch(() => {}));
  }
});
process.on('rejectionHandled',promise => {
  assert.equal(promise,late.shift());
  trace.push('handled');
});
const caught = Promise.reject('after microtasks');
Promise.resolve().then(() => process.nextTick(() => caught.catch(() => {})));
p = Array.from({length:96},(_,index) => store.run('req'+index,() =>
  Promise.reject({index,request:'req'+index})));
other = Promise.reject('already in the batch');
setImmediate(() => {
  assert.equal(trace.pop(),'also reported');
  assert.deepEqual(trace,Array.from({length:96},(_,i) => i));
  for (const promise of p) {
    promise.catch(() => {});
    promise.catch(() => {});
  }
  setImmediate(() => {
    assert.equal(trace.length,192);
    assert.equal(late.length,0);
    console.log('ok');
  });
});
"#,
        &[],
        &[],
        0,
        "ok",
    );
}

#[test]
fn rejection_modes_with_and_without_a_listener() {
    let script = r#"
const assert = require('node:assert/strict');
const error = Error('reason');
const events = [];
const check = (err,origin) => {
  assert.equal(err,error);
  assert.equal(origin,'unhandledRejection');
};
process.on('uncaughtExceptionMonitor',(err,origin) => { check(err,origin); events.push('monitor'); });
process.on('uncaughtException',(err,origin) => { check(err,origin); events.push('exception'); });
process.on('warning',w => events.push(w.name));
if (process.argv[2] === 'observe') {
  process.on('unhandledRejection',(reason,promise) => {
    assert.equal(reason,error);
    assert.equal(promise,rejected);
    events.push('rejection');
  });
}
process.on('exit',code => console.log(events.concat('exit'+code).join(' ')));
const rejected = Promise.reject(error);
process.nextTick(() => events.push('tick'));
Promise.resolve().then(() => events.push('reaction'));
setImmediate(() => events.push('timer'));
"#;
    let warnings = "UnhandledPromiseRejectionWarning UnhandledPromiseRejectionWarning";
    for (mode, observed, quiet, status) in [
        ("throw", "rejection", "monitor exception", 0),
        (
            "strict",
            "monitor exception rejection",
            "monitor exception WARN",
            0,
        ),
        ("warn", "rejection WARN", "WARN", 0),
        ("warn-with-error-code", "rejection", "WARN", 1),
        ("none", "rejection", "", 0),
    ] {
        let flag = format!("--unhandled-rejections={mode}");
        for (arg, events, code) in [("observe", observed, 0), ("quiet", quiet, status)] {
            let expected = format!("tick reaction {events} timer exit{code}")
                .replace("WARN", warnings)
                .replace("  ", " ");
            check(
                "modes.cjs",
                script,
                &["--no-warnings", &flag],
                &[arg],
                code,
                &expected,
            );
        }
    }
}

#[test]
fn uncaught_entry_errors_preserve_identity_and_origin() {
    let script = r#"
const trace = [];
const fault = new Error('entry');
process.on('uncaughtExceptionMonitor',(err,origin) => trace.push('monitor',err === fault,origin));
process.on('uncaughtException',(err,origin) => trace.push('caught',err === fault,origin));
setImmediate(() => trace.push('next'));
process.on('exit',code => console.log(trace.concat('exit',code).join(' ')));
throw fault;
"#;
    check(
        "entry.cjs",
        script,
        &[],
        &[],
        0,
        "monitor true uncaughtException caught true uncaughtException next exit 0",
    );
    check(
        "entry.mjs",
        script,
        &[],
        &[],
        0,
        "monitor true unhandledRejection caught true unhandledRejection next exit 0",
    );
    let later = script.replace(
        "throw fault;",
        "await new Promise(resolve => setImmediate(resolve)); throw fault;",
    );
    check(
        "await.mjs",
        &later,
        &[],
        &[],
        0,
        "next monitor true unhandledRejection caught true unhandledRejection exit 0",
    );
}

// @ref LLP 0019.003#6-source-loader — a deferred import can observe a
// rejection via top-level await before the first rejection checkpoint.
#[test]
fn import_attaches_await_before_rejection_reporting() {
    let dir = TempDir::new("retry_import");
    std::fs::write(
        dir.path().join("shared.mjs"),
        r#"
export let fail;
export const pending = new Promise((_,reject) => { fail = reject; });
"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("wait.mjs"),
        r#"
import {pending} from './shared.mjs';
await pending;
"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("entry.cjs"),
        r#"
const assert = require('node:assert/strict');
const {fail} = require('./shared.mjs');
assert.throws(() => require('./wait.mjs'),{code:'ERR_REQUIRE_ASYNC_MODULE'});
const error = Error('rejected');
const name = process.argv[2];
const task = name ? import(name) : import('./wait.mjs');
task.catch(reason => console.log('caught',reason === error));
Promise.resolve().then(() => console.log('reaction'));
setImmediate(() => console.log('next'));
fail(error);
"#,
    )
    .unwrap();
    for args in [&[][..], &["./wait.mjs"][..]] {
        assert_eq!(
            super::run_node_fixture(&dir, "entry.cjs", args),
            "reaction\ncaught true\nnext\n"
        );
    }
}

#[test]
fn fatal_rejection_emits_exit_before_a_timer_can_run() {
    let out = crate::compat::trusted(Command::new(ibex_bin()))
        .args([
            "-e",
            r#"
process.on('exit',code => console.log('exit',code));
process.on('uncaughtExceptionMonitor',(err,origin) => console.log(err.message,origin));
setImmediate(() => console.log('unexpected timer'));
Promise.reject(new Error('fatal'));
"#,
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(out.stdout, b"fatal unhandledRejection\nexit 1\n");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("Error: fatal"),
        "{out:?}"
    );
}

#[cfg(feature = "net")]
#[test]
fn rejected_handler_after_write_head_closes_without_another_response() {
    check(
        "aborted.mjs",
        r#"
import assert from 'node:assert/strict';
import events from 'node:events';
import {createServer,get} from 'node:http';
events.captureRejections = true;
const server = createServer(async (req,res) => {
  res.writeHead(200);
  throw Error('late failure');
});
events.captureRejections = false;
await new Promise(resolve => server.listen(0,'127.0.0.1',resolve));
await new Promise((resolve,reject) => {
  get({host:'127.0.0.1',port:server.address().port,agent:false},
    () => reject(Error('received replacement response'))).once('error',err => {
      assert.equal(err.code,'ECONNRESET');
      resolve();
    });
});
await new Promise(resolve => server.close(resolve));
console.log('ok');
"#,
        &[],
        &[],
        0,
        "ok",
    );
}

#[cfg(feature = "net")]
#[test]
fn queued_request_writes_preserve_bytes_and_callback_order_across_batches() {
    check(
        "batch.mjs",
        r#"
import assert from 'node:assert/strict';
import {createServer,request} from 'node:http';
const payload = Array.from({length:72},(_,i) => i+' '+('x'.repeat(1000))+'ø');
let body = '', callbacks = 0;
const server = createServer((req,res) => {
  req.setEncoding('utf8');
  req.on('data',chunk => {body += chunk;});
  req.on('end',() => {
    assert.equal(body,payload.join(''));
    res.end('ok');
  });
});
await new Promise(resolve => server.listen(0,'127.0.0.1',resolve));
const req = request({
  host:'127.0.0.1', port:server.address().port, method:'POST', agent:false
},res => {
  res.resume();
  res.on('end',() => server.close(() => console.log('sent',callbacks)));
});
payload.forEach((item,i) => req.write(item,err => {
  assert.ifError(err);
  assert.equal(callbacks++,i);
}));
req.end();
"#,
        &[],
        &[],
        0,
        "sent 72",
    );
}

#[cfg(feature = "net")]
#[test]
fn rejected_server_handlers_close_tcp_or_send_clean_http_error() {
    check(
        "server.mjs",
        r#"
import assert from 'node:assert/strict';
import events from 'node:events';
import {createServer,get} from 'node:http';
import * as net from 'node:net';
events.captureRejections = true;
const server = createServer(async (req,res) => {
  res.setHeader('x-partial','unfinished');
  await Promise.resolve();
  throw new Error('handler failed');
});
const tcpError = new Error('unavailable');
let failed = false;
const tcp = net.createServer(async socket => {
  socket.once('error',err => { assert.equal(err,tcpError); failed = true; });
  throw tcpError;
});
events.captureRejections = false;
for (const s of [server,tcp])
  await new Promise(resolve => s.listen(0,'127.0.0.1',resolve));
await new Promise((resolve,reject) => {
  get({host:'127.0.0.1',port:server.address().port,agent:false},res => {
    assert.equal(res.statusCode,500);
    assert.equal(res.headers['x-partial'],undefined);
    let body = '';
    res.setEncoding('utf8');
    res.on('data',chunk => {body += chunk;});
    res.on('end',() => {
      assert.equal(body,'Internal Server Error');
      resolve();
    });
  }).on('error',reject);
});
await new Promise(resolve => net.connect(tcp.address().port,'127.0.0.1').on('close',resolve));
assert(failed);
for (const s of [server,tcp]) await new Promise(resolve => s.close(resolve));
console.log('ok');
"#,
        &[],
        &[],
        0,
        "ok",
    );
}

#[test]
fn capture_callback_precedes_auxiliary_callbacks_and_process_listeners() {
    check(
        "capture.cjs",
        r#"
const assert = require('node:assert/strict');
const events = require('node:events');
const p = require('node:process');
assert.equal(events.usingDomains, false);
assert.equal(p.domain, null);
assert.throws(() => p.setUncaughtExceptionCaptureCallback(undefined), {code:'ERR_INVALID_ARG_TYPE'});
assert.throws(() => p.addUncaughtExceptionCaptureCallback(null), {code:'ERR_INVALID_ARG_TYPE'});
const log = [];
const fail = id => { throw new Error(id); };
p.on('uncaughtExceptionMonitor',(err,origin) => log.push('monitor-'+err.message+'-'+origin));
p.on('uncaughtException',err => log.push('fallback-'+err.message));
p.setUncaughtExceptionCaptureCallback(err => {
  log.push('primary-'+err.message);
  p.setUncaughtExceptionCaptureCallback(null);
});
assert.throws(() => p.setUncaughtExceptionCaptureCallback(fail),
  {code:'ERR_UNCAUGHT_EXCEPTION_CAPTURE_ALREADY_SET'});
p.addUncaughtExceptionCaptureCallback(err => { log.push('old-'+err.message); return false; });
p.addUncaughtExceptionCaptureCallback(err => {
  log.push('new-'+err.message);
  return err.message === 'b';
});
assert(p.hasUncaughtExceptionCaptureCallback());
for (const id of ['a','b','c']) p.nextTick(fail,id);
p.once('beforeExit',() => {
  console.log(p.hasUncaughtExceptionCaptureCallback(), log.join(' '));
});
"#,
        &[],
        &[],
        0,
        "false monitor-a-uncaughtException primary-a monitor-b-uncaughtException new-b monitor-c-uncaughtException new-c old-c fallback-c",
    );
}

#[test]
fn domains_isolate_concurrent_file_errors_and_forward_owned_events() {
    check(
        "scopes.mjs",
        r#"
import assert from 'node:assert/strict';
import domains, {create, Domain} from 'node:domain';
import {EventEmitter} from 'node:events';
import {AsyncLocalStorage, AsyncResource} from 'node:async_hooks';
import {stat} from 'node:fs';
import {createRequire} from 'node:module';
const require = createRequire(import.meta.url);
assert.equal(domains,require('domain'));
assert.equal(EventEmitter.usingDomains,true);
const parent = new Domain(), child = create();
const emitter = new EventEmitter();
const log = [];
child.on('error',err => {
  log.push([err.message,err.domain === child,err.domainThrown,process.domain === parent].join('/'));
});
parent.run(() => child.run(() => {
  child.add(emitter);
  const err = new Error('event');
  assert.equal(emitter.emit('error',err),false);
  assert.equal(err.domainEmitter,emitter);
  assert.equal(Object.keys(err).includes('domain'),false);
  assert.equal(domains.active,child);
  assert.deepEqual(domains._stack,[parent,child]);
  assert.equal(new AsyncResource('probe').domain,child);
  const bound = child.bind(function (n) { return this.value + n; });
  assert.equal(bound.call({value:5},2),7);
  const intercepted = child.intercept(n => n+3);
  assert.equal(intercepted(null,2),5);
}));
child.remove(emitter);
assert.throws(() => emitter.emit('error',new Error('detached')),/detached/);
const local = new AsyncLocalStorage();
let count = 0;
for (let id = 0; id < 8; ++id) {
  const d = create();
  d.on('error',err => {
    if (err.message !== String(id) || err.domain !== d || !err.domainThrown ||
        local.getStore() !== id || process.domain === d) process.exit(2);
    if (++count === 8) console.log(log.join(','),count);
  });
  local.run(id,() => parent.run(() => d.run(async () => {
    await 1;
    assert.deepEqual(domains._stack,[d]);
    stat('.',(err,info) => {
      assert.ifError(err);
      assert(info.isDirectory());
      assert.equal(process.domain,d);
      throw new Error(String(id));
    });
  })));
}
"#,
        &[],
        &[],
        0,
        "event/true/false/true 8",
    );
}

#[test]
fn nested_domain_handler_failure_reaches_its_parent() {
    check(
        "nested.cjs",
        r#"
const domain = require('node:domain');
const outer = domain.create(), inner = domain.create();
process.on('uncaughtExceptionMonitor',e => console.log(e.message,process.domain === inner));
outer.on('error',e => console.log('outer',e.message,e.domain === outer));
inner.on('error',e => {
  console.log('inner',e.domainThrown,process.domain === outer);
  throw Error('replacement');
});
process.on('beforeExit',() => console.log('empty',domain._stack.length));
outer.run(() => inner.run(() => { throw Error('original'); }));
"#,
        &[],
        &[],
        0,
        "original true\ninner true true\nouter replacement true\nempty 0",
    );
}

#[test]
fn domain_observes_rejection_before_process_without_decorating_the_reason() {
    check(
        "reject.cjs",
        r#"
const {create} = require('domain');
const d = create();
process.on('unhandledRejection',() => process.exit(2));
d.on('error',err => console.log(err.message, process.domain === d, 'domainThrown' in err));
d.run(() => Promise.reject(new Error('rejected')));
"#,
        &[],
        &[],
        0,
        "rejected false false",
    );
}

// @ref LLP 0019.003#4-scheduling — async tracking can start partway
// through a batch. Report each throw once, in the originating context.
#[test]
fn mixed_ticks_keep_the_receiver_arguments_and_throw_context() {
    check(
        "mixed.cjs",
        r#"'use strict';
const log = [];
const {AsyncLocalStorage} = require('node:async_hooks');
let storage;
process.on('uncaughtException',e=>log.push(e.message,storage?.getStore() || 'root'));
process.nextTick(function() {
  log.push(this===undefined,arguments.length);
  process.nextTick(()=>log.push('nested'));
  throw Error('plain');
});
process.nextTick(function(x,y) {log.push(this===undefined,x,y)},'with','args');
process.nextTick((a,b)=>{ throw Error(a+b); },'with','args');
storage = new AsyncLocalStorage();
storage.run('inside',()=>process.nextTick(()=>{throw Error('captured')}));
process.nextTick(()=>log.push('last'));
Promise.resolve().then(()=>console.log(log.join(' ')));
"#,
        &[],
        &[],
        0,
        "true 0 plain root true with args withargs root captured inside last nested",
    );
}

// @ref LLP 0019.003#4-scheduling — streams must see nextTick replacement
// and the transition to tracked ticks between end and close.
#[test]
fn stream_ticks_honor_replacement_and_late_tracking() {
    check(
        "stream-ticks.cjs",
        r#"'use strict';
const assert = require('node:assert/strict');
const {Readable} = require('node:stream');
const {AsyncLocalStorage,executionAsyncResource} = require('node:async_hooks');
const stream = new Readable({read(){}});
const original = process.nextTick;
let store, observed = 0;
const trace = [];
stream.on('end',()=>{
  trace.push('end');
  store = new AsyncLocalStorage();
  store.enterWith('inside end');
});
stream.on('close',()=>{
  trace.push('close');
  assert.equal(store.getStore(),'inside end');
  assert.equal(typeof executionAsyncResource().callback,'function');
  console.log(trace.join('/'));
});
process.nextTick = function(fn,...args) {
  assert.equal(this,process);
  observed++;
  return original.call(this,fn,...args);
};
stream.resume();
assert.ok(observed>0);
const scheduled = observed;
stream.push(null);
assert.ok(observed>scheduled);
process.nextTick = original;
"#,
        &[],
        &[],
        0,
        "end/close",
    );
}

#[test]
fn custom_promise_capability_errors_route_to_uncaught_exception() {
    check(
        "cap-uncaught.mjs",
        r#"
import { AsyncLocalStorage } from 'node:async_hooks';
const als = new AsyncLocalStorage();
const seen = [];
process.on('uncaughtException', e => seen.push('caught:' + e.message));
const as = (p, C) => { p.constructor = { [Symbol.species]: C }; return p; };
const C = class {
  constructor(ex) {
    ex(() => { throw new Error('resolve'); }, () => { throw new Error('reject'); });
  }
};
as(Promise.resolve(1), C).then(x => x);
as(Promise.reject(1), C).then(x => x);
als.run('ctx', () => as(Promise.resolve(1), C).then(x => x));
setTimeout(() => as(Promise.resolve(1), C).then(x => x), 5);
setTimeout(() => console.log(seen.concat('end').join(' ')), 40);
"#,
        &[],
        &[],
        0,
        "caught:resolve caught:reject caught:resolve caught:resolve end",
    );

    // Without an uncaughtException listener, the process still exits with status 1.
    let dir = TempDir::new("cap_unhandled");
    let script = dir.path().join("cap-unhandled.mjs");
    std::fs::write(
        &script,
        r#"
const as = (p, C) => { p.constructor = { [Symbol.species]: C }; return p; };
const C = class {
  constructor(ex) {
    ex(() => { throw new Error('boom-cap'); }, () => {});
  }
};
setTimeout(() => as(Promise.resolve(1), C).then(x => x), 5);
"#,
    )
    .unwrap();
    let out = crate::compat::trusted(Command::new(ibex_bin()))
        .arg(script)
        .output()
        .expect("run ibex");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("boom-cap"), "stderr: {stderr}");
}

#[test]
fn async_hooks_promise_lifecycle_events() {
    check(
        "promise-hooks.mjs",
        r#"
import assert from 'node:assert/strict';
import ah from 'node:async_hooks';

// 1. init, before, after, promiseResolve, asyncIds, and executionAsyncResource
const pMap = new Map();
const events = [];
const h1 = ah.createHook({
  init(id, type, triggerId, resource) {
    if (type !== 'PROMISE') return;
    assert.ok(resource instanceof Promise);
    pMap.set(resource, { id, triggerId });
    events.push(['init', id, triggerId]);
  },
  before(id) {
    if ([...pMap.values()].some(v => v.id === id)) events.push(['before', id, ah.executionAsyncId()]);
  },
  after(id) {
    if ([...pMap.values()].some(v => v.id === id)) events.push(['after', id, ah.executionAsyncId()]);
  },
  promiseResolve(id) {
    if ([...pMap.values()].some(v => v.id === id)) events.push(['resolve', id, ah.executionAsyncId()]);
  },
}).enable();

const rootId = ah.executionAsyncId();
let thenExec, thenTrig, thenRes;
const p1 = new Promise(resolve => resolve(42));
const p2 = p1.then(v => {
  assert.equal(v, 42);
  thenExec = ah.executionAsyncId();
  thenTrig = ah.triggerAsyncId();
  thenRes = ah.executionAsyncResource();
  return v + 1;
});
assert.equal(await p2, 43);
h1.disable();

const i1 = pMap.get(p1), i2 = pMap.get(p2);
assert.ok(i1 && i2);
assert.equal(i1.triggerId, rootId);
assert.equal(i2.triggerId, i1.id);
assert.equal(thenExec, i2.id);
assert.equal(thenTrig, i1.id);
assert.equal(thenRes, p2);
const p2Evs = events.filter(e => e[1] === i2.id).map(e => e[0]);
assert.deepEqual(p2Evs, ['init', 'before', 'resolve', 'after']);
// resolve(p2) runs inside p2's own execution scope before after(p2).
const p2ResEv = events.find(e => e[0] === 'resolve' && e[1] === i2.id);
assert.equal(p2ResEv[2], i2.id);

// 2. Passthrough .then(), throwing callback + .catch(), reject + double-settle
const resCounts = new Map();
const h2 = ah.createHook({
  init(id, type, _, resource) { if (type === 'PROMISE') resCounts.set(resource, { id, count: 0 }); },
  promiseResolve(id) {
    for (const entry of resCounts.values()) if (entry.id === id) entry.count++;
  },
}).enable();

const r1 = Promise.reject(new Error('r1')); r1.catch(() => {});
const r2 = new Promise((_, rej) => rej(new Error('r2'))); r2.catch(() => {});
const r3 = new Promise((res, rej) => { res(1); res(2); rej(3); });
const r4 = new Promise((res, rej) => { rej('x'); res(1); }); r4.catch(() => {});
const wr = Promise.withResolvers();
wr.resolve(9);
const allP = Promise.all([Promise.resolve(1), Promise.resolve(2)]);
assert.deepEqual(await allP, [1, 2]);
const thrown = Promise.resolve(1).then().then(() => { throw new Error('boom'); }).catch(e => e.message);
assert.equal(await thrown, 'boom');
assert.equal(await wr.promise, 9);
await new Promise(r => setImmediate(r));
h2.disable();

for (const p of [r1, r2, r3, r4, wr.promise, allP, thrown]) {
  assert.equal(resCounts.get(p)?.count, 1);
}

// 3. AsyncLocalStorage + enterWith + disable between registration and execution
const als = new ah.AsyncLocalStorage();
const stores = [];
const h3 = ah.createHook({
  before(id) { stores.push(['before', als.getStore()]); },
  after(id) { stores.push(['after', als.getStore()]); },
}).enable();
await als.run('outer', () => Promise.resolve(1).then(() => {
  stores.push(['cb', als.getStore()]);
  als.enterWith('inner');
}));
h3.disable();
const cbIdx = stores.findIndex(e => e[0] === 'cb');
assert.deepEqual(stores[cbIdx - 1], ['before', 'outer']);
assert.deepEqual(stores[cbIdx], ['cb', 'outer']);
assert.deepEqual(stores[cbIdx + 1], ['after', 'inner']);

// Disabling a hook between .then() registration and settlement keeps ALS intact.
let resolveLate, lateStore;
const lateP = new Promise(r => { resolveLate = r; });
const lateEvents = [];
const hLate = ah.createHook({
  before() { lateEvents.push('before'); },
  after() { lateEvents.push('after'); },
  promiseResolve() { lateEvents.push('resolve'); },
}).enable();
const lateChild = als.run('kept', () => lateP.then(() => { lateStore = als.getStore(); }));
hLate.disable();
resolveLate(1);
await lateChild;
assert.equal(lateStore, 'kept');
assert.deepEqual(lateEvents, []);

// 4. Promise created before enable, resolved after enable; disable inside callback
let resolvePre;
const pre = new Promise(r => { resolvePre = r; });
const preChild = pre.then(v => v * 2);
const preEvs = [];
const hPre = ah.createHook({
  before(id) { preEvs.push(['before', id]); },
  after(id) { preEvs.push(['after', id]); },
  promiseResolve(id) { preEvs.push(['resolve', id]); },
}).enable();
resolvePre(5);
assert.equal(await preChild, 10);
hPre.disable();
assert.ok(preEvs.some(e => e[0] === 'resolve'));
assert.ok(preEvs.some(e => e[0] === 'before'));
assert.ok(preEvs.some(e => e[0] === 'after'));

const disEvs = [];
const hDis = ah.createHook({
  init(_, t) { if (t === 'PROMISE') disEvs.push('init'); },
  before() { disEvs.push('before'); },
  after() { disEvs.push('after'); },
  promiseResolve() { disEvs.push('resolve'); },
}).enable();
await Promise.resolve(1).then(() => { disEvs.push('disabling'); hDis.disable(); });
await Promise.resolve(2).then(x => x + 1);
assert.equal(disEvs.at(-1), 'disabling');

// 5. Multiple hooks, await primitive, async generator, subclass, thenable, Promise.all, destroy
const hAEvs = [], hBEvs = [];
let reentrantDepth = 0, reentrantHits = 0;
const hA = ah.createHook({
  init(_, t) {
    if (t !== 'PROMISE') return;
    hAEvs.push('init');
    if (reentrantDepth === 0) {
      reentrantDepth++;
      Promise.resolve(77);
      reentrantDepth--;
      reentrantHits++;
    }
  },
}).enable();
const hB = ah.createHook({
  init(_, t) { if (t === 'PROMISE') hBEvs.push('init'); },
  promiseResolve() { hBEvs.push('resolve'); },
}).enable();
async function awaitPrim() { return (await 123) + 1; }
assert.equal(await awaitPrim(), 124);
async function* gen() { yield await 10; }
for await (const v of gen()) assert.equal(v, 10);
hA.disable();
const bCountBefore = hBEvs.length;
await Promise.resolve(1).then(x => x);
assert.ok(hBEvs.length > bCountBefore);
hB.disable();
assert.ok(hAEvs.length > 0 && reentrantHits > 0);

// 6. Promise subclass order (before -> cb -> promiseResolve -> after), reject, enterWith, thenable, Promise.all
class Sub extends Promise {}
const detailIds = new Map();
const detailEvs = [];
const hDet = ah.createHook({
  init(id, t, trig, res) {
    if (t === 'PROMISE') {
      detailIds.set(res, id);
      detailEvs.push(['init', id, trig]);
    }
  },
  before(id) { detailEvs.push(['before', id, ah.executionAsyncId(), als.getStore()]); },
  after(id) { detailEvs.push(['after', id, ah.executionAsyncId(), als.getStore()]); },
  promiseResolve(id) { detailEvs.push(['resolve', id, ah.executionAsyncId(), als.getStore()]); },
}).enable();

let subExec, subRejExec;
const subChild = als.run('sub-outer', () => Sub.resolve(3).then(x => {
  subExec = ah.executionAsyncId();
  als.enterWith('sub-inner');
  return x + 4;
}));
const subRej = Sub.resolve(1).then(() => {
  subRejExec = ah.executionAsyncId();
  throw new Error('sub-fail');
});
subRej.catch(() => {});

let thenExecId, thenStore;
const tp = als.run('then-store', () => new Promise(r => r({
  then(f) {
    thenExecId = ah.executionAsyncId();
    thenStore = als.getStore();
    f(9);
  },
})));

const pa1 = Promise.resolve(10), pa2 = Promise.resolve(20);
const paOut = Promise.all([pa1, pa2]);

assert.equal(await subChild, 7);
assert.equal(await tp, 9);
assert.deepEqual(await paOut, [10, 20]);
hDet.disable();

const subId = detailIds.get(subChild);
assert.equal(subExec, subId);
const subLog = detailEvs.filter(e => e[1] === subId);
assert.deepEqual(subLog.map(e => e[0]), ['init', 'before', 'resolve', 'after']);
assert.equal(subLog[1][3], 'sub-outer');
assert.equal(subLog[2][2], subId);
assert.equal(subLog[2][3], 'sub-inner');
assert.equal(subLog[3][2], subId);
assert.equal(subLog[3][3], 'sub-inner');

const subRejId = detailIds.get(subRej);
assert.equal(subRejExec, subRejId);
const subRejLog = detailEvs.filter(e => e[1] === subRejId);
assert.deepEqual(subRejLog.map(e => e[0]), ['init', 'before', 'resolve', 'after']);
assert.equal(subRejLog[2][2], subRejId);

const tpId = detailIds.get(tp);
assert.equal(thenExecId, tpId);
assert.equal(thenStore, 'then-store');
const tpLog = detailEvs.filter(e => e[1] === tpId);
assert.deepEqual(tpLog.map(e => e[0]), ['init', 'before', 'resolve', 'after']);
assert.equal(tpLog[2][2], tpId);

const pa1Id = detailIds.get(pa1), pa2Id = detailIds.get(pa2), paOutId = detailIds.get(paOut);
assert.ok(pa1Id && pa2Id && paOutId);
// Promise.all creates derived reactions triggered by pa1 and pa2 and resolves paOut inside a scope.
const paDerived = detailEvs.filter(e => e[0] === 'init' && (e[2] === pa1Id || e[2] === pa2Id));
assert.ok(paDerived.length >= 2);
for (const [, did] of paDerived) {
  assert.ok(detailEvs.some(e => e[0] === 'before' && e[1] === did));
  assert.ok(detailEvs.some(e => e[0] === 'after' && e[1] === did));
}
const paOutRes = detailEvs.find(e => e[0] === 'resolve' && e[1] === paOutId);
assert.ok(paOutRes && paOutRes[2] !== rootId);

// 7. destroy callback drains collected promise asyncIds on weak-ref sweep without TickObject spam
const liveIds = new Set();
let destroyedCount = 0;
let tickInits = 0;
const hDes = ah.createHook({
  init(id, t) {
    if (t === 'PROMISE') liveIds.add(id);
    if (t === 'TickObject') tickInits++;
  },
  destroy(id) {
    if (liveIds.delete(id)) destroyedCount++;
  },
}).enable();
for (let i = 0; i < 32; i++) await Promise.resolve(i);
process.once('beforeExit', () => {
  hDes.disable();
  assert.ok(destroyedCount > 0, 'expected promise destroy events after GC sweep');
  assert.equal(tickInits, 0, 'promise destroy sweep must not emit TickObject init events');
  console.log('ok');
});
"#,
        &[],
        &[],
        0,
        "ok",
    );

    // 8. Hook enabled inside a top-level microtask must immediately leave the batch drain.
    check(
        "promise-hooks-mid-batch.mjs",
        r#"
import assert from 'node:assert/strict';
import ah from 'node:async_hooks';

const rootId = ah.executionAsyncId();
const seen = [];
const hook = ah.createHook({
  before(id) { seen.push(['before', id]); },
  after(id) { seen.push(['after', id]); },
});
const execIds = [];
for (let k = 0; k < 3; k++) {
  Promise.resolve(k).then(v => {
    execIds.push([v, ah.executionAsyncId()]);
    if (v === 0) hook.enable();
  });
}
setTimeout(() => {
  hook.disable();
  assert.equal(execIds.length, 3);
  assert.notEqual(execIds[1][1], rootId);
  assert.notEqual(execIds[2][1], rootId);
  assert.notEqual(execIds[1][1], execIds[2][1]);
  assert.ok(seen.some(e => e[0] === 'before' && e[1] === execIds[1][1]));
  assert.ok(seen.some(e => e[0] === 'after' && e[1] === execIds[1][1]));
  assert.ok(seen.some(e => e[0] === 'before' && e[1] === execIds[2][1]));
  assert.ok(seen.some(e => e[0] === 'after' && e[1] === execIds[2][1]));
  console.log('ok');
}, 1);
"#,
        &[],
        &[],
        0,
        "ok",
    );

    // 8b. Disabling a hook inside a subclass reaction with a closure `resolve` must still finish
    // the deferred `after` before the next ordinary job runs (no leaked deferred_hook_active).
    check(
        "promise-hooks-subclass-disable-closure-resolve.mjs",
        r#"
import assert from 'node:assert/strict';
import ah from 'node:async_hooks';

class ClosureSub extends Promise {
  constructor(ex) {
    super((res, rej) => ex(v => res(v), rej));
  }
}
const als = new ah.AsyncLocalStorage();
const rootId = ah.executionAsyncId();
let nextExec = -1, nextStore = 'unset';
const h = ah.createHook({ before() {}, after() {} }).enable();
const p = als.run('sub-store', () => Object.setPrototypeOf(Promise.resolve(1), ClosureSub.prototype).then(v => {
  h.disable();
  return v + 1;
}));
const q = Promise.resolve(10).then(() => {
  nextExec = ah.executionAsyncId();
  nextStore = als.getStore();
});
assert.equal(await p, 2);
await q;
assert.equal(nextExec, rootId);
assert.equal(nextStore, undefined);
console.log('ok');
"#,
        &[],
        &[],
        0,
        "ok",
    );

    // 8c. Subclass capability `resolve` throwing while `after` allocates under GC stress must
    // preserve the rooted error object intact.
    {
        let dir = TempDir::new("promise_hook_cap_throw_gc");
        let entry = dir.path().join("cap-throw.mjs");
        std::fs::write(
            &entry,
            r#"
import ah from 'node:async_hooks';
class ThrowingSub extends Promise {
  constructor(ex) {
    super((res, rej) => ex(() => { throw new Error('cap-gc-boom'); }, rej));
  }
}
let afterRan = 0;
const junk = [];
ah.createHook({
  after() {
    afterRan++;
    for (let i = 0; i < 32; i++) junk.push({ i, s: 'alloc-' + i });
  },
}).enable();
process.on('exit', () => console.log('afterRan=' + afterRan));
Object.setPrototypeOf(Promise.resolve(1), ThrowingSub.prototype).then(() => 2);
"#,
        )
        .unwrap();
        let out = crate::compat::trusted(Command::new(ibex_bin()))
            .env("IBEX_GC_STRESS", "1")
            .arg(&entry)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stderr.contains("cap-gc-boom"), "{out:?}");
        assert!(stdout.contains("afterRan=1"), "{out:?}");
    }

    // 8d. Dynamic promiseResolve mask toggles, enterWith inside before / direct reaction
    // (including returned thenable propagation), and variadic (>3 arg) async-context dispatch.
    check(
        "promise-hooks-fast-path-edges.mjs",
        r#"
import assert from 'node:assert/strict';
import ah from 'node:async_hooks';
import { createRequire } from 'node:module';

const als = new ah.AsyncLocalStorage();
let initCount = 0, beforeCount = 0, afterCount = 0, resolveCount = 0;
const hMain = ah.createHook({
  init(_, t) { if (t === 'PROMISE') initCount++; },
  before() { beforeCount++; },
  after() { afterCount++; },
}).enable();
const hRes = ah.createHook({
  promiseResolve() { resolveCount++; },
});

// Phase 1: hMain only (promiseResolve bit clear)
await Promise.resolve(1).then(x => x + 1);
assert.equal(resolveCount, 0);
assert.ok(initCount > 0 && beforeCount > 0 && afterCount > 0);

// Phase 2: enable hRes dynamically (sets promiseResolve bit)
hRes.enable();
await Promise.resolve(2).then(x => x + 1);
const resAfterEnable = resolveCount;
assert.ok(resAfterEnable >= 2);

// Phase 3: disable hRes while hMain remains active (clears promiseResolve bit)
hRes.disable();
const initBefore3 = initCount;
await Promise.resolve(3).then(x => x + 1);
assert.equal(resolveCount, resAfterEnable);
assert.ok(initCount > initBefore3);

// enterWith inside before() must flow into the reaction callback and its after()
let beforeSaw, cbSaw, afterSaw, armed = false;
const hBeforeEnter = ah.createHook({
  before() {
    if (!armed) return;
    armed = false;
    beforeSaw = als.getStore();
    als.enterWith('from-before');
  },
  after() {
    if (cbSaw !== undefined && afterSaw === undefined) afterSaw = als.getStore();
  },
}).enable();
await als.run('outer', () => {
  const p = Promise.resolve(10).then(v => {
    cbSaw = als.getStore();
    return v + 1;
  });
  armed = true;
  return p;
});
hBeforeEnter.disable();
assert.equal(beforeSaw, 'outer');
assert.equal(cbSaw, 'from-before');
assert.equal(afterSaw, 'from-before');

// enterWith inside direct-invoked reaction must propagate into a returned thenable's getter and then()
let getterStore, thenMethodStore;
const thenableOut = await als.run('start', () => Promise.resolve(1).then(() => {
  als.enterWith('propagated');
  return {
    get then() {
      getterStore = als.getStore();
      return resolve => {
        thenMethodStore = als.getStore();
        resolve(42);
      };
    },
  };
}));
assert.equal(thenableOut, 42);
assert.equal(getterStore, 'propagated');
assert.equal(thenMethodStore, 'propagated');

// Variadic >3 argument dispatch through AsyncLocalStorage.snapshot / frame.dispatch
const snap = als.run('snap-val', () => ah.AsyncLocalStorage.snapshot());
const got = snap((a, b, c, d, e) => [als.getStore(), a + b + c + d + e], 1, 2, 3, 4, 5);
assert.deepEqual(got, ['snap-val', 15]);

// First-time node:domain load inside a reaction after before() returned true (domains.resume was unset)
const req = createRequire(import.meta.url);
let domainMod, firstInnerDomain, firstInnerStack, firstInnerStore;
await als.run('dom-first', () => Promise.resolve(1).then(() => {
  domainMod = req('node:domain');
  const p = domainMod.create();
  const c = domainMod.create();
  return p.run(() => c.run(() => Promise.resolve(2).then(() => {
    firstInnerDomain = process.domain === c;
    firstInnerStack = domainMod._stack.slice();
    firstInnerStore = als.getStore();
  })));
}));
assert.equal(firstInnerDomain, true);
assert.equal(firstInnerStack.length, 1);
assert.equal(firstInnerStore, 'dom-first');
assert.equal(process.domain, null);
assert.deepEqual(domainMod._stack, []);

// Active hook with node:domain loaded: domains.resume must collapse [parent, child] -> [child]
const dParent = domainMod.create();
const dChild = domainMod.create();
let domSeen, domStack, domStore;
await als.run('dom-steady', () => dParent.run(() => dChild.run(() => Promise.resolve(3).then(() => {
  domSeen = process.domain;
  domStack = domainMod._stack.slice();
  domStore = als.getStore();
}))));
assert.equal(domSeen, dChild);
assert.deepEqual(domStack, [dChild]);
assert.equal(domStore, 'dom-steady');
assert.equal(process.domain, undefined);
assert.deepEqual(domainMod._stack, []);

// Hook receiver matches Node: `this` is the hook object (not an internal array),
// mutating `this.length = 0` cannot clear other listeners, and `this.disable()` works.
const thisChecks = { init: false, before: false, after: false, resolve: false, destroy: false };
let peerBeforeRuns = 0;
const hSelf = ah.createHook({
  init() { if (this === hSelf) thisChecks.init = true; this.length = 0; },
  before() { if (this === hSelf) thisChecks.before = true; this.length = 0; },
  after() { if (this === hSelf) thisChecks.after = true; },
  promiseResolve() { if (this === hSelf) thisChecks.resolve = true; },
  destroy() { if (this === hSelf) thisChecks.destroy = true; },
}).enable();
const hPeer = ah.createHook({
  before() { peerBeforeRuns++; },
}).enable();
await Promise.resolve(1).then(v => v + 1);
const res = new ah.AsyncResource('HOOK_THIS');
res.runInAsyncScope(() => {});
res.emitDestroy();
hPeer.disable();
hSelf.disable();
assert.deepEqual(thisChecks, { init: true, before: true, after: true, resolve: true, destroy: true });
assert.ok(peerBeforeRuns > 0);

let selfDisableCalls = 0;
const hAutoOff = ah.createHook({
  before() { selfDisableCalls++; this.disable(); },
}).enable();
await Promise.resolve(1).then(v => v + 1);
await Promise.resolve(2).then(v => v + 1);
assert.equal(selfDisableCalls, 1);

hMain.disable();
console.log('ok');
"#,
        &[],
        &[],
        0,
        "ok",
    );

    // 9. Throws from promise hook callbacks are fatal, even with uncaughtException registered.
    for (name, script) in [
        (
            "promise-hook-fatal-init.mjs",
            r#"
import ah from 'node:async_hooks';
let once = true;
ah.createHook({
  init(id, type) {
    if (type === 'PROMISE' && once) { once = false; throw new Error('boom-init'); }
  },
}).enable();
new Promise(() => {});
console.log('sync after');
setTimeout(() => console.log('TIMER AFTER FATAL'), 5);
"#,
        ),
        (
            "promise-hook-fatal-before.mjs",
            r#"
import ah from 'node:async_hooks';
process.on('uncaughtException', () => console.log('UE RAN'));
let once = true;
ah.createHook({
  before() {
    if (once) { once = false; throw new Error('boom-before'); }
  },
}).enable();
Promise.resolve(1).then(() => console.log('then after fatal'));
setTimeout(() => console.log('TIMER AFTER FATAL'), 5);
"#,
        ),
    ] {
        let dir = TempDir::new("promise_hook_fatal");
        let entry = dir.path().join(name);
        std::fs::write(&entry, script).unwrap();
        let out = crate::compat::trusted(Command::new(ibex_bin()))
            .arg(&entry)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{name}: {out:?}");
        assert_eq!(out.stdout, b"", "{name}: {out:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("Error: boom-"), "{name}: {out:?}");
    }
}
