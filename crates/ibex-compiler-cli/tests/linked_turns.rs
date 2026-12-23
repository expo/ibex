//! @ref LLP 0037.000#107 — both backends use the same typed body.
//! Link an ibex-aot-rt built with aot-census,aot-turns on either host.
#![cfg(any(
    all(target_arch = "aarch64", target_os = "macos"),
    all(target_arch = "x86_64", target_os = "linux")
))]
use std::{
    fs,
    process::{Command, Output},
};

fn passed(out: Output) -> Output {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

fn observed(o: &Output) -> (i32, &[u8], Vec<&str>) {
    let events = std::str::from_utf8(&o.stderr)
        .unwrap()
        .lines()
        .filter(|s| {
            ![
                "ibex-turn",
                "IBEX_AOT_CENSUS ",
                "IBEX_AOT_SUMMARY ",
                "IBEX_AOT_EXIT ",
            ]
            .iter()
            .any(|p| s.starts_with(p))
        })
        .collect();
    (o.status.code().expect("crashed"), &o.stdout, events)
}

fn counter(o: &Output, prefix: &str) -> u32 {
    std::str::from_utf8(&o.stderr)
        .unwrap()
        .split_once(prefix)
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
#[ignore = "requires IBEX_AOT_RT_LIB built with aot-census,aot-turns"]
fn checked_backedges() {
    let fixture = include_str!("ibex4/chain.js");
    let (head, rest) = fixture.split_once("  run(ids)").unwrap();
    let (method, _) = rest.split_once("\n}").unwrap();
    let source = format!(
        r#"{head}
    run(ids){method}
    repeat(ids){method}
}}
const a=new Chain(68),b=new Chain(68), ids=new Uint32Array(68);
for(let k=0;k<68;++k)ids[k]=k;
console.log(a.run(ids),b.repeat(ids),b.count);
a.a=new Uint32Array(a.b.buffer);
a.count=268435420;
console.log(a.run(ids),a.count,a.b[36]);
ids[7]=3000000000;
console.log(b.repeat(ids),b.b[7]);
let touched=0;
Object.defineProperty(a,"b",{{get(){{++touched;throw 97}}}});
try{{a.run(ids)}}catch(e){{console.log("caught",e,touched,a.a[0])}}
"#
    );
    check(&source, None);
    // The same compact receiver crosses its signed heap-slot limit.
    check(&source, Some("signed"));
}

// @ref LLP 0037.000.000#4 — check every pause before and after swapping
// references and updating a receiver, including a throw in a later read.
#[test]
#[ignore = "requires IBEX_AOT_RT_LIB built with aot-census,aot-turns"]
fn conditional_exits() {
    check(include_str!("ibex4/branches.js"), Some("finish"));
}

#[test]
#[ignore = "requires IBEX_AOT_RT_LIB built with aot-census,aot-turns"]
fn buffer_counted_backedge() {
    check(
        r#"
function fill(a,b,n) {
  let i=0
  for(;i<n;++i) {
    if(a[i]<0)break
    a[i]=a[i]+1
    b[i]=a[i]+2
  }
  return i
}
let a=new Int32Array(66),b=new Int32Array(66)
console.log(fill(a,b,66),fill(a,b,66),a[65],b[65])
console.log(fill(a,a,2),a[1])
let touched=0
let short={0:4,get 1(){++touched;throw 97}}
try {fill(short,b,2)}catch(e){console.log("caught",e,touched)}
"#,
        Some("counted"),
    );
}

#[test]
#[ignore = "requires IBEX_AOT_RT_LIB built with aot-census,aot-turns"]
fn buffer_partial_write() {
    // Start at 1 so even the low word of 1.1 affects the retry.
    // A one-word log forces recovery halfway through each write.
    check(
        r#"
function advance(a,n) {
  let i=0,pending
  try {
    for(;i<n;++i) {
      if(a[i]<0){pending=i;throw 97}
      a[i]=a[i]+0.1
    }
  } catch(e) {console.log("caught",e,i)}
  return [i,pending]
}
let x=new Float64Array(66)
x.fill(1)
console.log(advance(x,66)[0],advance(x,66)[0],x[65]===1+0.1+0.1)
x[1]=-1
console.log(advance(x,66).join(","),x[0]===1+0.1+0.1+0.1,x[1])
"#,
        Some("buffers"),
    );
}

