use super::{Command, TempDir, ibex_bin, run_node_fixture};
use std::fs;

// @ref LLP 0019.003#33-assertions — modules and compiled applications share comparison semantics.
#[test]
fn assertion_modes_and_failures_survive_collection() {
    check_assertions(r#"
import assert, { Assert, deepEqual, notDeepEqual, partialDeepStrictEqual } from 'node:assert';
import strict, { AssertionError, deepEqual as exact } from 'node:assert/strict';
import { isDeepStrictEqual } from 'node:util';

strict.equal(strict, assert.strict);
strict.equal(exact, assert.deepStrictEqual);
strict.equal(assert.ok.strictEqual, undefined);
const params = Object.assign(Object.create(null), {id: '42'});
deepEqual(params, {id: 42});
notDeepEqual(params, {id: 43});
strict.throws(() => exact(params, {id: '42'}), {code:'ERR_ASSERTION',operator:'deepStrictEqual'});
strict.equal(isDeepStrictEqual(params, {id:'42'}), false);
strict.equal(isDeepStrictEqual(params, {id:'42'}, true), true);

const custom = new Assert({skipPrototype:true, diff:'full'});
custom.deepEqual(params, {id:'42'});
const {deepStrictEqual: detached} = custom;
strict.throws(() => detached(params, {id:'42'}), {diff:'simple'});
strict.throws(() => custom.deepEqual(1,'1'), {diff:'full',operator:'deepStrictEqual'});
strict.throws(() => Assert(), {code:'ERR_CONSTRUCT_CALL_REQUIRED'});
strict.throws(() => new Assert({diff:'unknown'}), {code:'ERR_INVALID_ARG_VALUE'});
strict.throws(() => deepEqual(1), {code:'ERR_MISSING_ARGS'});
new Assert({strict:false}).equal(1, '1');

const a = new Map(), b = new Map();
a.set({n:1}, [1]).set({n:1}, a);
b.set({n:1}, b).set({n:1}, [1]);
exact(a,b);
strict.equal(isDeepStrictEqual(a,b), true);
strict.notDeepEqual(a,new Map([[{n:1},[1]],[{n:1},[1]]]));
exact(new Set([{n:2},{n:1}]), new Set([{n:1},{n:2}]));
strict.notDeepEqual(new Set([{n:1},{n:1}]), new Set([{n:1},{n:2}]));
const one = {}, two = {};
one.self = one;
two.self = {self:two};
strict.notDeepEqual(one,two);
const other = {};
other.self = other;
exact(one,other);
const shared = {s:1};
exact([shared,shared],[{s:1},{s:1}]);
const token = Symbol();
deepEqual({[token]:1},{});
strict.notDeepEqual({[token]:1},{});
strict.notDeepEqual([,],[undefined]);
strict.notDeepEqual(new Number(2), new Number(3));
strict.notDeepEqual(new WeakSet(), new WeakSet());
strict.notDeepEqual(Promise.resolve(), Promise.resolve());
const re = /x/g;
re.lastIndex = 1;
strict.notDeepEqual(re,/x/g);
strict.notDeepEqual(new Error('x',{cause:undefined}),new Error('x'));
exact(new Error('x',{cause:{code:1}}),new Error('x',{cause:{code:1}}));
deepEqual(Float32Array.of(-0),Float32Array.of(0));
strict.notDeepEqual(Float32Array.of(-0),Float32Array.of(0));
exact(new Uint8Array([2,3,4]).subarray(1),Uint8Array.of(3,4));
strict.notDeepEqual(Object.assign(new Map(),{extra:true}),new Map());

partialDeepStrictEqual({x:1,y:[2,3,4]},{y:[2,4]});
partialDeepStrictEqual(new Set([{x:1,y:2},3]),new Set([{x:1}]));
partialDeepStrictEqual(new Map([[{k:1},{a:1,b:2}]]),new Map([[{k:1},{a:1}]]));
partialDeepStrictEqual(Uint8Array.of(1,2,3),Uint8Array.of(1,3));
strict.throws(() => partialDeepStrictEqual([1,2],[2,1]), AssertionError);
strict.throws(() => partialDeepStrictEqual([1,2],[1,1]), AssertionError);
strict.throws(() => partialDeepStrictEqual([1],['1']), AssertionError);
strict.throws(() => partialDeepStrictEqual({x:true},{x:false},'compare'), {
  message:'compare\n+ actual - expected\n\n  {\n+   x: true\n-   x: false\n  }\n',
  generatedMessage:false, operator:'partialDeepStrictEqual',
});
strict.throws(() => assert.fail(), {generatedMessage:true, message:'Failed'});
let called = 0;
strict.equal(1,1,() => { called++; return 'unexpected'; });
strict.equal(called,0);
strict.throws(() => strict.equal(1,2,(a,b) => a+' vs '+b), {message:'1 vs 2\n\n1 !== 2\n'});
strict.throws(() => assert.match('x',/y/,'expected %s','y'), /expected y/);
console.log('ok');
"#);
}

#[test]
fn error_matchers_and_diagnostics_preserve_original_values() {
    check_assertions(r#"
import assert, { AssertionError } from 'node:assert/strict';
import { inspect } from 'node:util';

const disk = Object.assign(new TypeError('disk full'), {code:'EIO', other:'private'});
const raise = () => { throw disk; };
const pattern = {code:'ENOENT', message:/disk/};
function verify(error,operator) {
  assert(error instanceof AssertionError);
  assert.equal(error.actual,disk);
  assert.equal(error.expected,pattern);
  assert.equal(error.operator,operator);
  assert.equal(error.generatedMessage,true);
  assert.equal(error.message,
    "Expected values to be strictly deep-equal:\n+ actual - expected\n\n  Comparison {\n" +
    "+   code: 'EIO',\n-   code: 'ENOENT',\n    message: 'disk full'\n  }\n");
  return true;
}
assert.throws(() => assert.throws(raise,pattern), e => verify(e,'throws'));
await assert.rejects(assert.rejects(Promise.reject(disk),pattern), e => verify(e,'rejects'));
assert.throws(raise, {message:/full/,code:'EIO'});
assert.throws(() => assert.throws(raise,{missing:undefined}), AssertionError);
assert.throws(() => assert.throws(raise,'wrong',undefined), {code:'ERR_INVALID_ARG_TYPE'});
assert.throws(() => assert.throws(raise,RangeError), {message:/Received "TypeError"/});
const A = class Identical extends Error {};
const B = class Identical extends Error {};
assert.throws(() => assert.throws(() => {throw new A('x');},B), {message:/different prototype/});
assert.throws(raise,function check(e) { return e === disk && Object.keys(this).length === 0; });
assert.throws(() => assert.throws(raise,function custom() {return 1;}), {
  message:'The "custom" validation function is expected to return "true". Received 1\n\nCaught error:\n\nTypeError: disk full'
});
assert.throws(() => assert.doesNotThrow(raise,RangeError), e => e === disk);
await assert.rejects(assert.doesNotReject(Promise.reject(disk),TypeError), {
  operator:'doesNotReject', message:'Got unwanted rejection.\nActual message: "disk full"'
});
const re = /full/g;
Object.defineProperty(re,'exec',{value() {throw new Error('unexpected exec');}});
assert.throws(raise,re);
assert.equal(re.lastIndex,20);
assert.throws(() => assert.equal(1,2,() => {throw disk;}), {generatedMessage:true,message:/1 !== 2/});

let reads = 0;
const row = {get id() { reads++; return 123; }};
assert.throws(() => assert.deepEqual(row,{id:456}), {message:/id: \[Getter: 123\]/});
// Ibex deliberately reuses the first read when formatting the failure.
assert.equal(reads,1);
const cycle = {};
cycle.self = cycle;
assert.throws(() => assert.equal(cycle,{}), {message:/<ref \*1> \{\n\+   self: \[Circular \*1\]/});
assert.throws(() => assert.equal('same here','same there'), {message:/\n {8}\^\n$/});
const bad = new Proxy([1], {ownKeys() {return [];}});
assert.throws(() => assert.deepEqual(bad,[1]), {message:"'ownKeys' on proxy: trap result did not include 'length'"});
const long = 'a'.repeat(512)+'tail';
const error = new AssertionError({actual:long,expected:"It's a line\n".repeat(15),operator:'strictEqual'});
assert(inspect(error).includes("actual: 'tail...'"));
assert(inspect(error).includes('"It\'s a line\\n" +\n    '));
assert.equal(error.actual,long);
assert.equal(error.expected.split('\n').length,16);
assert(!Object.keys(error).includes('name'));
console.log('ok');
"#);
}

fn check_assertions(source: &str) {
    let dir = TempDir::new("assertions");
    let entry = dir.path().join("compare.mjs");
    fs::write(&entry, source).unwrap();
    let exe = dir.path().join("compare");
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
    for mut cmd in [source, Command::new(&exe)] {
        let output = cmd.env("IBEX_GC_STRESS", "1").output().unwrap();
        assert!(output.status.success() && output.stderr.is_empty(), "{output:?}");
        assert_eq!(output.stdout, b"ok\n");
    }
}

#[test]
fn test_context_counts_loose_strict_partial_and_async_assertions() {
    let dir = TempDir::new("plan_modes");
    fs::write(dir.path().join("plan.cjs"), r#"
const {test} = require('node:test');
test('assertions retain mode and count',async t => {
  t.plan(8);
  const p = Object.assign(Object.create(null), {id:1});
  t.assert.equal(1,'1');
  t.assert.deepEqual(p,{id:'1'});
  t.assert.notDeepStrictEqual(p,{id:1});
  t.assert.partialDeepStrictEqual(p,{id:1});
  t.assert.strictEqual(typeof t.assert.Assert, 'undefined');
  await t.assert.rejects(Promise.reject(new Error('oh')), /oh/);
  await t.assert.rejects(require('assert').rejects({then(){}}), {code:'ERR_INVALID_ARG_TYPE'});
  await t.assert.doesNotReject(Promise.resolve());
});
"#).unwrap();
    let result = run_node_fixture(&dir, "plan.cjs", &[]);
    assert!(result.contains("ℹ pass 1") && result.contains("ℹ fail 0"), "{result}");
}

// @ref LLP 0019.003#32-binary-data — the native value paths allocate on a
// moving heap. Collect at every allocation to expose a pointer held too long.
#[test]
fn native_value_paths_match_node_and_survive_every_collection() {
    // Report every failure at once: CI builds platforms and features that a
    // local run does not.
    let mut failures = Vec::new();
    for name in [
        "native-values.mjs", "host-leaves.mjs", "node-globals.mjs", "module-calls.mjs", "module-constructs.mjs",
        "inspect-plain.mjs", "stream-delivery.mjs", "error-stacks.mjs", "env-proxy.mjs", "microtask-context.mjs", "microtask-queue.mjs", "remembered-values.mjs", "abort-signals.mjs", "url-parse.mjs", "checkpoint-order.mjs", "byte-leaves.mjs",
        #[cfg(feature = "net")]
        "dict-methods.mjs",
        #[cfg(feature = "net")]
        "http-last-response.mjs",
        #[cfg(feature = "net")]
        "many-connections.mjs",
    ] {
        let file = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        for stress in ["0", "1"] {
            let out = crate::compat::trusted(Command::new(ibex_bin()))
                .env("IBEX_GC_STRESS", stress)
                .arg(&file)
                .output()
                .unwrap();
            if !out.status.success() || out.stdout != b"ok\n" {
                failures.push(format!("{name}, GC stress {stress}: {out:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// @ref LLP 0001#8 — import reads bypass the export getter's frame. Live and
// uninitialized bindings, and other receivers at the same site, must not notice.
#[test]
fn import_reads_match_node_and_survive_every_collection() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/import-reads/main.mjs");
    for stress in ["0", "1"] {
        let out = crate::compat::trusted(Command::new(ibex_bin()))
            .env("IBEX_GC_STRESS", stress)
            .arg(file)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"ok\n");
    }
}

// @ref LLP 0024.001#21-full-chain-validated-epoch-guard-in-vmstate-iter_proto_clean_epoch —
// spread and the collection constructors read storage only when the iterators are the originals.
#[test]
fn direct_iteration_matches_the_protocol_and_survives_every_collection() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/direct-iteration.mjs");
    for (stress, size) in [("0", "long"), ("1", "short")] {
        let out = crate::compat::trusted(Command::new(ibex_bin()))
            .env("IBEX_GC_STRESS", stress)
            .args([file, size])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"ok\n");
    }
}

// @ref LLP 0019.003#6-source-loader — a package can compute the name of a built-in.
// It has nothing to compile, and still cannot load a file.
#[test]
fn a_package_computes_builtin_imports_and_reports_no_compile_cache() {
    let tmp = TempDir::new("computed_import");
    let app = tmp.path().join("app.mjs");
    fs::write(tmp.path().join("file.mjs"), "export const loaded = true;\n").unwrap();
    std::fs::write(
        &app,
        r#"import { constants, enableCompileCache, getCompileCacheDir } from "node:module";
const load = name => import(name);
const path = await load("node:path");
if (path !== await load("path") || path.join("a", "b") !== path.default.join("a", "b")) throw Error("path");
for (const name of ["./file.mjs", new URL("file.mjs", import.meta.url).href, "missing", "test"]) {
  const error = await load(name).then(() => { throw Error("loaded " + name); }, e => e);
  if (!(error instanceof TypeError)) throw error;
}
if (enableCompileCache("cache").status !== constants.compileCacheStatus.DISABLED) throw Error("cache");
if (getCompileCacheDir() !== undefined) throw Error("directory");
console.log("ok");
"#,
    )
    .unwrap();
    let packed = tmp.path().join("app");
    for bundler in ["native", "bun"] {
        if bundler == "bun" && Command::new("bun").arg("--version").output().is_err() {
            continue;
        }
        let build = crate::compat::trusted(Command::new(ibex_bin()))
            .args(["build", "--bundler", bundler, "--stub", env!("CARGO_BIN_EXE_ibex-stub"), "-o"])
            .args([&packed, &app])
            .output()
            .unwrap();
        assert!(build.status.success(), "{build:?}");
        let out = Command::new(&packed).current_dir(tmp.path()).output().unwrap();
        assert!(out.status.success(), "{bundler}: {out:?}");
        assert_eq!(out.stdout, b"ok\n");
    }
}

/// Fixtures that check a fast path against the slow path it replaces, or a strict twin.
#[test]
fn fast_paths_match_the_paths_they_replace() {
    for name in [
        "array-callbacks.mjs",
        "array-moves.mjs",
        "array-sorting.mjs",
        "enumeration-and-text.mjs",
        "iterator-helpers.mjs",
        "typed-array-subclasses.mjs",
        "iterators-and-copies.mjs",
        "json-indent.mjs",
        "native-limits.mjs",
        "object-spread.mjs",
        "sloppy-stores.cjs",
        "typed-array-copies.mjs",
        "typed-array-elements.mjs",
    ] {
        let file = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        let out = crate::compat::trusted(Command::new(ibex_bin())).arg(file).output().unwrap();
        assert!(out.status.success(), "{name}: {out:?}");
        assert_eq!(out.stdout, b"ok\n", "{name}");
    }
}
