use super::*;

#[test]
fn affine_array_loops_preserve_aliases_bailouts_and_fuel() {
    let ibc = compile_js(r#"
function make(size) {
  var width = size;
  function pair(x, y, i, j, s) {
    for (var k = 1; k <= width; ++k)
      s = x[i] = (s + x[++i] + y[++j]) * 0.5;
    return [s,i,j,k];
  }
  width = width + 1;
  return pair;
}
function shift(x, y, i, j, n, s) {
  while (--n >= 0) {
    s = (s + x[i++]) & 255;
    y[j++] = s;
  }
  return [s,i,j,n];
}
function swap(x, y, i, j, n) {
  for (var k = 0; k < n; k++) {
    x[i++] = y[j];
    y[j++] = k;
  }
  return [i,j,k];
}
function adjust(x, y, i, j, n) {
  for (var k = 0; k < n; k++) {
    x[i] -= y[++j];
    y[i] += x[j];
    ++i;
  }
  return [i,j,k];
}
var a = new Array(48), b = [], c = new Array(48);
for (var i=0; i<48; i++) { a[i] = i + 0.25; b.push(i); c[i] = i; }
var f = make(19);
print(f(a, a, 0, 3, 1), a[19]);
print(adjust(a, a, -0, 0, 24), a[0], a[23]);
var calls = "";
var key = {
  toString: function() { calls += "s"; return "0"; },
  valueOf: function() { calls += "v"; return 0; }
};
print(adjust(a, a, key, 0, 3), calls, a[0]);
try { adjust(null, a, key, 0, 2); } catch (e) { print(e.name, calls); }
print(shift(b, b, 0, 1, 25, 2), b[24]);
delete c[10]; c[12] = "7";
print(shift(c, b, 0, 1, 25, 4), b[24]);
print(shift(b, c, 0, 1, 25, 4), c[10], c[12]);
print(f(b, a, 40, 4, 1), b.length);
print(f(a, a, 0.25, 0, 2), a[0.25]);
print(shift(b, a, 0, 0, 0, 3), shift(b, a, 0, 0, 1.5, 3));
print(swap(b, b, 1, 0, 24), b[24]);
print(swap(b, new Uint16Array(20), 0, 0, 19), b[18]);
Object.freeze(b);
try { adjust(a, b, 0, 0, 10); } catch (e) { print(e.name, a[0]); }
try { swap(b, a, 0, 0, 10); } catch (e) { print(e.name, a[0]); }
var holes = new Array(40);
for (var k=0; k<40; k++) if (k !== 7) holes[k] = k;
print(7 in holes, holes[39]);
var values = new Array(48);
for (var k=0; k<48; k++) values[k] = k === 4 ? -0 : k === 5 ? NaN : k;
print(1 / values[4], values[5], values[47]);
values[8] = "changed";
print(1 / values[4], values[8], values[47]);
"#);
    let report = ibex_aot::analyze_module_report(&ibc).unwrap();
    for name in ["pair", "shift", "swap", "adjust"] {
        assert!(report.functions.iter().any(|f| f.name == name
            && f.counted_loops.iter().any(|lp| lp.kind == "affine_array")), "{name}");
    }
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("affine");
    let bin = dir.path().join("loops");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
    }).unwrap();
    for step in [None, Some("1"), Some("64"), Some("89")] {
        let mut cmd = Command::new(&bin);
        if let Some(step) = step {
            cmd.args(["--step-fuel", step]);
        }
        let out = cmd.arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        assert_eq!(parse_fuel_from_stderr(&err).0, fuel);
    }
    let out = Command::new(&bin).env("IBEX_GC_STRESS", "1").output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
}

