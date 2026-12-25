//! @ref LLP 0037.000#51 — eliminate worklist entries only up to the first effect.
use super::*;
use ibex_aot::analyze::{DecodedOp::*, analyze_function};

#[test]
fn projected_worklist_and_unobserved_strings() {
    let ibc = compile_js(
        r#"
const offset=Symbol("offset");
let events='';
const nonascii=/[^\x20-\x7F]/;
function width(t) {
    if (!t) return 0;
    if (!nonascii.test(t)) return t.length;
    let count = 0;
    function update() { count++; }
    update();
    return count;
}
function branch(node) { return Array.isArray(node); }
function fits(head,n,observe,fn) {
    if (n === 0) return false;
    const pending=[head];
    let text="";
    while (pending.length > 0) {
        const {mode,payload}=pending.pop();
        if (fn(payload)) {
            const start=payload[offset] ?? 0;
            for (let j = payload.length-1; j>=start; --j)
                pending.push({payload:payload[j], mode:mode});
        } else {
            if (payload === mode) return false;
            text += payload;
            n -= width(payload);
        }
    }
    if (observe) return text;
    return n>=0;
}
const lines=[['one','two'],'three'];
const head={mode:'skip',payload:lines};
let good=0;
for (let k=0;k<40;k++) if (fits(head,11,false,branch)) good++;
print(good,fits(head,10,false,branch),fits(head,99,true,branch));
// The first miss costs six ticks. The second traversal must abandon
// its private prefix when the later match runs update().
const long="z".repeat(200);
const sample={mode:'skip',payload:[long,"a"]};
for(let i=0;i<10;i++) if(!fits(sample,201,false,branch)) throw 2;
sample.payload[1]="♥";
print(fits(sample,201,false,branch),fits(sample,200,false,branch));
head.mode='two';
print(fits(head,99,false,branch));
head.mode='skip';
print(fits(head,11,false,t=>{ events+='b'; return Array.isArray(t); }));
const item={get mode(){ events+='m';return 'skip';},get payload(){events+='p';return lines;}};
print(fits(item,11,false,branch));
print(fits({mode:'skip',payload:['♥♥']},1,false,branch));
const prior=RegExp.prototype.exec;
RegExp.prototype.exec=function(){ events+='r';throw 33; };
try { fits(head,11,false,branch); } catch(e) {events+=e;}
RegExp.prototype.exec=prior;
Object.defineProperty(lines,offset,{get(){events+='s';throw 37;}});
try { fits(head,11,false,branch); } catch(e) {events+=e;}
print(events);
"#,
    );
    let (emit, root) = traversal_profile(&ibc, "fits", &["branch", "width"]);
    let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    assert!(
        code.contains(&format!("wl_run_{root}(vm"))
            && code.contains("second[n++]")
            && code.contains("WL_REQUIRE(wl_defer(")
    );
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(
        expected.0,
        "40 false onetwothree\ntrue false\nfalse\ntrue\ntrue\ntrue\nbbbbbmpr33s37"
    );
    let dir = TempDir::new("records");
    check_traversal(&ibc, &emit, &expected, dir.path());
}

// @ref LLP 0037.000#60 — reuse the first matching edge only within one pure traversal.
#[test]
fn worklist_strict_edges_preserve_case_order_and_live_captures() {
    let ibc = compile_js(
        r#"
const first=['tag'], keys=['x','a','b','c','d','e','f','tag','alt'];
function descend(x) { return Array.isArray(x); }
function score(root,branch) {
    const todo=[root];
    let n=0;
    while (todo.length > 0) {
        const x=todo.pop();
        if (branch(x)) {
            for (let j=x.length-1; j>=0; --j) todo.push(x[j]);
        } else {
            switch (x) {
                case first[0]: ++n; break;
                case keys[0]: case keys[1]: case keys[2]: case keys[3]:
                case keys[4]: case keys[5]: case keys[6]: break;
                case keys[7]: --n; break;
                case keys[8]: --n; --n; break;
                default: --n;
            }
        }
    }
    return n;
}
const sample=['tag','tag',['tag',['t','ag'].join('')],'x','alt','alt','unknown'];
let sum=0;
for (let i=0;i<32;i++) sum+=score(sample,descend);
first[0]='alt';
print(sum,score(sample,descend),score([42,'tag','alt',1n],descend));
let log='';
print(score(['alt','tag','tag'],x=>{
    if (x==='alt') { first[0]='tag'; log+='x'; }
    return Array.isArray(x);
}),log);
Object.defineProperty(keys,5,{get(){log+='g';throw 97;}});
print(score(['tag','tag'],descend),log);
try {score(['tag','tag','alt'],descend);} catch(e) {print(e,log);}
"#,
    );
    let (emit, root) = traversal_profile(&ibc, "score", &["descend"]);
    let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    assert!(code.contains(&format!("wl_run_{root}(vm")));
    assert!(code.contains("uint64_t wl_edges[16]"));
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "-32 -3 -2\n0 x\n2 x\n97 xg");
    let dir = TempDir::new("edges");
    let bin = check_traversal(&ibc, &emit, &expected, dir.path());
    let count = ibex_bc::verify_module_header(&ibc)
        .unwrap()
        .header
        .num_functions;
    let empty = dir.path().join("empty").with_extension(EXE_EXTENSION);
    ibex_aot::compile_aot_binary_with_emit(
        &ibc,
        &empty,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ..Default::default()
        },
        &ibex_aot::EmitOptions {
            compile_mask: Some(vec![false; count as usize]),
            ..Default::default()
        },
    )
    .unwrap();
    for limit in [17, 203, expected.1 - 1, expected.1 + 1] {
        let run = |path: &Path| {
            let out = Command::new(path)
                .args([
                    "--no-lockdown",
                    "--print-fuel",
                    "--fuel",
                    &limit.to_string(),
                ])
                .output()
                .unwrap();
            (out.status.code(), out.stdout, out.stderr)
        };
        assert_eq!(run(&bin), run(&empty), "fuel {limit}");
    }
}

