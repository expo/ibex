//! @ref LLP 0037.000#78 — specialize the short path without observing a partial write on a miss.
use super::*;
use ibex_aot::analyze::{DecodedOp::*, analyze_function};

// A small packet format with its own tag bias, cutoffs, reserve size,
// field names and capture order. The long and non-ASCII paths differ.
const SAMPLE: &str = r#"
function run(threshold,fallback){
function measure(s) {
  const n=s.length;
  let size=0, i=0;
  while(i<n) {
    let k=s.charCodeAt(i++);
    if ((k & 0xffffff80) === 0) { size++; continue; }
    else size+=2;
  }
  return size;
}
function copy(s,out,start) {
  const n=s.length;
  let at=start, i=0;
  while(i<n) {
    let k=s.charCodeAt(i++);
    if ((k & 0xffffff80) === 0) { out[at++]=k; continue; }
    else {out[at++]=255;out[at++]=k;}
  }
}
function choose(s,out,start) {
  if(s.length>threshold) fallback(s,out,start);
  else copy(s,out,start);
}
class Packet {
  constructor() {
    this.at=0;
    this.buf=new Uint8Array(256);
    this.dv=new DataView(this.buf.buffer);
  }
  reserve(n) {
    const end=this.at+n;
    if(this.dv.byteLength < end) this.fail(end);
  }
  fail(n){throw n;}
  byte(x) { this.reserve(1); this.dv.setUint8(this.at,x); this.at++; }
  prefix(n) { if(n<11) this.byte(137+n); else this.fail(-1); }
  write(s) {
    const n=measure(s);
    this.reserve(4+n);
    this.prefix(n);
    choose(s,this.buf,this.at);
    this.at+=n;
  }
}
const p = new Packet();
let seen = "";
for (let i=0;i<32;i++) p.write("abc");
print(p.at,p.buf[124],p.buf[125],p.buf[126],p.buf[127]);
for (const s of ["", "í", "abcdefgh", "abcdefghijklmnop"]) {
  p.at=0;
  try { p.write(s); print(p.at,p.buf[0],p.buf[1]); }
  catch (e) { print(e,p.at); }
}
p.at=251;
try {p.write("abc");} catch (e) {print(e,p.at,p.buf[p.at]);}
const previous = String.prototype.charCodeAt;
String.prototype.charCodeAt = function(i) { seen+="c";return 120; };
p.at=0;
p.write("ab");
String.prototype.charCodeAt = previous;
print(seen,p.at,p.buf[1],p.buf[2]);
const setter = DataView.prototype.setUint8;
DataView.prototype.setUint8 = function(i,x){ seen+="w"; throw x; };
try {p.write("abc");} catch(e) {print(e,seen,p.at);}
DataView.prototype.setUint8 = setter;
const normal=Packet.prototype.reserve;
Packet.prototype.reserve = function(n) {seen+=n;if (n===1) throw 31;};
try {p.write("abc");} catch(e) {print(e,seen,p.at);}
Packet.prototype.reserve=normal;
Object.defineProperty(p,"buf",{ get(){seen+="g";throw 83;} });
try {p.write("abcd");} catch(e) {print(e,seen,p.at,p.dv.getUint8(p.at-1));}
}
function other(s,out,i) {out[i]=7;}
run(7,other);
run(2,other);
"#;

fn profile(ibc: &[u8]) -> (ibex_aot::EmitOptions, u32) {
    let view = ibex_bc::verify_module_header(ibc).unwrap();
    let id = |name: &str| {
        (0..view.header.num_functions)
            .find(|&i| {
                view.string_to_rust(view.function_meta(i).unwrap().name_str)
                    .as_deref()
                    == Some(name)
            })
            .unwrap()
    };
    let mut fb = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(ibc),
        ..Default::default()
    };
    for (caller, targets) in [
        ("write", &["measure", "reserve", "prefix", "choose"][..]),
        ("prefix", &["byte"][..]),
        ("choose", &["other", "copy"][..]),
    ] {
        let owner = id(caller);
        let f = analyze_function(&view, owner).unwrap();
        for (inst, name) in f
            .insts
            .iter()
            .filter(|i| {
                matches!(
                    i.op,
                    Call1 { .. } | CallThis1 { .. } | CallProp1 { .. } | Call3 { .. }
                )
            })
            .zip(targets)
        {
            fb.mono_calls
                .insert((owner, (inst.pc + inst.len - 1) as u32), (id(name), 1000));
        }
    }
    let emit = ibex_aot::EmitOptions {
        pgo_feedback: Some(Arc::new(fb)),
        ordinary: true,
        ..Default::default()
    };
    (emit, id("write"))
}

