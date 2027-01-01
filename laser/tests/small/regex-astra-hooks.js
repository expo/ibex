// No long-lived reference to the texts, captures or arrays returned by hooks.
const out = value => console.log(JSON.stringify(value));
let serial = 0;
function noise() {
  const trash = [];
  for (let i=0;i<7;i++) trash.push({i, value:"<garbage-" + serial++ + ">"});
}
function input() {
  return {toString(){noise(); return ("--abcabcabcabc#"+(serial%2)+"--").slice(2,-2)}};
}
const proto=RegExp.prototype, method = s=>proto[Symbol[s]];
const mimic = {
  [Symbol.match]:true,
  get source(){noise();return {toString(){noise();return "a"+"bc"}}},
  get flags(){noise();return {toString(){noise();return "gi"}}}
};
out(String(new RegExp(mimic)));
let r = new RegExp("xxxxxx"); r.compile(input(),{toString(){noise();return "i"}});
out(r.source);
out(String(r.compile(/abc/dg)));
try {r.compile(/abc/,"i")}catch(e){out(e.message)}
out(proto.toString.call({get source(){return input()},get flags(){noise();return "dm"}}));
for(const op of ["exec","test","match","replace"]) {
  const q = /a/g;
  if(op==="match")q.compile("a","");
  q.lastIndex = {valueOf(){noise();q.compile("(b)","g");return 0}};
  const answer = op==="exec" || op==="test" ? q[op](input()) : method(op).call(q,input(),"!");
  out([op,answer,q.lastIndex]);
}
// Node 24 uses the older global/unicode getters for @@replace. Supply
// both forms of the same observable flags (test262 requires flags).
const fake = () => ({
  get global(){noise();return true},unicode:true,
  get flags(){noise();return "gu"},
  get exec(){noise();return function(s) {
    noise(); if(this.lastIndex > 2)return null;
    const i = this.lastIndex;
    return {get 0(){noise(); return {toString(){noise();return ""}}},index:i};
  }}
});
out(method("match").call(fake(),input()));
out(method("replace").call(fake(), input(), {toString(){noise();return "[$&]"+serial}}));
const searcher = {
 get lastIndex(){noise();return {valueOf(){return 2},x:"saved"+serial}},
 set lastIndex(v){noise();if(v)out(v.x)},
 exec(s){noise();return {get index(){noise();return "ok"+s}}}
};
out(method("search").call(searcher,input()));
const pair = {
 get flags(){noise();return "g"},
 get lastIndex(){noise();return {valueOf(){noise();return 0}}},
 get constructor(){return {get [Symbol.species](){
   return class {
     constructor(_,fl){this.fl=fl;noise()}
     set lastIndex(v){noise();this.pos=v}
     get lastIndex(){noise();return this.pos}
     exec(s){
       noise(); if(this.pos>=3)return null;
       const from=this.pos;
       if(this.fl.includes("y"))this.pos++;
       return {get 0(){noise();return ""},get length(){noise();return 2},get 1(){noise();return s+from},index:from};
     }
   };
 }}}
};
out(Array.from(method("matchAll").call(pair,input()),a=>a[1]));
out(method("split").call(pair,input(),{valueOf(){noise();return 8}}));
let iter;
const nested = {flags:"g",lastIndex:0,constructor:{[Symbol.species]:class {
  constructor(){this.first=true}
  exec(s){ if(!this.first)return null;this.first=false;iter.next();noise();return {0:"",index:2,token:s} }
}}};
iter = method("matchAll").call(nested,input()); out(iter.next()); out(iter.next());
const special = () => ({
 get global(){noise();return true},unicode:false,
 get flags(){noise();return "g"},
 exec(s){
   noise(); if(this.lastIndex>=3)return null;
   const i=this.lastIndex++;
   return {
     get index(){noise();return i},get length(){noise();return 3},
     get 0(){return {toString(){noise();return ("match"+serial).slice(-1)}}},
     get 1(){noise();return input()}, get 2(){noise();return "capture"+serial},
     get groups(){noise();return {get a(){noise();return input()},get b(){noise();return input()}}}
   };
 }
});
out(method("replace").call(special(),input(),{toString(){noise();return "$2-$1$$<$<a>>$<b>$&"+serial}}));
out(method("replace").call(special(),input(),function(m,a,b,i,s,g){noise();return {toString(){noise();return [m,a,b,i,s,g.a].join("/")}}}));
let current=new RegExp("(?<x>a)(b)c","g");
out(method("replace").call(current,input(),function(m,a,b,i,s,g){
  current.compile("other","y");
  for(let n=0;n<20;n++) new RegExp("z"+(n+i),"g").test(s);
  noise(); return g.x+b+i;
}));
out([current.source,current.lastIndex]);
let sticky=/b/y; sticky.lastIndex=1;
out("abc".replace(sticky,()=>{out(sticky.lastIndex);sticky.lastIndex=77;return "X"}));out(sticky.lastIndex);
let base=/a/; const desc=Object.getOwnPropertyDescriptor(RegExp,Symbol.species);
Object.defineProperty(RegExp,Symbol.species,{value:class extends RegExp {exec(s){noise();return null}},configurable:true});
out("aaba".split(base));
Object.defineProperty(RegExp,Symbol.species,desc);
out("aaba".split(base));

function failure(action) {
  try {action()} catch (e) {out([e.name,e.message])}
}
for (const k of ["source","flags","global","dotAll","hasIndices","ignoreCase","multiline","sticky","unicode","unicodeSets"]) {
  failure(()=>Object.getOwnPropertyDescriptor(proto,k).get.call(null));
}
for (const k of ["match","matchAll","search","split","replace"]) failure(()=>method(k).call(null,""));
failure(()=>proto.test.call({exec(){return 1}},""));
failure(()=>proto.toString.call(null));
failure(()=>RegExp.escape(42));
failure(()=>Object.getPrototypeOf("".matchAll(/x/g)).next.call(null));