// @ref LLP 0037.000#187 — a dependency reached only on a throwing
// path must not guard the loop. Replay the first store exactly once.
#[test]
#[ignore = "requires IBEX_AOT_RT_LIB built with aot-census,aot-turns"]
fn rejected_dependency() {
    check(
        r#"
function fill(a,b,n,cold) {
  let i=0
  for(;i<n;++i) {
    a[i]=a[i]+1
    if(i===cold)throw Math.floor(i+96.5)
    b[i]=a[i]+2
  }
  return i
}
let a=new Int32Array(66),b=new Int32Array(66)
console.log(fill(a,b,66,-1),fill(a,b,66,-1),a[65],b[65])
try {fill(a,b,66,1)}catch(e){console.log("caught",e,a[1]-2,b[1])}
"#,
        Some("paths"),
    );
}

#[test]
#[ignore = "requires IBEX_AOT_RT_LIB built with aot-census,aot-turns"]
fn signed_recovery() {
    let text = check(
        r#"
function fill(a,b,c,n) {
  for(let i=0;i<n;++i){
    b[i]=b[i]+1
    if(b[i]<0)break
    c[i]=a[i]*2-1
  }
}
let a=new Int32Array(66),b=new Int32Array(66),c=new Int32Array(66)
a.fill(536870912)
fill(a,b,c,66)
fill(a,b,c,66)
console.log(b[65],c[65])
a[0]=1073741824
a[1]=2147483647
fill(a,b,c,2)
console.log(b[0],c[0],b[1],c[1])
let touched=0
try {fill({get 0(){++touched;throw 97}},b,c,2)}
catch(e){console.log("caught",e,touched,b[0],c[0])}
// The same argument can change width or signedness after a throw.
fill(new Uint32Array([4294967295,2147483648]),b,c,2)
console.log(b[1],c[0],c[1])
fill(new Float64Array([0.75,-0]),b,c,2)
console.log(b[1],c[0],c[1])
"#,
        Some("signed"),
    );
    assert!(
        text.contains("2 1073741823\n3 2147483647 3 -3\ncaught 97 1 4 2147483647\n4 -3 -1\n5 0 -1"),
        "{text}"
    );
}

#[test]
#[ignore = "requires IBEX_AOT_RT_LIB built with aot-census,aot-turns"]
fn double_recovery() {
    let text = check(
        r#"
function fill(a,b,c,n) {
  let last=0.5
  for(let i=0;i<n;++i){
    b[i]=b[i]+1
    last=a[i]
    if(last<i)break
    c[i]=b[i]+3
  }
  return last
}
let a=new Float64Array(66),b=new Int32Array(66),c=new Int32Array(66)
a.fill(NaN)
let x=fill(a,b,c,66),y=fill(a,b,c,66)
console.log(x!==x,y!==y,b[65],c[65])
a[1]=-0
console.log(1/fill(a,b,c,2),b[1],c[1])
let touched=0
try {fill({get 0(){++touched;throw 97}},b,c,2)}
catch(e){console.log("caught",e,touched,b[0],c[0])}
"#,
        Some("doubles"),
    );
    assert!(
        text.contains("true true 2 5\n-Infinity 3 5\ncaught 97 1 4 6"),
        "{text}"
    );
}

// @ref LLP 0037.000#240 — outer stores bracket a child with a loop.
// Test the reservation on each side, including aliased reads, a
// partial last row and recovery after a store before an exception.
#[test]
#[ignore = "requires IBEX_AOT_RT_LIB built with aot-census,aot-turns"]
fn grouped_guards() {
    let text = compare(
        r#"
class Meter {
  constructor(size) {
    this.data = new Float64Array(size * 2);
    this.before = new Int32Array(size);
    this.after = new Int32Array(size);
    this.sums = new Float64Array(size);
    for (let k = 0; k < size * 2; k++) this.data[k] = k + 0.5;
  }
  pair(id) {
    let a = this.data;
    return a[id * 2] + a[id * 2 + 1];
  }
  sum(id, limit) {
    let total = 0.25;
    let j = 0;
    while (true) {
      this.after[id] = this.after[id] + 1;
      total += this.pair(id);
      if (++j === limit) break;
    }
    return total;
  }
  run(ids, n) {
    let result = 0.5;
    for (let i = 0; i < ids.length; i++) {
      this.before[i] += 1;
      let value = this.sum(ids[i], n);
      this.sums[i] = value;
      result += value;
      this.after[i] += 3;
    }
    return result;
  }
}
let rows=new Uint32Array(66);
for(let i=0;i<rows.length;++i)rows[i]=i;
let c=new Meter(66);
console.log(c.run(rows,2),c.run(rows,1),c.before[65],c.after[65],c.sums[65]);
let ids=new Uint32Array([1,0,2]);
c.sums=c.data;
console.log(c.run(ids,2),c.data[0],c.data[2],c.before[0],c.after[0]);
c.data=c.data.subarray(0,5);
console.log(c.run(ids,1),c.before[2],c.after[2]);
ids[2]=268435455;
console.log(c.run(ids,1),c.before[2],c.after[2]);
let touched=0;
Object.defineProperty(c,"data",{get(){ ++touched;throw 97; }});
try { c.run(ids,2); } catch(e) { console.log("caught",e,touched,c.before[0],c.after[0]); }
"#,
        Some("doubles"),
        true,
    );
    assert!(
        text.contains(
            "17441 8729 2 9 262.25\n60.75 12.25 20.25 3 14\nNaN 4 18\nNaN 5 21\ncaught 97 1 6 22"
        ),
        "{text}"
    );
}