#[test]
fn encode_region_rechecks_nested_methods_and_closure_environment() {
    let ibc = compile_js(SAMPLE);
    let (emit, id) = profile(&ibc);
    let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    assert!(code.contains(&format!("cost = ibex_aot_encode_{id}(vm, fp, a0)")));
    let expected = run_interpreted(&ibc, false, false);
    assert!(expected.0.starts_with("128 140 97 98 99"));
    assert!(expected.0.contains("128 140 7 0 0"));
    assert!(expected.0.ends_with("83 ccccw71g 4 141"));
    let dir = TempDir::new("encode");
    let bin = dir.path().join("encoder").with_extension(EXE_EXTENSION);
    let trace = code.replace(
        "if (cost) { vm->fuel_budget_left",
        "if (cost) { fputs(\"encoded\\n\", stderr); vm->fuel_budget_left",
    );
    ibex_aot::link_c_with_runtime(
        &format!("#include <stdio.h>\n{trace}"),
        ibex_aot::fnv1a64(&ibc),
        &bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    let run = Command::new(&bin).arg("--no-lockdown").output().unwrap();
    let events = String::from_utf8_lossy(&run.stderr);
    assert!(events.matches("encoded").count() >= 20, "{events}");
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for grant in [11, 127, 511] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(grant), false),
            run_step_fuel_interp(&ibc, grant, false)
        );
    }
}

#[test]
fn encode_region_preserves_cold_prototype_walk_fuel() {
    // Every 64 prototype hops cost fuel on a miss. Arrange for each
    // repeated lookup to miss separately, with its sibling already hot.
    let (writer, _) = SAMPLE.split_once("const p = new Packet();").unwrap();
    let probe = r#"
function deep(holder) {
    for (let i=0;i<65;i++) holder=Object.create(holder);
    return holder;
}
const p = new Packet();
p.write("abc");
const chars = String.prototype.charCodeAt;
const proto = Object.getPrototypeOf(String.prototype);
delete String.prototype.charCodeAt;
Object.setPrototypeOf(String.prototype,deep({charCodeAt:chars}));
p.at=0;
p.write("abcdefgh"); // count hot, short copier still cold
p.write("abc");
print(p.at,p.buf[9],p.buf[10]);
Object.setPrototypeOf(String.prototype,proto);
String.prototype.charCodeAt=chars;

const q=new Packet(), methods=Packet.prototype;
q.reserve=methods.reserve;
const byte=methods.byte;
delete methods.reserve;
Object.setPrototypeOf(methods,deep({reserve:q.reserve}));
// Populate the outer reserve site on p and the writer's DataView site
// on q. Only q has used the nested reserve site since the epoch change.
methods.byte=function(){};
p.write("abc");
methods.byte=byte;
q.byte(1);
p.at=0;
p.write("abc");
print(p.at,p.buf[0],p.buf[1],q.at);
}
function other(s,out,i) {out[i]=7;}
run(7,other);
"#;
    let ibc = compile_js(&format!("{writer}{probe}"));
    let (emit, id) = profile(&ibc);
    let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    assert!(code.contains(&format!("cost = ibex_aot_encode_{id}(vm, fp, a0)")));
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "13 140 97\n4 140 97 1");
    let dir = TempDir::new("encode-cold");
    let bin = dir.path().join("encoder").with_extension(EXE_EXTENSION);
    ibex_aot::compile_aot_binary_with_emit(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ubsan: true,
            ..Default::default()
        },
        &emit,
    )
    .unwrap();
    assert_eq!(run_aot_bin(&bin, false, None, false), expected);
}

#[test]
fn encode_region_declines_changed_effects_and_aliases() {
    for (old, new) in [
        ("this.at+=n", "this.at+=1"),
        ("out[at++]=k; continue", "out[at++]=i; continue"),
        ("this.reserve(1)", "this.fail(1)"),
        ("this.prefix(n)", "this.prefix(n); this.fail(n)"),
        ("s.charCodeAt(i++)", "s.charCodeAt(++i)"),
        ("0xffffff80", "0xffffffc0"),
    ] {
        let ibc = compile_js(&SAMPLE.replace(old, new));
        let (emit, _) = profile(&ibc);
        let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
        assert!(!code.contains("cost = ibex_aot_encode_"), "accepted {new}");
    }
}