#[test]
fn indexed_methods_resume_before_the_first_unhandled_element() {
    let source = r#"
function Bag(xs) { this.items = xs; }
Bag.prototype.count = function() { return this.items.length; };
Bag.prototype.at = function(i) { return this.items[i]; };
function Plan(xs) { this.bag = new Bag(xs); }
Plan.prototype.count = function() { return this.bag.count(); };
Plan.prototype.at = function(i) { return this.bag.at(i); };
Plan.prototype.run = function() {
  for (var i = 0; i < this.count(); i++) {
    var c = this.at(i);
    c.apply();
  }
};
function Item(a, b) { this.a = a; this.b = b; }
Item.prototype.src = function() { return this.a; };
Item.prototype.dest = function() { return this.b; };
Item.prototype.apply = function() { this.dest().x = this.src().x; };
function Add(a) { this.a = a; }
Add.prototype.apply = function() { this.a.x = this.a.x + 1; };
var xs = [], a = {x: 4}, b = {x: 0};
for (var i = 0; i < 40; ++i) {
  xs.push(new Add(a));
  xs.push(new Item(a, b));
}
var repeated = [];
for (var j = 0; j < 42; ++j) repeated.push(new Add(a));
var grow = new Plan(repeated);
grow.run(); grow.run(); print(a.x);
repeated[6].apply = function() { a.x += 50; };
grow.run(); print(a.x);
var p = new Plan(xs);
p.run(); p.run(); print(a.x, b.x);
var old = Item.prototype.src;
var alt = {x: 123};
Item.prototype.src = function() { return alt; };
p.run(); print(a.x, b.x);
Item.prototype.src = old;
xs[33] = {apply: function() {
  p.bag.items = [this];
  print("switch", a.x, b.x);
}};
p.run(); print(a.x, b.x);
p.bag.items = xs;
delete xs[33];
try { p.run(); } catch (e) { print(e.name, a.x, b.x); }
xs[33] = new Item(a,b);
Object.defineProperty(xs[33], "apply", {get: function() {
  print("getter", a.x, b.x);
  return function() { p.at = function() { return new Add(b); }; };
}});
p.run(); print(a.x, b.x);
var Mode = {forward: 1};
function Transfer(a, b, mode) { this.a = a; this.b = b; this.mode = mode; }
Transfer.prototype.target = function() { return this.mode === Mode.forward ? this.b : this.a; };
Transfer.prototype.source = function() { return this.mode === Mode.forward ? this.a : this.b; };
Transfer.prototype.move = function() { this.target().x = this.source().x; };
Plan.prototype.copy = function() {
  for (var i = 0; i < this.count(); i++) {
    var c = this.at(i);
    c.move();
  }
};
var links = [], nodes = [];
for (var j = 0; j <= 64; ++j) nodes.push({x: j + 0.25});
for (var j = 0; j < 64; ++j)
  links.push(j % 2 ? new Transfer(nodes[j+1], nodes[j], 0) : new Transfer(nodes[j], nodes[j+1], 1));
var copier = new Plan(links);
copier.copy(); nodes[0].x = -0; copier.copy(); print(1 / nodes[64].x);
nodes[0].x = {tag: "shared"}; copier.copy(); print(nodes[0].x === nodes[64].x);
var original = Transfer.prototype.source;
Transfer.prototype.source = function() { return alt; };
copier.copy(); print(nodes[64].x);
Transfer.prototype.source = original;
Object.defineProperty(nodes[18], "x", {set: function(v) { print("once", v); Mode.forward = 0; },
  get: function() { return 7; }});
nodes[0].x = 5; copier.copy(); print(nodes[17].x, nodes[64].x);
"#;
    let ibc = compile_js(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("indexed collection methods"));
    assert!(code.contains("inline method wrapper"));
    assert!(code.contains("copy through field accessors"));
    let alias = source.replace("dest().x", "dest().items").replace("this.a.x =", "this.a.items =").replace("target().x", "target().items")
        .replace("a.x += 50", "a.items += 50");
    assert!(!ibex_aot::emit_c_module(&compile_js(&alias)).unwrap().contains("indexed collection methods"));
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("indexed_methods");
    let bin = dir.path().join("methods");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
    }).unwrap();
    for step in [None, Some("1"), Some("83"), Some("163")] {
        let mut cmd = Command::new(&bin);
        if let Some(step) = step {
            cmd.args(["--step-fuel", step]);
        }
        let out = cmd.arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        assert_eq!(parse_fuel_from_stderr(&err).0, fuel);
    }
    let out = Command::new(&bin).env("IBEX_GC_STRESS", "1").output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
}

