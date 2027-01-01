// Leave the only path to a result in the method currently being tested.
const report = x => console.log(JSON.stringify(x));
const proto = RegExp.prototype;
let n = 0;
function fresh() {
  const s = ("-" + ++n).repeat(8);
  return s.slice(1,-1);
}
function churn() {
  const a = [];
  for (let i=0;i<10;i++) a.push(["gone"+i,"discard"+i,{gone:i}]);
  return a.length;
}
function delayed(value) {
  return {toString(){churn(); return ("!!"+value+churn()).slice(2,-2)}};
}
const rx = new RegExp(fresh(), ["g","u","i"].join(""));
const holder = new Proxy(function(){}, {
  get(t,k) {
    if (k!=="prototype") return t[k];
    rx.compile("ab","y"); churn();
    return Object.assign(Object.create(proto), {stamp:fresh()});
  }
});
const saved = Reflect.construct(RegExp,[rx],holder);
const made = Reflect.construct(RegExp,[{
  [Symbol.match]:true,
  get source(){return delayed(fresh())},
  get flags(){churn();return delayed("dgy")}
}],holder);
churn(); report([saved.source,saved.flags,saved.stamp,made.source,made.flags,made.stamp]);
report(String(new RegExp(delayed(fresh()),delayed("gd"))));
report(String(rx.compile(delayed(fresh()), delayed("ims"))));
const slow = /x/;
for (const sym of ["match","replace","search","matchAll","split"]) {
  let log = [];
  const matcher = {
    get flags(){churn(); return "gu"}, global:true, unicode:true,
    lastIndex:0,
    get exec(){churn();return function(s){
      if (this.lastIndex++ > 1) return null;
      log.push(s);
      return {get 0(){churn();return delayed("abc")},get index(){churn();return 0},length:2,
              get 1(){churn();return delayed(fresh())},get groups(){churn();return {get a(){churn();return delayed(fresh())}}}};
    }},
    get constructor(){return {get [Symbol.species](){return function(_,flags){churn();log.push(flags);return matcher}}}}
  };
  const answer = proto[Symbol[sym]].call(matcher,delayed(fresh()),sym==="split"?12:delayed("$<a>$1$<a>"));
  report([sym,sym==="matchAll"?Array.from(answer,m=>String(m[1])):answer,log]);
}
const desc=Object.getOwnPropertyDescriptor(proto,Symbol.match);
let reads=0;
Object.defineProperty(proto,Symbol.match,{configurable:true,get(){reads++;churn();return desc.value}});
report([proto[Symbol.split].call(slow,"axx"),reads]);
Object.defineProperty(proto,Symbol.match,desc);
const next = Object.getPrototypeOf("".matchAll(/a/g)).next;
try {next.call(new TextDecoder())} catch(e) {report(e.name)}
let it;
const custom = {
  flags:"gu",lastIndex:0,
  constructor:{[Symbol.species]: class {
    get exec(){
      if(this.seen)return ()=>null;
      this.seen=fresh(); it.next(); churn();
      return function(s){churn();return {get 0(){churn();return ""},value:this.seen,input:s}}
    }
    get lastIndex(){churn();return this.i}
    set lastIndex(x){churn();this.i=x}
  }}
};
it = proto[Symbol.matchAll].call(custom, delayed("😀abcdefghi"));
report(it.next());report(it.next());
// Arguments can be temporaries at a compiled String.replace call site.
function callback(x) {
  return (all,a,b,i,s,g) => {churn();return [x,all,a,b,i,s,g.word].join("-")};
}
for (let k=0;k<5;k++) {
  report(("...abc."+fresh()+".abc...").slice(3,-3).replace(new RegExp("(?<word>a)(bc)","g"), callback(fresh())));
}
// Validation precedes the protocol lookup even if the pattern is a constant.
for (const key of ["match","search","matchAll"]) {
  const sym = Symbol[key], save = Object.getOwnPropertyDescriptor(proto,sym);
  let calls = 0;
  Object.defineProperty(proto,sym,{configurable:true,get(){
    calls++; churn(); return function(s){churn();return [s,this.source,this.flags]};
  }});
  try {report("abc"[key]("["))} catch(e){report([e.name,calls])}
  report(["abc"[key]("b"),calls]);
  Object.defineProperty(proto,sym,save);
}