fn check(source: &str, policy: Option<&str>) -> String {
    compare(source, policy, false)
}
fn compare(source: &str, policy: Option<&str>, grouped: bool) -> String {
    let branches = policy == Some("finish");
    // The two checked_backedges runs share a source. Exercise static
    // inference with the stronger signed policy on the second run.
    let inferred = policy.is_some();
    let dir = std::env::temp_dir().join(format!("ibex-turns-{}", getrandom::u64().unwrap()));
    fs::create_dir(&dir).unwrap();
    let cc = dir.join("ibex3c");
    fs::copy(env!("CARGO_BIN_EXE_ibex3c"), &cc).unwrap();
    let lib = dir.join("libibex_aot_rt.a");
    fs::copy(std::env::var_os("IBEX_AOT_RT_LIB").unwrap(), &lib).unwrap();
    fs::write(dir.join("main.mjs"), source).unwrap();
    fs::write(dir.join("none"), "[]").unwrap();
    let compile = |name: &str, sample: &str| {
        let mut cmd = Command::new(&cc);
        cmd.current_dir(&dir)
            .args(["main.mjs", "-o", name])
            .env("IBEX_AOT_RT_LIB", &lib)
            .env_remove("IBEX_AOT_IBEX4_REACH")
            .env_remove("IBEX_AOT_IBEX4_RECORDS")
            .env_remove("IBEX_AOT_IBEX4_TURN_GUARDS")
            .env_remove("IBEX_AOT_TURN_LOG")
            .env_remove("IBEX_AOT_TURN_LIMIT")
            .env_remove("IBEX_AOT_IBEX4_BRANCHES")
            .env_remove("IBEX_AOT_IBEX4");
        if name == "empty" {
            cmd.args(["--aot=ssa", "--aot-select", "none"]);
        } else {
            cmd.args(["--aot", "--aot-select", "all"])
                .env("IBEX_AOT_IBEX4", "turns")
                .env("IBEX_AOT_IBEX4_TURNS", sample)
                .env("IBEX_AOT_TURN_TRACE", "1");
            if sample == "static" {
                let branches = if policy == Some("signed") {
                    "signed"
                } else {
                    "doubles"
                };
                cmd.env("IBEX_AOT_IBEX4_REACH", "traversals")
                    .env("IBEX_AOT_IBEX4_BRANCHES", branches);
            } else if let Some(policy) = policy {
                cmd.env("IBEX_AOT_IBEX4_BRANCHES", policy);
            }
            if branches {
                cmd.env("IBEX_AOT_IBEX4_RECORDS", "value");
                if name == "static" {
                    cmd.env("IBEX_AOT_IBEX4_TURN_GUARDS", "check");
                }
            }
            if grouped {
                cmd.env("IBEX_AOT_IBEX4_TURN_GUARDS", "check");
                if name == "inspect" {
                    cmd.args(["--emit-c", "guards.c"]);
                }
            }
            if name.ends_with("undo") {
                cmd.env("IBEX_AOT_TURN_LOG", "1");
            }
        }
        cmd.output().unwrap()
    };
    let run = |name: &str, stress: bool, args: &[&str]| {
        Command::new(dir.join(name))
            .current_dir(&dir)
            .args(["--print-fuel", "--max-heap-mb", "1"])
            .args(args)
            .env("IBEX_AOT_TRACE_PAUSES", "1")
            .env("IBEX_AOT_GC_STRESS", if stress { "1" } else { "0" })
            .output()
            .unwrap()
    };
    passed(compile("empty", ""));
    // @ref LLP 0037.000#3 — compile the proposal before any guest runs.
    // A changed view, alias or throwing getter must still reach bytecode
    // at the correct effect boundary, even with only one undo slot.
    if inferred {
        for mode in ["static", "static-undo"] {
            let out = passed(compile(mode, "static"));
            let log = String::from_utf8_lossy(&out.stderr);
            assert!(
                log.contains("typed turn ") && log.contains(" score="),
                "{log}"
            );
        }
    }
    passed(compile("observe", "train"));
    let sample = passed(run("observe", false, &[]));
    let reference = passed(run("empty", false, &[]));
    assert_eq!(observed(&sample), observed(&reference));
    let log = String::from_utf8(sample.stderr).unwrap();
    fs::write(
        dir.join("stale"),
        log.replace("ibex-turn-auto ", "ibex-turn-auto 1"),
    )
    .unwrap();
    assert!(!compile("bad", "stale").status.success());
    fs::write(dir.join("profile"), log).unwrap();
    if grouped {
        passed(compile("inspect", "profile"));
        let code = fs::read_to_string(dir.join("guards.c")).unwrap();
        assert!(code.contains("0x10000000u?"));
        assert!(code.contains("__builtin_trap();--s->left;"));
        assert!(code.contains("s->count+4u<=LOG_CAP"));
        assert!(code.contains("s->count+1u<=LOG_CAP"));
    }
    for mode in ["checked", "undo", "static", "static-undo"] {
        if mode.starts_with("static") {
            if !inferred {
                continue;
            }
        } else {
            let out = passed(compile(mode, "profile"));
            let log = String::from_utf8_lossy(&out.stderr);
            assert!(log.contains("typed turn "), "{log}");
        }
        let got = passed(run(mode, false, &[]));
        assert_eq!(observed(&got), observed(&reference));
        if matches!(policy, Some("counted" | "buffers")) && mode == "checked" {
            assert!(counter(&got, "finishes=") >= 2);
        }
        if branches && mode == "static" {
            // A swap can leave one comparator argument unchanged.
            assert!(counter(&got, "reused=") > 0);
            // Both callback bodies must be selected at the live guard.
            assert!(counter(&got, "commits=") >= 130);
            assert!(counter(&got, "finishes=") >= 2);
            assert!(counter(&got, "rollbacks=") > 0);
        }
        if branches && mode == "checked" {
            // The second comparator is only admitted by the family proof.
            assert!(counter(&got, "commits=") >= 195);
            assert!(counter(&got, "finishes=") >= 3);
            assert!(counter(&got, "rollbacks=") > 0);
        }
        assert!(
            counter(
                &got,
                if mode.ends_with("undo") {
                    "rollbacks="
                } else {
                    "commits="
                }
            ) >= 128
        );
        for (stress, args) in [(false, &["--no-lockdown"][..]), (true, &[][..])] {
            let out = passed(run(mode, stress, args));
            assert_eq!(counter(&out, "commits="), 0);
            assert_eq!(observed(&out), observed(&run("empty", stress, args)));
        }
    }
    assert!(
        std::str::from_utf8(&reference.stdout)
            .unwrap()
            .contains("caught 97 1")
    );
    let text = std::str::from_utf8(&reference.stdout).unwrap();
    if policy == Some("paths") {
        assert!(text.contains("66 66 2 4\ncaught 97 1 4"), "{text}");
    }
    if policy == Some("counted") {
        assert!(text.contains("66 66 2 4\n2 5"), "{text}");
    }
    if policy == Some("buffers") {
        assert!(
            text.contains("66 66 true\ncaught 97 1\n1,1 true -1"),
            "{text}"
        );
    }
    if branches {
        assert!(text.contains("changed 13 72 5"));
        assert!(text.contains("hole true"));
    }
    let ticks = counter(&reference, "fuel_spent=");
    for flag in ["--step-fuel", "--fuel"] {
        for n in 1..=ticks + 1 {
            let arg = n.to_string();
            let args = [flag, &arg];
            let expected = run("empty", false, &args);
            for name in if inferred {
                &["checked", "static"][..]
            } else {
                &["checked"][..]
            } {
                let out = run(name, false, &args);
                assert_eq!(observed(&out), observed(&expected), "{name} {flag} {n}");
            }
        }
    }
    fs::remove_dir_all(&dir).unwrap();
    text.to_owned()
}