// @ref LLP 0037.000#61 — one call site can alternate environments of the same guest function.
#[test]
fn worklist_bindings_follow_closure_identity_and_recover_before_getters() {
    let ibc = compile_js(
        r#"
function make(pair, initial) {
    let key=initial;
    function accept(value) {
        if (value===key) return pair[0];
        return pair[1];
    }
    function change(next) { key=next; }
    return {accept,change};
}
function walk(head) {
    const todo=[head];
    let hits=0;
    while (todo.length>0) {
        const row=todo.pop();
        const fn=row[0];
        if (fn(row[1])) ++hits;
        if (row[2]) todo.push(row[2]);
    }
    return hits;
}
const left=[true,false], right=[false,true];
const a=make(left,'a'), b=make(right,'a');
const tail=[b.accept,'a',[b.accept,'a',[a.accept,'a',null]]];
const head=[a.accept,'a',[a.accept,'a',tail]];
let sum=0;
for (let i=0;i<32;i++) sum+=walk(head);
b.change('b');
print(sum,walk(head));
a.change('b');
print(walk(head));
right[1]=false;
print(walk(head));
left[1]=true;
let reads=0;
Object.defineProperty(right,0,{get(){++reads;throw 87;}});
print(walk(head),reads);
b.change('a');
try {walk(head);} catch(e) {print(e,reads);}
"#,
    );
    let (emit, root) = traversal_profile(&ibc, "walk", &["accept"]);
    let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    assert!(code.contains(&format!("wl_run_{root}(vm")));
    assert!(code.contains("bindings[0] != fn"));
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "96 5\n2\n0\n3 0\n87 1");
    let dir = TempDir::new("bindings");
    check_traversal(&ibc, &emit, &expected, dir.path());
}

fn traversal_profile(ibc: &[u8], caller: &str, callees: &[&str]) -> (ibex_aot::EmitOptions, u32) {
    let view = ibex_bc::verify_module_header(ibc).unwrap();
    let id = |s: &str| {
        (0..view.header.num_functions)
            .find(|&i| {
                view.string_to_rust(view.function_meta(i).unwrap().name_str)
                    .as_deref()
                    == Some(s)
            })
            .unwrap()
    };
    let root = id(caller);
    let f = analyze_function(&view, root).unwrap();
    let mut fb = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(ibc),
        ..Default::default()
    };
    for (i, name) in f
        .insts
        .iter()
        .filter(|i| matches!(i.op, Call1 { .. }))
        .zip(callees)
    {
        fb.mono_calls
            .insert((root, (i.pc + i.len - 1) as u32), (id(name), 1000));
    }
    let emit = ibex_aot::EmitOptions {
        pgo_feedback: Some(Arc::new(fb)),
        ordinary: true,
        ..Default::default()
    };
    (emit, root)
}

fn check_traversal(
    ibc: &[u8],
    emit: &ibex_aot::EmitOptions,
    expected: &(String, u64),
    dir: &Path,
) -> PathBuf {
    let bin = dir.join("probe").with_extension(EXE_EXTENSION);
    ibex_aot::compile_aot_binary_with_emit(
        ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ubsan: true,
            ..Default::default()
        },
        emit,
    )
    .unwrap();
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), *expected);
    }
    // A grant boundary can split the specimen in the middle of a scan.
    for slice in [3, 61, 512] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(slice), false),
            run_step_fuel_interp(ibc, slice, false)
        );
    }
    bin
}

