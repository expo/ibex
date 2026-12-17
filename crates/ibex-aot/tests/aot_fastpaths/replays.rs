use super::*;

#[test]
fn aot_indexed_loop_alias_and_replay() {
    let ibc = compile_js(r#"
function gather(dst, src, coords, limit, hi, bias) {
  var pos = -1, x = 0;
  for (var i = 0; i < limit; i++) {
    x = coords[++pos] * 1.0;
    if (x < 0.5) x = 0.5;
    else if (x > hi) x = hi;
    var k = (x | 0) + bias;
    dst[pos] = src[k] + (x - k) * 0.5;
  }
  return pos + "|" + i + "|" + x + "|" + dst.join(",");
}
function gatherRows(dst, src, coords, step) {
  var pitch = step;
  function run(dst, src, coords, n) {
    for (var i = 0; i < n; i++) {
      var z = coords[i];
      if (z > 100000) z = 0;
      var k = z | 0;
      dst[i] = src[k + (k + 1) * pitch] + src[k + 1];
    }
  }
  pitch = pitch + 0;
  run(dst, src, coords, coords.length);
  return dst.join(",");
}
var d = [0.25, 1.75, 2.75, 3.25, 4.5];
for (const pitch of [1, 0.5, 4294967297, -1, 65534])
  print(gatherRows([0.75,0.5,0.125,0.25],d,[0.25,1.5,-1.25,65535],pitch));
var c = [-1.25, 0.75, 1.75, 5.25, 10.25];
// Aliased reads must observe previous writes. The next call misses
// after three commits, with pos already incremented in the trial iteration.
print(gather(d,d,c,5,4.5,0));
print(gather(d,d,c,5,5.5,0));
print(gather([0.25,1.25],d,c,5,4.5,0));
print(gather(d,d,[NaN, , 0.75, -0, 3.5],5,4.5,0));
// A converted key may be in bounds even when the original key isn't.
for (const bias of [0.25, -4294967296, 4294967296, NaN, Infinity])
  print(gather([0.5], [1.25], c, 1, 4.5, bias));
"#);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("/* indexed array loop */"));
    assert!(code.contains("uint32_t idx = _idx"));
    assert!(code.contains("uint32_t idx = _pos"));
    check_replay(&ibc, "indexed_loop");
}

#[test]
fn indexed_coordinates_recheck_bypassed_clamps() {
    let ibc = compile_js(r#"
function sample(out, data, xs, n, pos, hi, stride) {
  function run(out, data, xs, n, pos, hi) {
    for (var i = 0; i < n; ++i) {
      var x = xs[++pos];
      if (x < 0) x = 7; // May skip the upper clamp and exceed its bound.
      else if (x > hi) x = hi;
      var k = x | 0;
      out[pos] = data[k * stride] + data[k * stride + 1];
    }
    return i + "|" + pos + "|" + out.join(",");
  }
  stride = stride + 0;
  return run(out, data, xs, n, pos, hi);
}
var data = [1.25,2.25,3.25,4.25,5.25,6.25,7.25,8.25,9.25,10.25];
var xs = [0.25,1.25,-2.25,3.75,NaN];
for (const hi of [2.75, NaN, -1, 65535, Infinity])
  print(sample([0.25,0.25,0.25,0.25,0.25],data,xs,5,-1,hi,1));
for (const step of [2,0.5,-1,0,65534,4294967297])
  print(sample([1.5,2.5,3.5],data,xs,5,-1,2.5,step));
for (const start of [-1.25, -2, 0, 4294967295, NaN])
  print(sample([1.5,2.5,3.5],data,xs,3,start,2.5,1));
print(sample(data,data,xs,5,-1,2.5,1));
"#);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("uint32_t idx = _pos"));
    assert!(code.contains("if (_hi") && code.contains(" > _hi"));
    check_replay(&ibc, "indexed_bounds");
}

#[test]
fn numeric_append_crosses_backing_capacities() {
    let ibc = compile_js(r#"
function fill(n) {
  const values = [];
  for (let k = 0; k < n; k++) values[k] = k + 0.125;
  return values;
}
for (const n of [0, 1, 4, 8, 63, 64, 128, 255, 256, 257]) {
  const a = fill(n);
  a[n] = -0;
  a[n + 1] = NaN;
  a[n + 2] = Infinity;
  a[n + 3] = {value: n};
  print(a.length, a[0], a[n - 1], 1/a[n], a[n + 1], a[n + 2], a[n + 3].value);
}
const b = fill(4);
Object.setPrototypeOf(b, {set 4(v) { this.saved = v; }});
b[4] = 9;
print(b.length, b.saved);
"#);
    check_replay(&ibc, "numeric_append");
}

#[test]
fn aot_leaf_field_consumers_and_pic_misses() {
    let ibc = compile_js(r#"
function product(o) { return o.inner.value * 2; }
function choose(o, control) { return o.value == control.value ? o.left : o.right; }
const a = {value: -7, left: "a", right: "b"};
const values = [a, {b:0, value:2.5}, {c:1, value:-0}, {d:2, value:NaN}];
for (let i = 0; i < 12; ++i) {
  const inner = values[i & 3];
  print(product({inner}), 1 / product({inner}), choose(a, inner));
}
let reads = 0;
const p = {value: 42}, child = Object.create(p);
for (let i = 0; i < 4; ++i) print(product({inner:child}));
Object.defineProperty(p, "value", {get() { ++reads; return "3.25"; }});
print(product({inner:child}), product({inner:{}}), reads);
print(product({inner:"primitive"}));
a.value = "-7";
print(choose(a, {value:-7}), product({inner:a}));
const wide = {};
for (let i = 0; i < 16; ++i) wide["k" + i] = i;
wide.value = 12;
for (let i = 0; i < 4; ++i) print(product({inner:wide}));
"#);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("(_sv & STAG_MASK) != STAG_OBJECT, 0)) FL_BAIL()"));
    assert!(code.contains("(_sv & STAG_MASK) == STAG_BOXED_DOUBLE"));
    check_replay(&ibc, "leaf_field");
}

fn check_replay(ibc: &[u8], name: &str) {
    let dir = TempDir::new(name);
    let (expected, fuel) = run_interpreted(ibc);
    let bin = dir.path().join(name);
    compile_aot_binary(
        ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    for (args, stress) in [(&[][..], false), (&[][..], true), (&["--step-fuel", "3"][..], false)] {
        let mut cmd = Command::new(&bin);
        if stress {
            cmd.env("IBEX_GC_STRESS", "1");
        }
        let output = cmd.args(args).arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), expected);
        assert!(err.lines().any(|line| line == format!("fuel_spent={fuel}")), "{err}");
    }
}

#[test]
fn arithmetic_in_large_module_keeps_guarded_array_access() {
    let mut source = String::new();
    for i in 0..100 {
        source.push_str(&format!("function pad{i}(x) {{ return x + {i}; }}\n"));
    }
    source.push_str(r#"
function update(xs, factors, scale) {
  for (var i = 0; i < xs.length; i++) {
    var v = xs[i] * scale;
    if (v > 0) v += factors.x;
    else v -= factors.y;
    if (v > 12) v = v * 3 - factors.z;
    if (v < 2) v = v * 2 + factors.x;
    xs[i] = v;
  }
  return xs.join(",");
}
var f = {x: 2, y: 1, z: 5}, xs = [1.25, 4.5, 6, -7, 9.5];
print(update(xs, f, 3));
print(update(xs, f, 2));
delete xs[2];
print(update(xs, f, 2));
var calls = 0;
Object.defineProperty(xs, "2", {
  get: function() { calls++; return 3; },
  set: function(v) { calls += v; }
});
print(update(xs, f, 3), calls);
"#);
    let ibc = compile_js(&source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("int _gbv_hit = 0"));
    check_replay(&ibc, "indexed_arithmetic");
}

#[test]
fn descending_fill_preserves_the_final_test_and_fuel() {
    let source = r#"
function clear(a, n) {
  while (--n >= 0) a[n] = 0;
  return n;
}
function fill(a, n, v) {
  while (--n >= 0) a[n] = v;
  return n;
}
var a = [1.5, 2.5, 3.5, 4.5, 5.5, 6.5];
print(clear(a, 5), a.join(","));
for (var i = 6; i < 40; ++i) a.push(i + 0.25);
print(clear(a, 35), a.join(","));
print(fill(a, 12, -0), 1 / a[2], a[12]);
print(fill(a, 20, NaN), a[19], a[20]);
print(fill(a, 0, 3), clear(a, -2), clear(a, 1.5), a[0.5]);
print(fill(a, 42, 3.75), a.length, a[41]);
print(fill(a, 4, "text"), a[3]);
var seen = "";
Object.defineProperty(a, "1", {set: function(v) { seen += v + "/" + a[2] + "/" + a[0]; }});
print(clear(a, 4), seen, a[0]);
"#;
    let ibc = compile_js(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert_eq!(code.matches("descending dense fill").count(), 2);
    let variant = source.replace("a[n] = v", "a[n] = n");
    let code = ibex_aot::emit_c_module(&compile_js(&variant)).unwrap();
    assert_eq!(code.matches("descending dense fill").count(), 1);
    check_replay(&ibc, "descending_fill");
}

#[test]
fn aot_array_fill_does_not_repeat_a_locked_realm_getter() {
    // A replacement lookup after the getter would now find the intrinsic.
    let dir = TempDir::new("fill-getter");
    let bin = dir.path().join("fill").with_extension(EXE_EXTENSION);
    let ibc = compile_js(r#"
        const a = new Array(8192);
        let reads = 0;
        const holder = Object.create(Array.prototype);
        Object.defineProperty(holder, 'fill', { get() {
            ++reads;
            Object.setPrototypeOf(a, Array.prototype);
            return Array.prototype.fill;
        } });
        Object.setPrototypeOf(a, holder);
        const first = a.fill(71);
        const second = a.fill(42, 4096);
        print(reads, first === second, a[0], a[8191]);
    "#);
    let (output, fuel) = run_interpreted(&ibc);
    assert_eq!(output, "1 true 71 42");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()),
        ubsan: true,
        ..Default::default()
    }).unwrap();
    let run = Command::new(&bin)
        .args(["--step-fuel", "53", "--print-fuel"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), output);
    assert!(stderr.lines().any(|line| line == format!("fuel_spent={fuel}")), "{stderr}");
}
