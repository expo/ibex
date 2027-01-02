"use strict";
function Test(a,b,c) {
  if (new.target) {this.v=[a,b,c,new.target===Test].join();return}
  return [this.x,a,b,c].join();
}
const first=Test.bind({x:"first"},10);
const second=first.bind({x:"last"},20);
console.log(second(30),new second(31).v,second.length,second.name);
Object.defineProperty(first,Symbol.hasInstance,{value(v){return v.z===42}});
console.log({z:42} instanceof second,{} instanceof second);
const named=first.bind(null);
Object.defineProperty(first,"name",{value:"Ω𝟙"});
console.log(named.name,first.bind(null).name,Object.getOwnPropertyDescriptor(first,"name").enumerable);
const third=second.bind(null);
delete third.length;
third.a=1;third.b=2;third.c=3;third.d=4;third.e=5;
console.log(third.name);
Object.defineProperty(third,"name",{get(){return "new name"}});
console.log(third.name,third.bind(null).name);
const names=["", "long　name with unit", 42, undefined];
for(const len of [4.9,-1,-0,NaN,Infinity,-Infinity,"abc",null]) {
  const f=()=>1;
  Object.defineProperty(f,"length",{value:len});
  const g=f.bind(null,1,2);
  console.log(g.length, Object.is(g.length,-0));
}
let g=Test;
for(let i=0;i<256;i++)g=g.bind({x:i});
console.log(g.name.length,g(1,2,3),new g(4,5,6).v);
const args=new Array(100000).fill(5);
args[99999]=17;
function take(){return arguments.length+":"+arguments[0]+":"+arguments[99999]}
console.log(take.apply(null,args),Reflect.apply(take,null,args));
try {take.apply(null,{length:9007199254740991})}catch(e){console.log(e.name)}
let log="";
const obj={get 0(){log+="0";return {v:"temporary"}},get 1(){log+="1";for(let i=0;i<15;i++)Object({a:i});return "ok"},length:2};
console.log((function(a,b){return a.v+b}).apply(null,obj),log);
const throwing={length:2,get 0(){return {}},get 1(){throw 11}};
for(let i=0;i<10;i++)try{Reflect.construct(Test,throwing)}catch(e){log+=e}
console.log(log,take.apply(null,[7]));
for(const name of names) {
  const s=Symbol(name);
  console.log(s.description,String(s),Object(s).valueOf()===s,Symbol.keyFor(s));
}
const y=Symbol.for("a long enough key to be a view".slice(2,25));
console.log(Symbol.keyFor(y),Symbol.for(Symbol.keyFor(y))===y);