// @ref LLP 0037.000#68 — commit a prefix, take a real effect, then re-enter.
#[test]
fn worklist_resumes_with_the_original_array_and_live_predicate() {
    let ibc = compile_js(
        r#"
function app() {
  const events=[], skip={}, stop={}, mark={};
  function observer(node) {
    if (node.kind===mark) { events.push(4); node.next=tail; }
  }
  function walk(head,visit) {
    const pending=[head];
    for (;pending.length>0;) {
      const node=pending.pop();
      if (node===skip) continue;
      if (node===stop) return;
      visit(node);
      if(node.both){ pending.push(node.right); pending.push(node.left); continue; }
      if(node.left){ pending.push(node.left); continue; }
      if (node.next) pending.push(node.next);
    }
  }
  const tail={kind:0,id:9,both:false,left:null,next:stop};
  let tree={kind:mark,id:4,both:false,left:null,next:skip};
  for (let i=0;i<12;i++) tree={kind:0,id:i,both:false,left:null,next:tree};
  walk(tree,observer);
  walk(tree,observer);
  let gets=0;
  const upset={get kind(){gets++;throw 'once';}};
  // Pending siblings survive several capacity changes before the throw.
  let fork={kind:0,next:upset};
  for(let i=0;i<20;i++)fork={kind:0,both:true,right:tree,left:fork};
  try { walk(fork,observer); } catch (e) {events.push(e);}
  walk(tree,observer);
  const old=Array.prototype.push;
  let calls=0;
  Array.prototype.push=function(v){calls++;return old.call(this,v);};
  walk(tree,observer);
  Array.prototype.push=old;
  print(events.join(','),gets,calls);
}
app();
"#,
    );
    let (opts, _) = traversal_profile(&ibc, "walk", &["observer"]);
    let code = ibex_aot::emit_c_module_with_options(&ibc, &opts).unwrap();
    assert!(code.contains("*used=fuel-remain") || code.contains("*used=saved.spent"));
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "4,4,once,4,4 1 15");
    let dir = TempDir::new("resume");
    check_traversal(&ibc, &opts, &expected, dir.path());
}

// @ref LLP 0037.000#70 — no cached result crosses an observing getter or a new invocation.
#[test]
fn repeated_inputs_preserve_effects_and_original_call_charges() {
    let ibc = compile_js(
        r#"
function app() {
    const tags=new Set(["compact","wide"]);
    function classify(o){
        if (typeof o === "string") return "str";
        if (Array.isArray(o)) return "array";
        if (!o) return;
        const {type}=o;
        if (tags.has(type)) return type;
    }
    function fold(items) {
        let n=0;
        for(let i=0;i<items.length;++i) n+=classify(items[i]).length;
        return n;
    }
    const o={type:"compact"};
    let steps=0;
    const probe={get type(){steps++;o.type="wide";return "wide";}};
    const items=[];
    for (let i=0;i<50;++i) items.push(o,[],"t");
    print(fold(items));
    items[55]=probe;
    print(fold(items),steps);
    items[56]=o;
    print(fold(items),steps);
    const old=Set.prototype.has;
    Set.prototype.has=function(){throw "custom";};
    try{fold(items);}catch(e){print(e);}
    Set.prototype.has=old;
    print(fold(items),steps);
}
app();
"#,
    );
    let (mut opts, _) = traversal_profile(&ibc, "fold", &["classify"]);
    let first = ibex_aot::emit_c_module_with_options(&ibc, &opts).unwrap();
    let fallback = "!_hit && ibex_aot_compact_get_by_id";
    assert!(!first.contains(fallback));
    let fb = Arc::get_mut(opts.pgo_feedback.as_mut().unwrap()).unwrap();
    let child = fb.mono_calls.values().next().unwrap().0;
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let leaf = analyze_function(&view, child).unwrap();
    for inst in &leaf.insts {
        if let GetById { ic, .. } = inst.op {
            fb.ic_kinds
                .insert((child, ic), ibex_aot::IcFeedbackKind::PolyOwnInline);
        }
    }
    let code = ibex_aot::emit_c_module_with_options(&ibc, &opts).unwrap();
    assert!(code.contains(fallback));
    assert!(code.contains("ticks && (uint32_t)entry==sv"));
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "750\n656 1\n600 2\ncustom\n600 3");
    let dir = TempDir::new("reduce");
    check_traversal(&ibc, &opts, &expected, dir.path());
}

// @ref LLP 0037.000#70 — a capture change invalidates every previous projection.
#[test]
fn repeated_numeric_results_recover_before_coercion() {
    let ibc = compile_js(
        r#"
function app(){
    let amount=2, calls=0;
    function measure(item){ if (Array.isArray(item)) return amount; return item.n; }
    function add(items){
        let sum=0;
        for (let i=0;i<items.length;i++) sum+=measure(items[i]);
        return sum;
    }
    const x=[], obj={n:5};
    const update={get n(){amount=3; calls++; return 9;}};
    const all=[x,x,x,obj,x,x,x,update,x,x,x,obj,x,x,x];
    print(add(all),calls);
    print(add(all),calls);
    const asText={get n(){calls++;return "s";}};
    print(add([x,x,obj,x,x,asText,x,x]),calls);
    const extra=[{n:1},{a:0,n:2},{b:0,n:3},{c:0,n:4},{d:0,n:5},{e:0,n:6}];
    print(add(extra),add(extra),calls);
}
app();
"#,
    );
    let (opts, _) = traversal_profile(&ibc, "add", &["measure"]);
    let code = ibex_aot::emit_c_module_with_options(&ibc, &opts).unwrap();
    assert!(code.contains("ticks && (uint32_t)entry==sv"));
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "49 1\n55 2\n17s33 3\n21 21 3");
    let dir = TempDir::new("numeric");
    check_traversal(&ibc, &opts, &expected, dir.path());
}