#[test]
fn integer_array_chunks_preserve_carry_and_restart_in_order() {
    let source = r#"
function mix(a, b, i, j, carry, n, factor) {
  while (--n >= 0) {
    var lo = a[i] & 255;
    var hi = a[i++] >> 8;
    var t = lo * factor + hi + b[j] + carry;
    carry = t >> 12;
    b[j++] = t & 4095;
  }
  return carry;
}
function sample(value, factor, same) {
  var a = [], b = [];
  for (var k = 0; k < 48; k++) { a.push(12345 + k); b.push(850 - k); }
  if (same) b = a;
  a[15] = value;
  var result = mix(a,b,0,1,6,36,factor);
  print(result,b[1],b[15],b[16],b[17],b[36]);
}
sample(268435455,13,false);
sample(268435456,13,false);
sample(-0,13,false);
sample(-1,13,false);
sample(123.5,13,false);
sample(NaN,13,false);
sample(Infinity,13,false);
sample(7,400000,false);
sample(9,21,true);
sample(8,0.5,true);
sample(9,17,false);
var src = [], dst = [], bad = [];
for (var k = 0; k < 40; ++k) { src.push(256*k); dst.push(0); bad.push(k); }
bad[18] = undefined;
print(mix(src,dst,0,1,7,0,5), mix(src,dst,0,1,7,-1,5));
print(mix(src,dst,0,1,7,39,5), dst[1], dst[19], dst[39]);
print(mix(bad,dst,0,1,7,39,5), dst[1], dst[19], dst[39]);
var keep = mix;
mix = function(a,b,i,j,c,n,k) { return k + c; };
sample(9,17,false);
mix = keep;
"#;
    let ibc = compile_js(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("bounded integer arithmetic"));
    assert!(code.contains("ibex_aot_word_call_"));
    assert!(code.contains(")) _called = 1;"));
    let unsafe_range = source.replace("lo * factor", "a[i] * a[i]");
    assert!(!ibex_aot::emit_c_module(&compile_js(&unsafe_range)).unwrap().contains("bounded integer arithmetic"));
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("integer_chunks");
    let bin = dir.path().join("mix");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
    }).unwrap();
    for step in [None, Some("1"), Some("19"), Some("117")] {
        let mut cmd = Command::new(&bin);
        if let Some(step) = step {
            cmd.args(["--step-fuel", step]);
        }
        let out = cmd.arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        assert_eq!(parse_fuel_from_stderr(&err).0, fuel);
    }
    let out = Command::new(&bin).env("IBEX_GC_STRESS", "1").output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
}

#[test]
fn split_product_joins_only_matching_high_and_low_parts() {
    let source = r#"
function accumulate(a, b, i, j, carry, n, factor) {
  while (--n >= 0) {
    var lo = a[i] & 4095;
    var hi = a[i++] >>> 12;
    var t = lo * factor + b[j] + carry;
    carry = hi * factor + (t >> 12);
    b[j++] = t & 4095;
  }
  return carry;
}
function sample(x, same) {
  var a = [], b = [];
  for (var k = 0; k < 40; ++k) { a.push(268435455 - k); b.push(1000 + k); }
  if (same) b = a;
  a[15] = x;
  print(accumulate(a,b,0,1,1073741823,39,8191));
  for (var m = 1; m < 40; ++m) print(b[m]);
}
sample(268435455,false);
sample(0,true);
sample(-1,false);
sample(1.5,false);
sample(268435456,false);
sample(-0,false);
sample(NaN,false);
sample(Infinity,false);
for (var offset = -4; offset <= 4; ++offset) {
  var shared = [];
  for (var j = 0; j < 48; ++j) shared.push(2057 * j + 37);
  print(accumulate(shared,shared,4,4+offset,17,36,13));
  for (var m = 0; m < 48; ++m) print(shared[m]);
}
"#;
    let ibc = compile_js(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("uint64_t _joined ="));
    assert!(code.contains("vcvtq_u64_f64"));
    for mismatch in ["t >> 11", "hi >> 12"] {
        let changed = compile_js(&source.replace("t >> 12", mismatch));
        let code = ibex_aot::emit_c_module(&changed).unwrap();
        assert!(code.contains("bounded integer arithmetic"));
        assert!(!code.contains("uint64_t _joined ="));
    }
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("split_product");
    let bin = dir.path().join("accumulate");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
    }).unwrap();
    for step in [None, Some("1"), Some("23"), Some("119")] {
        let mut cmd = Command::new(&bin);
        if let Some(step) = step {
            cmd.args(["--step-fuel", step]);
        }
        let out = cmd.arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        assert_eq!(parse_fuel_from_stderr(&err).0, fuel);
    }
}

