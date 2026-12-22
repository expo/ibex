//! @ref LLP 0037.000#25 — link the actual call site and compare it to zero native entries.
use super::{
    tests::{callback_site, script},
    *,
};
use ibex_ssa::driver_obj::emit_standalone_object_with_regions;
use std::{fs, process::Command};

#[test]
#[ignore = "requires clang and IBEX_AOT_RT_LIB built with aot-census"]
fn field_calls_preserve_refills_and_observable_property_changes() {
    let bytes = script(
        r#"
        function leaf(o,i){return o.x+o.y+i}
        function walk(f,o,n){let s=0;for(let i=0;i<n;i++)s+=f(o,i);return s}
        function other(o,i){return o.y-i}
        function assign(a,b){this.buf[a]=b;if(b!==3)this.buf[b]=a}
        function direct(o,a,b){return o.write(a,b)}
        function saved(o,a,input){return o.write(a,input.b)}
        const data=new Int32Array(8), rec={buf:data,write:assign};
        let effects=0;
        for(let n=0;n<128;n++){
            direct(rec,0,1);
            saved(rec,2,{b:3});
        }
        if(data[0]!==1 || data[1]!==0 || data[2]!==3 || data[3]!==0)throw "pair";
        saved(rec,4,{get b(){rec.write=function(){effects++};return 5}});
        direct(rec,0,1);
        if(effects!==1 || data[5]!==4 || data[4]!==5)throw "saved";
        rec.write=assign;
        Object.defineProperty(rec,"buf",{get(){
            effects++;if(effects===3)throw 23;return data;
        }});
        let thrown=0;
        try{direct(rec,6,7)}catch(e){thrown=e}
        if(thrown!==23 || effects!==3 || data[6]!==7 || data[7]!==0)throw "partial";
        let reads=0, caught=0;
        const o={x:7,y:11};
        const warm=walk(leaf,o,8193);
        if(warm!==8193*(4096+18))throw "warm";
        // @ref LLP 0037.000#34 — a warm final call and a fractional
        // limit must not force child entry. Repeat past the census bound.
        for(let j=0;j<128;j++){
            if(walk(leaf,o,1)!==18 || walk(leaf,o,2)!==37 ||
               walk(leaf,o,3.25)!==78)throw "short";
        }
        for(let n=7;n<=10;n++){
            if(walk(leaf,o,n)!==n*(35+n)/2)throw "unroll";
        }
        o.x=Infinity;
        o.y=-Infinity;
        const nan=walk(leaf,o,10);
        if(nan===nan)throw "nan";
        o.y=11;
        o.x=2.25;
        const changed=walk(leaf,o,33), second=walk(other,o,4);
        const swapped=walk(leaf,{y:3.75,x:4},21);
        const fractional=walk(leaf,o,9.25);
        Object.defineProperty(o,"x",{get(){
            reads++;
            if(reads===4)throw 17;
            o.y++;return reads;
        }});
        try{walk(leaf,o,9)}catch(e){caught=e}
        const after=walk(leaf,o,2);
        if(caught!==17 || reads!==6 || o.y!==16)throw "effect";
        console.log(warm,changed,second,swapped,fractional,after,reads);

        // @ref LLP 0037.000#28 — keep a signed index across a backedge,
        // then exercise exits before the lookup, argument and saved call.
        var power = Math.pow;
        function nearest(start,ids,coords,links,x,y) {
            if (start[0] === -1) return -1;
            let best = power(x-coords[0],2) + power(y-coords[1],2);
            let i = start[0];
            do {
                const t = ids[i];
                const d = power(x-coords[t*2],2) + power(y-coords[t*2+1],2);
                if (d < best) best = d;
                const next = i % 3 === 2 ? i - 2 : i + 1;
                i = links[next];
            } while (i !== -1);
            return best;
        }
        const start = new Int32Array([0]), ids = new Uint32Array([2,0,1]);
        const coords = new Float64Array([0,0,3,4,5,6]), links = new Int32Array([-1,2]);
        for (let i=0;i<32;i++) {
            if (nearest(start,ids,coords,links,3,4)!==0) throw "index";
        }
        if (nearest(start,ids,coords.subarray(0,3),links,3,4)!==25) throw "partial";
        power = Math.pow.bind(null,1);
        if (nearest(start,ids,coords,links,3,4)!==2) throw "bound";
        power = Math.pow;
        let calls=0;
        const changing={get 0() {power=()=>{calls++;return 100};return 0},1:0,2:3,3:4,4:5,5:6};
        if (nearest(start,ids,changing,links,3,4)!==109 || calls!==5) throw "saved power";
        power = Math.pow;
        const late={get 1(){calls++;throw 83}};
        try { nearest(start,ids,coords,late,3,4) } catch (e) { caught=e }
        if (caught!==83 || calls!==6) throw "link exit";

        // At (5,6), stale index 0 finds an exact match. Index 2 visits only (3,4).
        let startReads=0;
        const changingStart={get 0(){return ++startReads===1 ? 0 : 2}};
        if (nearest(changingStart,ids,coords,links,5,6)!==8 || startReads!==2)
            throw "sentinel getter";
        let coordReads=0;
        const moving={get 0(){coordReads++;start[0]=2;return 0},1:0,2:3,3:4,4:5,5:6};
        if (nearest(start,ids,moving,links,5,6)!==8 || coordReads!==1 || start[0]!==2)
            throw "start changed between reads";

        // @ref LLP 0037.000#37 — compare the actual four-byte stores with
        // the VM, including their bits when the result is zero or NaN.
        function project(out,p,m) {
            const x=p[0], y=p[1];
            out[0]=m[0]*x+m[2]*y+m[4];
            out[1]=m[1]*x+m[3]*y+m[5];
        }
        const bits=new Uint32Array([123,0,0,456]);
        const out=new Float32Array(bits.buffer,4,2), p=new Float32Array([1,1]);
        const m=new Float64Array([0,-0,0,-0,0,0]);
        const mid=2**128-2**103, ulp=2**75;
        for(const x of [0,2**-150,3*2**-150,1+2**-24,mid-ulp,mid,mid+ulp,Infinity,NaN]){
            m[4]=x; m[5]=-x;
            project(out,p,m);
            console.log(bits[1],bits[2]);
        }
        const coefs=new Float32Array([2,3,4,5,6,7]);
        project(coefs.subarray(1,3),p,coefs);
        if(coefs[1]!==12 || coefs[2]!==24) throw "stale element";
        new Uint32Array(coefs.buffer)[3]=0xff800001;
        project(out,p,coefs);
        console.log(bits[1],bits[2]);
        if(bits[0]!==123 || bits[3]!==456) throw "view bounds";
        let seen=0;
        const lateRead={0:2,2:4,4:6,get 1(){seen++;throw out[0]}};
        try { project(out,p,lateRead) } catch(e) { if(e!==12) throw e }
        if(seen!==1 || out[0]!==12) throw "partial transform";

        // @ref LLP 0037.000#38 — the second run must reacquire both
        // owners even though it uses the same SSA operands as the first.
        function stages(dst,src,hook) {
            dst[0]=src[0]*2; dst[1]=src[1]*2; dst[2]=src[2]*2;
            hook(dst,src);
            dst[0]=src[0]*3; dst[1]=src[1]*3; dst[2]=src[2]*3;
        }
        const from=new Float32Array([1,2,3]), to=new Float32Array(3);
        let visits=0;
        stages(to,from,(d,s)=>{if(d[2]!==6)throw "prefix"; s[1]=7; visits++});
        if(to[0]!==3 || to[1]!==21 || to[2]!==9)throw "reload";
        try { stages(to,from,()=>{visits++; throw 45}) } catch(e){if(e!==45)throw e}
        if(to[1]!==14)throw "post-throw write";
        let moved;
        stages(to,from,d=>{visits++; moved=new Float32Array(d.buffer.transfer())});
        if(moved[0]!==2 || moved[1]!==14 || moved[2]!==6)throw "detached writer";
        const fresh=new Float32Array(3);
        stages(fresh,from,(d,s)=>{visits++; s.buffer.transfer()});
        if(visits!==4 || !Number.isNaN(fresh[0]) || !Number.isNaN(fresh[2]))
            throw "detached reader";
    "#,
    );
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let function_id = |name: &str| {
        (0..view.header.num_functions)
            .find(|&id| {
                let meta = view.function_meta(id).unwrap();
                view.string_to_rust(meta.name_str).as_deref() == Some(name)
            })
            .unwrap()
    };
    let (pc, last) = callback_site(&view, 2);
    // @ref LLP 0037.000#26 — both immediate and saved method forms.
    let mut feedback = format!("call 2 {last} 1 2\n");
    for id in [5, 6] {
        use ibex_bc::decode::{DecodedOp, decode_all};
        let m = view.function_meta(id).unwrap();
        let code = decode_all(view.function_code(&m).unwrap()).unwrap();
        let call = code
            .iter()
            .find(|i| {
                matches!(
                    i.op,
                    DecodedOp::CallThis2 { .. } | DecodedOp::CallProp2 { .. }
                )
            })
            .unwrap();
        let last = call.pc + call.len - 1;
        feedback.push_str(&format!("call {id} {last} 4 2\n"));
    }
    let profile = ibex_aot::parse_pgo_feedback(&feedback).unwrap();
    let stores = std::env::var("IBEX_AOT_ARM_STORE_CALLS").as_deref() == Ok("1")
        && std::env::var_os("IBEX_AOT_NO_ARM_PROFILE_CALLS").is_none()
        && ibex_ssa::BLOCK_PROFILES;
    let rt = std::env::var_os("IBEX_AOT_RT_LIB").unwrap();
    let dir = std::env::temp_dir().join(format!("ibex-field-{}", getrandom::u64().unwrap()));
    fs::create_dir(&dir).unwrap();
    let mode = std::env::var("IBEX_AOT_ARM_FIELD_CALLS").unwrap_or_default();
    let enabled = matches!(mode.as_str(), "1" | "run" | "resume")
        && std::env::var_os("IBEX_AOT_NO_ARM_PROFILE_CALLS").is_none()
        && ibex_ssa::BLOCK_PROFILES;
    let resume = enabled && mode == "resume";
    let build = |name: &str, selection: &str| {
        let manifest = ibex_aot::parse_selection_manifest(selection).unwrap();
        let format = ObjFormat::MachOAarch64;
        let (obj, report) = compile(
            &view,
            format,
            Some(&manifest),
            None,
            Some(&profile),
            None,
            |code, rows| {
                emit_standalone_object_with_regions(
                    format,
                    &bytes,
                    view.header.num_functions as usize,
                    code,
                    rows,
                )
            },
        )
        .unwrap();
        let kind = if matches!(mode.as_str(), "run" | "resume") {
            "profiled_field_run"
        } else {
            "profiled_field_call"
        };
        let caller = &report.functions[2];
        assert_eq!(
            caller
                .native_regions
                .iter()
                .any(|r| r.kind == kind && r.pc == pc as usize),
            enabled && name == "native"
        );
        assert_eq!(
            caller
                .native_regions
                .iter()
                .any(|r| r.kind == "profiled_field_resume" && r.pc == pc as usize),
            resume && name == "native"
        );
        for caller in &report.functions[5..=6] {
            assert_eq!(
                caller
                    .native_regions
                    .iter()
                    .any(|r| r.kind == "profiled_store_call"),
                stores && name == "native",
                "{}",
                caller.fn_id
            );
        }
        let path = dir.join(name);
        let object = path.with_extension("o");
        fs::write(&object, obj).unwrap();
        assert!(
            Command::new("clang")
                .arg(object)
                .arg(&rt)
                .args(["-Wl,-dead_strip", "-o"])
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        path
    };
    let interpreted = build("vm", r#"["absent"]"#);
    let native = build(
        "native",
        r#"["leaf","walk","direct","saved","assign","nearest","project","stages"]"#,
    );
    for stress in [false, true] {
        for step in [
            None,
            Some("1"),
            Some("2"),
            Some("3"),
            Some("4"),
            Some("5"),
            Some("16"),
            Some("17"),
            Some("18"),
            Some("4095"),
            Some("4096"),
            Some("4097"),
        ] {
            let run = |exe: &std::path::Path| {
                let mut cmd = Command::new(exe);
                cmd.args(["--print-fuel", "--no-lockdown"])
                    .env("IBEX_GC_STRESS", if stress { "1" } else { "0" });
                if let Some(fuel) = step {
                    cmd.args(["--step-fuel", fuel]);
                }
                let out = cmd.output().unwrap();
                let log = String::from_utf8(out.stderr).unwrap();
                assert!(out.status.success(), "{log}");
                // @ref LLP 0037.000#29 — exercise both pause phases. An
                // ordinary return through the VM is not itself a fast visit.
                let field = log
                    .lines()
                    .find_map(|s| s.strip_prefix("IBEX_AOT_FIELD_RUN "));
                if resume
                    && exe == native
                    && !stress
                    && matches!(step, Some("4095" | "4096" | "4097"))
                {
                    let row =
                        serde_json::from_str::<serde_json::Value>(field.expect("missing reentry"))
                            .unwrap();
                    assert!(row["visits"].as_u64().unwrap() > 5000, "{log}");
                } else if stress || !resume || exe != native || step == Some("1") {
                    assert!(field.is_none(), "{log}");
                }
                if exe == native && step.is_none() {
                    let census = |id: u32| {
                        log.lines()
                            .filter_map(|s| s.strip_prefix("IBEX_AOT_CENSUS "))
                            .map(|s| serde_json::from_str::<serde_json::Value>(s).unwrap())
                            .find(|row| row["fn_id"] == id)
                            .unwrap()
                    };
                    if !stress {
                        assert_eq!(census(function_id("project"))["completed"], 11, "{log}");
                        let stages = census(function_id("stages"));
                        assert_eq!(stages["entries"], 4, "{log}");
                        assert!(stages["completed"].as_u64().unwrap() >= 1, "{log}");
                    }
                    for (id, fast) in [(1, enabled), (4, stores)] {
                        let entries = census(id)["entries"].as_u64().unwrap();
                        assert_eq!(entries < 100, fast && !stress, "{log}");
                    }
                }
                let counts: Vec<_> = log
                    .lines()
                    .filter(|s| s.starts_with("pauses=") || s.starts_with("fuel_spent="))
                    .map(str::to_owned)
                    .collect();
                assert_eq!(counts.len(), 1 + usize::from(step.is_some()));
                (out.stdout, counts)
            };
            assert_eq!(
                run(&interpreted),
                run(&native),
                "step {step:?}, stress {stress}"
            );
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

// @ref LLP 0037.000#53 — exercise the emitted arm64 object against the same
// verified bytes with an empty table. Include a read of an earlier store.
#[test]
#[ignore = "requires clang and IBEX_AOT_RT_LIB for arm64 macOS"]
fn checked_runs_keep_live_pairs_and_do_not_repeat_writes() {
    let bytes = script(
        r#"
function add(a,b,c,d,e,f,g,h,i,j,k,l) {
  return a-b+c-d+e-f+g-h+i-j+k-l;
}
function read(f,t,p,i,j,k,l,m,n) {
  const a=t[i], b=t[j], c=t[k], d=t[l], e=t[m], g=t[n];
  return f(p[2*a],p[2*a+1],p[2*b],p[2*b+1],p[2*c],p[2*c+1],
           p[2*d],p[2*d+1],p[2*e],p[2*e+1],p[2*g],p[2*g+1])+a+b+c+d+e+g;
}
class Links {
  constructor(){ this.data=new Int32Array(12) }
  put(a,b){ this.data[a]=b; if(b!==-1)this.data[b]=a }
}
function link(m,arr,i,j,k,x,y,z) {
  m.put(i,x);
  m.put(j,arr[k]);
  m.put(y,z);
  return arr[j];
}
const t=new Uint32Array([3,1,2,0,5,4]), p=new Float64Array([1,2,3,4,5,6,7,8,9,10,11,12]);
const m=new Links(), a=m.data;
let total=0;
for(let i=0;i<80;i++) {
  a[4]=6;
  total+=read(add,t,p,0,1,2,3,4,5)+link(m,a,0,2,4,1,3,5);
}
if(total!==1200)throw 99;
if(link(m,a,0,2,0,7,3,-1)!==7 || a[7]!==2)throw 77;
t[5]=0xffffffff;
if(!Number.isNaN(read(add,t,p,0,1,2,3,4,5)))throw 33;
t[5]=4; p[7]=NaN;
if(!Number.isNaN(read(add,t,p,0,1,2,3,4,5)))throw 22;
let log=[];
const source={get 0(){m.put=(x,y)=>log.push(x,y);return 4}};
link(m,source,0,2,0,1,3,5);
if(log.join(',')!=='3,5'||a[2]!==4) throw 11;
print(total,log.join(','),Array.from(a).join(','));
"#,
    );
    compare_native(&bytes, r#"["read","link"]"#, "checked_store_call", 3);
}

// @ref LLP 0037.000#124 — a layout match never licenses a later value or getter.
#[test]
#[ignore = "requires clang and IBEX_AOT_RT_LIB on arm64 macOS. Set IBEX_AOT_ARM_RECORD_SCAN=1 for the fast path"]
fn record_scan_preserves_charges_and_restarts_only_the_failed_row() {
    let bytes = script(
        r#"
function reduce(rows,n) {
  let sum=0;
  for(let i=0;i<n;++i) {
    const r=rows[i];
    sum+=r.price*3+r.tax*5+r.qty*7;
  }
  return sum;
}
const rows=[];
for(let i=0;i<48;i++) {
  const price=i, tax=i+1, qty=i+2;
  rows.push((i&1) ? {price,tax,qty} : {qty,price,tax});
}
const out=[];
let effects=0;
for(let k=0;k<5;k++)out.push(reduce(rows,48));
rows[16].price=3.25;
rows[17].tax=-0;
rows[18]={tax:0.125,qty:8,price:11};
rows[20]=Object.freeze(rows[20]);
out.push(reduce(rows,48));
rows[19].qty={valueOf(){effects++;rows[20]=rows[7];return 9}};
out.push(reduce(rows,48));
if(effects!==1) throw 1;
Object.defineProperty(rows[15],"tax",{get(){effects++;throw 91}});
try{reduce(rows,48);throw 2}catch(e){if(e!==91)throw e}
if(effects!==2)throw 3;
rows[15]=new Proxy(rows[4],{get(o,k){effects++;return o[k]}});
out.push(reduce(rows,48));
if(effects!==6) throw 4;
delete rows[10];
try{reduce(rows,48);throw 5}catch(e){if(!(e instanceof TypeError))throw e}
if(effects!==6)throw 6;
print(out.join(","),effects);
"#,
    );
    let enabled = std::env::var("IBEX_AOT_ARM_RECORD_SCAN").as_deref() == Ok("1");
    compare_native(&bytes, r#"["reduce"]"#, "record_scan", usize::from(enabled));
}

fn compare_native(bytes: &[u8], selected: &str, kind: &str, count: usize) {
    let view = ibex_bc::verify_module_header(bytes).unwrap();
    let rt = std::env::var_os("IBEX_AOT_RT_LIB").unwrap();
    let dir = std::env::temp_dir().join(format!("ibex-checked-{}", getrandom::u64().unwrap()));
    fs::create_dir(&dir).unwrap();
    let build = |name: &str, selection: &str| {
        let manifest = ibex_aot::parse_selection_manifest(selection).unwrap();
        let format = ObjFormat::MachOAarch64;
        let (obj, report) = compile(
            &view,
            format,
            Some(&manifest),
            None,
            None,
            None,
            |code, rows| {
                emit_standalone_object_with_regions(
                    format,
                    bytes,
                    view.header.num_functions as usize,
                    code,
                    rows,
                )
            },
        )
        .unwrap();
        if name == "native" {
            assert_eq!(
                report
                    .functions
                    .iter()
                    .flat_map(|f| &f.native_regions)
                    .filter(|r| r.kind == kind)
                    .count(),
                count
            );
        }
        let path = dir.join(name);
        let object = path.with_extension("o");
        fs::write(&object, obj).unwrap();
        assert!(
            Command::new("clang")
                .arg(object)
                .arg(&rt)
                .args(["-Wl,-dead_strip", "-o"])
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        path
    };
    let vm = build("vm", "[]");
    let native = build("native", selected);
    for stress in [false, true] {
        for flags in [
            vec![],
            vec!["--step-fuel", "3"],
            vec!["--step-fuel", "17"],
            vec!["--step-fuel", "127"],
            vec!["--fuel", "23"],
        ] {
            let run = |path: &std::path::Path| {
                let output = Command::new(path)
                    .args(["--print-fuel", "--no-lockdown"])
                    .args(&flags)
                    .env("IBEX_GC_STRESS", if stress { "1" } else { "0" })
                    .output()
                    .unwrap();
                let log = String::from_utf8(output.stderr).unwrap();
                if flags.first() == Some(&"--fuel") {
                    assert!(
                        !output.status.success() && log.contains("budget exceeded"),
                        "{log}"
                    );
                } else {
                    assert!(
                        output.status.success() && !output.stdout.is_empty(),
                        "{log}"
                    );
                }
                (output.stdout, log)
            };
            assert_eq!(run(&vm), run(&native), "{flags:?} stress={stress}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}