// @ref LLP 0037.000#105 — reuse only decisions proved independent of argument contents.
#[test]
fn classify_and_visit_follow_the_live_first_case() {
    let ibc = compile_js(
        r#"
const keys=["branch","leaf","b","c","d","e","f","g","h"];
let sensitive=false, log="";
function kind(x) {
    if(typeof x==="string")return "leaf";
    if(Array.isArray(x))return "branch";
    return x.kind;
}
function visit(x) { return accept(x); }
function accept(x) {
    if(sensitive && x==="drop")return false;
    if(x.skip)return false;
}
function scan(head, enter) {
    const stack=[head];
    let n=0;
    while(stack.length>0) {
        const x=stack.pop();
        const type=kind(x);
        if(!type)throw new Error("empty");
        if(enter?.(x)!==false) {
            switch(type) {
            case keys[0]:
                for(let j=x.length-1;j>=0;--j)stack.push(x[j]);
                break;
            case keys[1]: ++n;break;
            case keys[2]: case keys[3]: case keys[4]: case keys[5]:
            case keys[6]: case keys[7]: case keys[8]: --n; break;
            default: --n;
            }
        }
    }
    return n;
}
const tree=["a","drop",["x","y"],[],[["b"]]];
let total=0;
for(let i=0;i<32;i++)total+=scan(tree,visit);
sensitive=true;
print(total,scan(tree,visit));
sensitive=false;
const skip=["x","y"];skip.skip=true;
print(scan([tree,skip],visit),scan(tree,null));
print(scan(tree,x=>{log+="c"; if(x==="drop")return false;}),log.length);
keys[2]="leaf";
print(scan(tree,visit));
keys[1]="branch";
print(scan(tree,visit));
const bad=[,];
Object.defineProperty(bad,0,{get(){log+="x";throw 41;}});
try {scan(bad,visit);}catch(e){print(e,log.length);}
Object.defineProperty(Array.prototype,"skip",{get(){log+="g";throw 43;}});
try {scan(tree,visit);}catch(e){print(e,log.length);}
"#,
    );
    let (mut emit, root) = traversal_profile(&ibc, "scan", &["kind", "visit"]);
    let (nested, _) = traversal_profile(&ibc, "visit", &["accept"]);
    Arc::make_mut(emit.pgo_feedback.as_mut().unwrap())
        .mono_calls
        .extend(nested.pgo_feedback.unwrap().mono_calls.clone());
    let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    assert!(code.contains(&format!("wl_run_{root}(vm")));
    assert!(code.contains("WlDecision choices[WL_CLASSES]"));
    assert!(code.contains("WL_REQUIRE(size<*left"));
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "160 4\n5 5\n4 10\n5\n-5\n41 11\n43 12");
    let dir = TempDir::new("classify");
    check_traversal(&ibc, &emit, &expected, dir.path());
    assert_traversal_hits(&ibc, &code, dir.path());
}

fn assert_traversal_hits(ibc: &[u8], code: &str, dir: &Path) {
    let trace = code
        .replace(
            "*left-=hit->ticks;",
            "fputs(\"choice\\n\",stderr);*left-=hit->ticks;",
        )
        .replace("uint32_t n=saved.n;", r#"uint32_t n=saved.n;
            if (n-saved.low==2 && pending[n-1]!=saved.saved[0] && pending[n-2]!=saved.saved[1]) fputs("undo pair\n",stderr);"#)
        .replace("*left-=size;", "fputs(\"bulk\\n\",stderr);*left-=size;");
    let bin = dir.join("trace").with_extension(EXE_EXTENSION);
    ibex_aot::link_c_with_runtime(
        &format!("#include <stdio.h>\n{trace}"),
        ibex_aot::fnv1a64(ibc),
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
    assert!(
        run.status.success()
            && events.matches("choice").count() >= 50
            && events.matches("bulk").count() >= 30
            && (!code.contains("journal->saved") || events.contains("undo pair")),
        "{events}"
    );
}

// @ref LLP 0037.000#170 — isolate decisions and reverse reads at a callback.
#[test]
fn worklist_segmented_classes() {
    if !matches!(
        std::env::var("IBEX_AOT_IBEX4_TRAVERSAL").as_deref(),
        Ok("decide" | "delay")
    ) {
        for (mode, values) in [("decide", ""), ("delay", ""), ("delay", "check")] {
            let run = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "records::worklist_segmented_classes",
                    "--nocapture",
                ])
                .env("IBEX_AOT_IBEX4_TRAVERSAL", mode)
                .env("IBEX_AOT_IBEX4_LOOP_VALUES", values)
                .env("IBEX_AOT_IBEX4", "restart")
                .output()
                .unwrap();
            assert!(
                run.status.success() && String::from_utf8_lossy(&run.stdout).contains("1 passed"),
                "{:?}",
                run
            );
        }
        return;
    }
    let source = SEGMENTED;
    check_segmented_walk(source, false);
    // Keep the same visits, but make enough distinct captures for LLP
    // 0007.014 to place them beside their uses in the loop.
    let mut keys = String::new();
    let mut cases = String::new();
    for i in 0..24 {
        keys.push_str(&format!("const k{i}=['case{i}'];"));
        cases.push_str(&format!("case k{i}[0]:"));
    }
    let wide = source
        .replace("const events=[];", &format!("const events=[];{keys}"))
        .replace("case keys[7]:", &format!("case keys[7]:{cases}"));
    check_segmented_walk(&wide, true);
}