#[test]
fn batched_calls_resume_after_a_committed_store() {
    let source = r#"
var radix = 1024;
function mix(a, b, i, j, carry, n, factor) {
  while (--n >= 0) {
    var t = (a[i++] & 255) * factor + b[j] + carry;
    carry = t >> 10;
    b[j++] = t & 1023;
  }
  return carry;
}
function combine(cfg,a,b) {
  for (var i = 0; i < cfg.n; ++i) {
    var j = i + cfg.offset;
    b[j] += cfg.mix(a,b,0,i,0,cfg.width,cfg.scale);
    while (b[j] >= radix) { b[j] -= radix; b[++j]++; }
  }
  return i;
}
var config = {n:12,offset:8,mix:mix,width:8,scale:255};
function sample(cfg, same) {
  var a=[], b=[];
  for(var i=0;i<32;++i) { a.push(255-i); b.push(i%3==0 ? 1023 : 600); }
  if (same) a=b;
  print(combine(cfg,a,b));
  for (var k=0;k<32;++k) print(b[k]);
}
sample(config,false);
sample(config,false);
sample(config,true);
config.width = 0;
sample(config,false);
config.width = 8;
config.mix = function(a,b,i,j,c,n,f) { b[j]++; return f; };
sample(config,false);
var reads = 0;
sample({n:12,offset:8,mix:mix,width:8,get scale(){reads++;return reads;}},false);
print(reads);
"#;
    let ibc = compile_js(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("batched word calls"));
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("batch_calls");
    let bin = dir.path().join("batch");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
    }).unwrap();
    for step in [None, Some("1"), Some("11"), Some("37"), Some("191")] {
        let mut cmd = Command::new(&bin);
        if let Some(step) = step {
            cmd.args(["--step-fuel", step]);
        }
        let out = cmd.env("IBEX_GC_STRESS","1").arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        assert_eq!(parse_fuel_from_stderr(&err).0, fuel);
    }
}

#[test]
fn dead_regexp_calls_preserve_effects_and_resume_on_miss() {
    let source = r#"
function scan(re, a) {
    for (var i = 0; i < 2048; ++i) re.exec(a[i]);
    print(re.lastIndex);
    for (var i = 0; i < 2048; ++i) a[i].replace(re, 'x');
    print(re.lastIndex);
    for (var i = 0; i < 2048; ++i) a[i].split(re);
    for (var i = 0; i < 2048; ++i) a[i].match(re);
    print(re.lastIndex);
    var key = 'exec';
    re[key]('aba');
    re[key]('aba');
    re[key]('aba');
    print(re[key]('aba') === null, re.lastIndex);
}
var a = [], re = /a/g, seen = 0;
for (var j = 0; j < 2048; j++) a[j] = j % 3 ? 'aba' : 'ba';
scan(re, a);
scan(re, a);
Object.defineProperty(a, 1024, {get:function(){ seen++; return 'a'; }});
scan(re, a);
print(seen);
Object.defineProperty(re, "exec", {value:function(){seen++; return null;}});
scan(re, a);
print(seen);
"#;
    let ibc = compile_js(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("cached regexp stream"));
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("regexp_effects");
    let bin = dir.path().join("scan");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
    }).unwrap();
    for step in [None, Some("997"), Some("8192"), Some("16384"), Some("20000"), Some("65536")] {
        let args = step.map(|n| vec!["--step-fuel", n]).unwrap_or_default();
        let out = Command::new(&bin).args(&args).arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        let (spent, pauses) = parse_fuel_from_stderr(&err);
        if args.is_empty() {
            assert_eq!(spent, fuel);
        } else {
            // Stepped native dispatch can charge extra fuel on resume.
            // These calls bypass effect replay for every bounded slice.
            assert!(pauses.unwrap() > 0);
        }
    }
}


#[test]
fn guarded_table_scans_and_packed_products() {
    let source = r#"
var alphabet="abcdefghi", decode=[];
for (var i=0;i<9;i++) decode[97+i]=i;
function letter(n){return alphabet.charAt(n);}
function read(s,i){var x=decode[s.charCodeAt(i)];return x==null?-1:x;}
function pack(s,out) {
 var a=out.values, i=s.length, count=0;
 while (--i>=0) {
   var x=read(s,i);
   if(x<0) x=0;
   a[out.size++]=x;
   count+=x;
 }
 return count;
}
function show(a,n) {
 var s="";
 while(n>=0){
    var digit=a[n]; --n;
    s+=letter(digit);
 }
 return s;
}
function move(a,b,from,box){
 for(var i=from;i<box.n;++i)b[i-from]=a[i];
 return i;
}
function mix(i,f,other,j,carry,n){
 var a=this.values,b=other.values;
 var lo=f&16383,hi=f>>14;
 while(--n>=0){
    var x=a[i]&16383,y=a[i++]>>14;
    var mid=hi*x+y*lo;
    var t=lo*x+((mid&16383)<<14)+b[j]+carry;
    carry=(t>>28)+(mid>>14)+hi*y;
    b[j++]=t&268435455;
 }
 return carry;
}
function product(o,result) {
 var a=o.values,b=result.values;
 for(var i=0;i<o.size;++i) {
    b[i+o.width]=o.mix(0,a[i],result,i,0,o.width);
 }
 return i;
}
function run(s,alias) {
 var o={values:[],size:0,width:4,mix:mix};
 print(pack(s,o));
 print(show(o.values,o.size-1));
 var result={values:[1,2,3,4,0,0,0,0,0,0,0,0,0,0,0,0]};
 if(alias) o.values=result.values;
 print(product(o,result));
 print(move(result.values,result.values,2,{n:14}));
 print(result.values.join(","));
}
run("beehive",false);
run("abcdefghi",false);
run("faded",true);
run("bad!",false);
letter=function alternateLetter(d){return d+".";};
read=function alternateRead(s,i){return i%5;};
run("changed",false);
var mask=255;
var mask=255;
function Box(a){ this.items=a; this.n=a.length; this.s=0; }
Box.prototype.trim=function(){
 var a=this.items;
 var last=this.s&mask;
 while(this.n>0 && a[this.n-1]==last) --this.n;
};
Box.prototype.compare=function(other){
 var a=this.items,b=other.items;
 var i=this.n;
 var d=i-other.n;
 if(d!=0)return d;
 while(--i>=0) if((d=a[i]-b[i])!=0)return d;
 return 0;
};
function check(a,b){
 a.trim(); b.trim(); a.trim(); b.trim(); a.trim(); b.trim(); a.trim(); b.trim(); print(a.n,b.n,a.compare(b));
}
for(var pass=0;pass<12;pass++) {
 check(new Box([1,2,0,0]),new Box([1,3,0]));
 check(new Box([0,0,0]),new Box([]));
 check(new Box([1,2,3]),new Box([2,2,3]));
 check(new Box([1,2,"0"]),new Box([0,2]));
}
var obj=new Box([1,0]);
obj.trim=function(){this.n=3;};
check(obj,new Box([1,2,3]));
 "#;
    let ibc = compile_js(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    for marker in [
        "integer table scan",
        "alphabet append scan",
        "forward dense copy",
        "packed word transaction",
        "trim sentinel suffix",
        "speculative method reader",
    ] {
        assert!(code.contains(marker), "missing {marker}");
    }
    let (expected, fuel) = run_interpreted(&ibc);
    // Under forced GC both engines take slow constructor dispatch.
    // Compare fuel against the interpreter in the same execution mode.
    let (stressed, stress_fuel) = interpret_with_gc(&ibc, true);
    assert_eq!(expected, stressed);
    let dir = TempDir::new("table_scans");
    let bin = dir.path().join("pack");
    compile_aot_binary(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    for step in [None, Some("1"), Some("31"), Some("193"), Some("gc")] {
        let mut cmd = Command::new(&bin);
        match step {
            Some("gc") => {
                cmd.env("IBEX_GC_STRESS", "1");
            }
            Some(n) => {
                cmd.args(["--step-fuel", n]);
            }
            None => {}
        }
        let out = cmd.arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        let expected_fuel = if step == Some("gc") { stress_fuel } else { fuel };
        assert_eq!(parse_fuel_from_stderr(&err).0, expected_fuel);
    }
}