fn check_segmented_walk(source: &str, short_captures: bool) {
    let ibc = compile_js(source);
    let (mut emit, root) = traversal_profile(&ibc, "scan", &["kind", "visit"]);
    // Make both regions eligible on the wide closure.
    if short_captures {
        let profile = Arc::get_mut(emit.pgo_feedback.as_mut().unwrap()).unwrap();
        for (_, count) in profile.mono_calls.values_mut() {
            *count = 25_000;
        }
    }
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let f = analyze_function(&view, root).unwrap();
    assert_eq!(matches!(f.insts[0].op, NewArray { .. }), short_captures);
    let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    if short_captures && std::env::var("IBEX_AOT_IBEX4").as_deref() == Ok("restart") {
        let walk = code.find(&format!("wl_run_{root}(vm, fp,")).unwrap();
        let path = code.find(&format!("_loop_path_{root}(vm,fp,"));
        // @ref LLP 0037.000#242 — a visitor already attempted this
        // header. The stack policy leaves the next iteration to the caller.
        if matches!(
            std::env::var("IBEX_AOT_IBEX4_LOOP_VALUES").as_deref(),
            Ok("stack" | "reuse" | "check")
        ) {
            assert_eq!(path, None);
        } else {
            assert!(walk < path.unwrap());
        }
    }
    assert!(code.contains("*used=fuel-remain") || code.contains("*used=saved.spent"));
    assert!(code.contains("WlDecision choices[WL_CLASSES]"));
    assert!(code.contains("WL_REQUIRE(size<*left"));
    if std::env::var("IBEX_AOT_IBEX4_TRAVERSAL").as_deref() == Ok("delay") {
        assert!(code.contains("journal->saved"));
    }
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "undo,42,change,changed,get,41");
    let dir = TempDir::new("segments");
    check_traversal(&ibc, &emit, &expected, dir.path());
    assert_traversal_hits(&ibc, &code, dir.path());
}

const SEGMENTED: &str = r#"
function app(){
    const keys=["branch","leaf","b","c","d","e","f","g","h"];
    const events=[];
    function kind(x){
        if(typeof x==="string")return "leaf";
        if(Array.isArray(x))return "branch";
        return x.kind;
    }
    function visit(x){
        if(x.mark){events.push("change");keys[1]="reset";return false;}
    }
    function scan(head,enter){
        const stack=[head];
        for(;stack.length>0;){
            const x=stack.pop();
            const type=kind(x);
            if(!type)throw new Error("empty");
            if(enter?.(x)!==false){
                switch(type){
                case keys[0]:
                    for(let j=x.length-1;j>=0;--j)stack.push(x[j]);
                    break;
                case keys[1]:break;
                case keys[2]:case keys[3]:case keys[4]:case keys[5]:
                case keys[6]:case keys[7]:stack.push(x.child);break;
                case keys[8]: {
                    const prior=stack.pop();
                    stack.push(x.left,x.right);
                    if(prior.fail)throw 42;
                    break;
                }
                default:throw "changed";
                }
            }
        }
    }
    const tree=[["x","y"],["a","b"],["c","d"]];
    for(let i=0;i<32;i++)scan(tree,visit);
    const pair={kind:"h",left:"left",right:"right",mark:false};
    for(let i=0;i<10;i++)scan([tree,[pair,{fail:false}]],visit);
    const stop={get fail(){events.push("undo");return true;}};
    try{scan([tree,[pair,stop]],visit);}catch(e){events.push(e);}
    try{scan([tree,{kind:"b",mark:"change"},"after"],visit);}catch(e){events.push(e);}
    keys[1]="leaf";
    const bad=["tail",,"ok"];
    Object.defineProperty(bad,1,{get(){events.push("get");throw 41;}});
    try{scan([tree,bad],visit);}catch(e){events.push(e);}
    scan(tree,visit);
    print(events.join(","));
}
app();
"#;

// @ref LLP 0037.000#232 — choose several bodies offline. Call a new
// closure absent from that list after the first stack has run.
#[test]
fn static_visitors() {
    if std::env::var("IBEX_AOT_IBEX4_REACH").as_deref() != Ok("traversals") {
        let run = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "records::static_visitors", "--nocapture"])
            .env("IBEX_AOT_IBEX4_TRAVERSAL", "delay")
            .env("IBEX_AOT_IBEX4_LOOP_VALUES", "check")
            .env("IBEX_AOT_IBEX4_REACH", "traversals")
            .env("IBEX_AOT_IBEX4", "change")
            .output()
            .unwrap();
        assert!(
            run.status.success() && String::from_utf8_lossy(&run.stdout).contains("1 passed"),
            "{:?}",
            run
        );
        return;
    }
    let source = SEGMENTED.replace(
        "print(events.join",
        r#"
        function other(x) { return x.skip }
        for(let j=0;j<3;j++)scan(tree,other);
        const alt={get skip(){events.push("changed");throw 98},kind:"leaf"};
        try{scan([tree,alt],other)}catch(e){events.push(e)}
        const hidden={};
        Object.defineProperty(hidden,"callback",{value:function(x){events.push("new");throw 19}});
        try{scan(tree,hidden.callback)}catch(e){events.push(e)}
        print(events.join"#,
    );
    let ibc = compile_js(&source);
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let id = |name: &str| {
        (0..view.header.num_functions)
            .find(|&i| {
                view.string_to_rust(view.function_meta(i).unwrap().name_str)
                    .as_deref()
                    == Some(name)
            })
            .unwrap()
    };
    let emit = ibex_aot::EmitOptions::default();
    let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    assert!(code.contains(&format!("wl_run_{}(vm, fp,", id("scan"))));
    for name in ["visit", "other"] {
        assert!(
            code.lines().any(|line| line.contains("wl_closure(vm,")
                && line.contains(&format!(", {}u, ibex_aot_fn_{}", id(name), id(name)))),
            "{name}"
        );
    }
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(
        expected.0,
        "undo,42,change,changed,get,41,changed,98,new,19"
    );
    let dir = TempDir::new("static-visitors");
    check_traversal(&ibc, &emit, &expected, dir.path());
    assert_traversal_hits(&ibc, &code, dir.path());
}

// @ref LLP 0037.000#112 — a repeated getter must also repeat its charge.
#[test]
fn nested_falsy_path_rechecks_accessors_and_search() {
    check_falsy(true);
}

#[cfg(feature = "linked-regions")]
#[test]
fn untrained_predicates() {
    let policy = [
        ("IBEX_AOT_IBEX4", "change"),
        ("IBEX_AOT_IBEX4_REACH", "loops"),
        ("IBEX_AOT_IBEX4_PREDICATES", "static"),
        ("IBEX_AOT_DESCENT", "1"),
    ];
    if policy
        .iter()
        .any(|&(key, value)| std::env::var(key).as_deref() != Ok(value))
    {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "records::untrained_predicates", "--nocapture"])
            .envs(policy)
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    check_falsy(false);
    #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
    check_descent(false);
}

fn check_falsy(trained: bool) {
    let ibc = compile_js(
        r#"
class Path {
  constructor(x){ this.node=x; this.stack=[{kind:"bar"},[],x]; }
  get parent(){ return this.getNode(1); }
  get grandparent(){ return this.getNode(2); }
  getNode(i=0) { const j=this.#find(i); return j===-1 ? null : this.stack[j]; }
  #find(i){
    const {stack}=this;
    for(let pos=stack.length-1; pos>=0; pos-=2)
      if(!Array.isArray(stack[pos]) && --i<0) return pos;
    return -1;
  }
}
const hot=new Set(["bar"]);
function flagged(node,extra){ if(extra)return true; return hot.has(node?.kind); }
function hasTags(items){ return Array.isArray(items) && items.length>0; }
function hasOverride(node){ return node?.force || hasTags(node?.tags,false); }
function both(path){
   const {node,parent}=path;
   const again=path.parent;
   if(!flagged(node)||!flagged(again)) return false;
   return true;
}
const first=[hasOverride];
function test(path){const check=first[0];return check(path.node)||both(path);}
let events="";
const x={force:false,kind:"other"};
const path=new Path(x);
let total=0;
for(let i=0;i<50;++i) if(!test(path,42)) total++;
hot.add("other");
print(total,test(path));
hot.delete("other");
x.tags=["maybe"];
print(test(path));
delete x.tags;
first[0]=[x=>{events+="m";return true}].pop();
print(test(path),events);
first[0]=hasOverride;
const old=Array.isArray;
Array.isArray=x=>{events+="a";throw 41};
try{test(path)}catch(e){print(e,events)}
Array.isArray=old;
Object.defineProperty(x,"tags",{get(){events+="t";return undefined;}});
let reads=0;
Object.defineProperty(path,"parent",{get(){events+="p";if(++reads===2)throw 53;return x;}});
try{test(path)}catch(e){print(e,events)}
"#,
    );
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let names: Vec<_> = (0..view.header.num_functions)
        .map(|i| {
            view.string_to_rust(view.function_meta(i).unwrap().name_str)
                .unwrap_or_default()
        })
        .collect();
    let id = |name: &str| {
        names
            .iter()
            .position(|s| s == name)
            .unwrap_or_else(|| panic!("no {name} in {names:?}")) as u32
    };
    let mut profile = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    for (name, targets) in [
        ("test", vec!["hasOverride", "both"]),
        ("both", vec!["flagged", "flagged"]),
        ("hasOverride", vec!["hasTags"]),
        ("get parent", vec!["getNode"]),
        ("getNode", vec!["#find"]),
    ] {
        let f = analyze_function(&view, id(name)).unwrap();
        for (ins, callee) in f
            .insts
            .iter()
            .filter(|i| {
                matches!(
                    i.op,
                    Call1 { .. } | Call2 { .. } | CallThis1 { .. } | CallProp1 { .. }
                )
            })
            .zip(targets)
        {
            profile
                .mono_calls
                .insert((f.fn_id, (ins.pc + ins.len - 1) as u32), (id(callee), 4000));
        }
    }
    let emit = ibex_aot::EmitOptions {
        pgo_feedback: trained.then(|| Arc::new(profile)),
        ordinary: true,
        ..Default::default()
    };
    let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    let root = id("test");
    assert!(code.contains(&format!("spent=predicate_{root}")));
    assert!(code.contains(&format!("static inline int rank_{root}")));
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "50 true\ntrue\ntrue m\n41 ma\n53 matpp");
    let dir = TempDir::new("predicate");
    check_traversal(&ibc, &emit, &expected, dir.path());
    let trace = code
        .replace(
            "return fuel-left;",
            "fputs(\"hit\\n\",stderr);return fuel-left;",
        )
        .replace(
            "*left=vm->fuel_budget_left;",
            "fputs(\"rank\\n\",stderr);*left=vm->fuel_budget_left;",
        );
    let bin = dir
        .path()
        .join("probe-with-counts")
        .with_extension(EXE_EXTENSION);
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
    assert!(
        run.status.success()
            && events.matches("hit").count() > 30
            && events.matches("rank").count() > 30,
        "{events}"
    );
}

// @ref LLP 0037.000#116 — a rejected subtree replays the original callback once.
#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
#[test]
fn nested_descents() {
    // Enable the prototype only in this process, without mutating the
    // process-wide environment shared by other tests.
    if std::env::var("IBEX_AOT_DESCENT").as_deref() != Ok("1") {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "records::nested_descents", "--nocapture"])
            .env("IBEX_AOT_DESCENT", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    check_descent(true);
}

#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
fn check_descent(trained: bool) {
    let ibc = compile_js(
        r#"
function demo() {
 "use strict";
 function read(i){return this[i<0?this.length+i:i]}
 const candidates=[read];
 function choose(){if(Array.isArray(this)||typeof this==="string")return candidates[0];}
 const bind=(key,select)=>(flag,value,...args)=>flag|1&&value==null?undefined:(select.call(value)??value[key]).apply(value,args);
 let relative=bind("at",choose);
 class Cursor {
    constructor(start){this.path=[start]}
    get here(){return relative(0,this.path,-1)}
    get parent(){return this.lookup(1)}
    get ancestor(){return this.lookup(2)}
    lookup(n=0){const index=this.#locate(n);return index===-1?null:this.path[index]}
    #locate(n){const {path}=this;for(let i=path.length-1;i>=0;i-=2)if(!Array.isArray(path[i])&&--n<0)return i;return -1;}
    descend(cb,...names){
      const {path}=this,{length}=path;let value=relative(0,path,-1);
      for(const name of names){value=value?.[name];path.push(name,value)}
      try {return cb(this)}finally{path.length=length}
    }
    group(cb,...names){
      const {path}=this,{length}=path;let value=relative(0,path,-1);
      for(const name of names){value=value[name];path.push(name,value)}
      try{for(let j=0;j<value.length;++j){path.push(j,value[j]);cb(this,j,value);path.length-=2}}
      finally{path.length=length}
    }
 }
 const labels={pair:["a","b"],leaf:[],bag:["rows"],special:[]};
 let field="label",members=labels;
 function alternative(item){let t=item[field],out=members[t];if(!Array.isArray(out))throw 83;return out}
 function attributes(item){let t=item[field],out=members[t];if(!Array.isArray(out))throw 84;return out}
 const classifyNode=[alternative,attributes].pop();
 const info=[null];
 function keys(x){return classifyNode(x,info[0])}
 const denied=new Set(["stop"]);
 function flagged(x){return denied.has(x?.label)}
 const testFlag=[flagged];
 function both(path){
   const {here,parent}=path;
   if(!flagged(here)||!flagged(parent))return false;
   return true;
 }
 function hasTags(items){return Array.isArray(items)&&items.length>0;}
 const arr=[hasTags];
 function hasOverride(node){return node?.force||hasTags(node?.tags);}
 const first=[hasOverride], second=[both];
 function skip(path){const check=first[0],end=second[0];return check(path.here)||end(path);}
 let log="";
 const target=function terminal(path){const {here}=path;if(here.label!=="special"||!Boolean(here))return;log+="s";return 13;};
 const policy={observe:false};
 const handler={apply(t,recv,args){if(policy.observe)log+="o";return Reflect.apply(t,recv,args);}};
 const task=[new Proxy(target,handler)];
 const calls=[[skip].pop()],fields=[[keys].pop()];
 const leaves=[{label:"leaf"},{label:"leaf"},{label:"leaf"}];
 const root={label:"pair",a:{label:"bag",rows:leaves},b:{label:"leaf"}};
 const path=new Cursor(root);
 let recur=[];
 function visit(){
   const {here:node}=path;
   const ignore=calls[0];if(node===null||typeof node!=="object"||ignore?.(path))return;
   const list=fields[0];for(let key of list(node)){
     Array.isArray(node[key])?path.group(recur[0],key):path.descend(recur[0],key);
   }
   const action=task[0], answer=action(path,policy);if(answer)log+=answer;
 }
 recur[0]=visit;
 for(let k=0;k<42;++k)visit();
 calls[0]=[()=>{log+="p";throw 42}].pop();
 try{visit()}catch(e){log+=e}
 calls[0]=[skip].pop();
 fields[0]=[()=>{log+="q";throw 43}].pop();
 try{visit()}catch(e){log+=e}
 fields[0]=[keys].pop();
 visit();
 // Array.prototype has array semantics even when stored as an object.
 // It can masquerade as an ordinary leaf, both directly and inside a group.
 Array.prototype.label="leaf";
 const prev=root.b;root.b=Array.prototype;visit();root.b=prev;
 const before=leaves[0];leaves[0]=Array.prototype;visit();leaves[0]=before;
 delete Array.prototype.label;
 policy.observe=true;visit();policy.observe=false;
 leaves[1].label="special";visit();leaves[1].label="leaf";
 const orig=handler.apply;
 handler.apply=function(){log+="x";throw 51;};
 try{visit()}catch(e){log+=e}
 handler.apply=orig;
 // A truthy replacement must invoke the guest continuation for each node.
 const prior=task[0]; task[0]=new Proxy(()=>true,handler);
 visit(); task[0]=prior;
 const applyIntrinsic=Reflect.apply;
 Reflect.apply=function(){log+="r";throw 52;};
 try{visit()}catch(e){log+=e}
 Reflect.apply=applyIntrinsic;
 const classify=Array.isArray;
 Array.isArray=function(){log+="a";throw 57;};
 try{visit()}catch(e){log+=e}
 Array.isArray=classify;
 // A late observable call below the virtual depth limit cannot disappear.
 const right=root.b;
 let deep={label:"special"};
 for(let j=0;j<19;++j)deep={label:"pair",a:right,b:deep};
 root.b=deep;visit();root.b=right;
 const original=Cursor.prototype.descend;
 Cursor.prototype.descend=[function(){log+="d";throw 64}].pop();
 try{visit()}catch(e){log+=e}
 Cursor.prototype.descend=original;
 // A prototype method can be rebound without changing the path shape.
 const oldGroup=Cursor.prototype.group;
 Cursor.prototype.group=[function(){log+="c";throw 61;}].pop();
 try{visit()}catch(e){log+=e}
 Cursor.prototype.group=oldGroup;
 // Replacing the array leaves its owner's shape intact.
 const oldPath=path.path;
 path.path=[root]; Object.defineProperty(path.path,"length",{writable:false});
 try{visit()}catch(e){log+="w"+e.name}
 path.path=oldPath;
 // A named key can alias an indexed property or length through inheritance.
 const oldNames=labels.leaf;
 labels.leaf=["length"];
 Object.defineProperty(leaves[0],"length",{get(){log+="k";throw 39;}});
 try{visit()}catch(e){log+=e}
 labels.leaf=oldNames;
 visit();
 Object.defineProperty(leaves[1],"force",{get(){log+="g";throw 82}});
 try{visit()}catch(e){log+=e}
 print(log,path.path.length); relative=null;field=null;members=null;
}
demo();
"#,
    );
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let names: Vec<_> = (0..view.header.num_functions)
        .map(|i| {
            view.string_to_rust(view.function_meta(i).unwrap().name_str)
                .unwrap_or_default()
        })
        .collect();
    let id = |name: &str| {
        names
            .iter()
            .position(|s| s == name)
            .unwrap_or_else(|| panic!("no {name} in {names:?}")) as u32
    };
    let mut profile = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    for (name, targets) in [
        ("skip", vec!["hasOverride", "both"]),
        ("both", vec!["flagged", "flagged"]),
        ("hasOverride", vec!["hasTags"]),
        ("get parent", vec!["lookup"]),
        ("lookup", vec!["#locate"]),
        ("keys", vec!["attributes"]),
        ("visit", vec!["skip", "keys", "NO", "group", "descend"]),
    ] {
        let f = analyze_function(&view, id(name)).unwrap();
        for (ins, callee) in f
            .insts
            .iter()
            .filter(|i| {
                matches!(
                    i.op,
                    Call1 { .. }
                        | Call2 { .. }
                        | CallThis1 { .. }
                        | CallThis2 { .. }
                        | CallProp1 { .. }
                )
            })
            .zip(targets)
        {
            if callee == "NO" {
                continue;
            }
            profile
                .mono_calls
                .insert((f.fn_id, (ins.pc + ins.len - 1) as u32), (id(callee), 4000));
        }
    }
    let emit = ibex_aot::EmitOptions {
        pgo_feedback: trained.then(|| Arc::new(profile)),
        ordinary: true,
        ..Default::default()
    };
    let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();

    assert!(code.contains(&format!("if(no_effect_{}(vm,fp))", id("visit"))));
    if !trained {
        assert!(code.contains("||tr_walk_cl(vm,read,"));
    }
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(
        expected.0,
        "p42q43oooooos13x51truetruetruetruetruetruer52a57s13d64c61wTypeErrork39g82 1"
    );
    let dir = TempDir::new("predicate");
    check_traversal(&ibc, &emit, &expected, dir.path());
    let trace = code
        .replace(
            "vm->fuel_budget_left=fuel-cost;",
            "fputs(\"hit\\n\",stderr);vm->fuel_budget_left=fuel-cost;",
        )
        .replace(
            "*left=vm->fuel_budget_left;",
            "fputs(\"rank\\n\",stderr);*left=vm->fuel_budget_left;",
        );
    let bin = dir
        .path()
        .join("probe-with-counts")
        .with_extension(EXE_EXTENSION);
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
    assert!(
        run.status.success()
            && events.matches("hit").count() > 30
            && events.matches("rank").count() > 30,
        "{events}"
    );
}
