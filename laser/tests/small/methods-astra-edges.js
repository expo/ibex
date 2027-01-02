"use strict";
// The objects returned by these traps are deliberately not reachable from the arguments.
let trace="";
function churn() { return Array.from({length:8}, (_,i)=>({v:i}))[5].v }
const key={toString(){return "long temporary key "+churn()}};
const proto=new Proxy({},{
  getOwnPropertyDescriptor(t,k){churn();trace+="d";return undefined},
  getPrototypeOf(){churn();trace+="p";return new Proxy({},{
    getOwnPropertyDescriptor(t,k){churn();trace+="D";return {configurable:true,get(){return k.length}}}
  })}
});
console.log(Object.prototype.__lookupGetter__.call(proto,key)(),trace);
const text={toString(){churn();return "1"}};
console.log(Object.getOwnPropertyDescriptor("xyz",text).value,Object.hasOwn("xyz",text));
console.log(Object.assign("abc",{get prop(){return {v:churn()}}}).prop.v);
Object.prototype.__defineSetter__.call(9,key,function(){});
console.log(Object.prototype.isPrototypeOf.call(7,new Proxy({}, {getPrototypeOf(){churn();return null}})));

trace="";
const bag=new Proxy({},{
  ownKeys(){return ["b","a"]},
  getOwnPropertyDescriptor(){churn();return {enumerable:true,configurable:true}},
  get(t,k){churn();trace+="get"+k;return {get value(){return {k}},get enumerable(){churn();return true},get writable(){churn();return true}}}
});
const handle=new Proxy({},{
  defineProperty(t,k,d){churn();trace+="define"+k;return Reflect.defineProperty(t,k,d)}
});
Object.defineProperties(handle,bag);
console.log(trace,handle.b.k,handle.a.k);
const partial={};
try {Object.defineProperties(partial,{a:{value:1},b:{get:"bad"}})}catch(e){console.log(e.name,Object.hasOwn(partial,"a"))}

const nt=new Proxy(function(){},{get(t,k){if(k==="prototype")return {secret:churn()+1};return t[k]}});
const e=Reflect.construct(Error,[{toString(){churn();return "converted"}},{get cause(){return {x:churn()}}}],nt);
console.log(e.secret,e.message,e.cause.x);
const captured={get name(){return "Long name "+churn()},get message(){return "message "+churn()}};
Error.captureStackTrace(captured);
console.log(captured.stack.split("\n")[0]);
for(const C of [Error,RangeError,EvalError,URIError,ReferenceError,TypeError,SyntaxError]){
  const x=new C("hello",{cause:3});
  console.log(x.stack.split("\n")[0],x.cause,Object.keys(x).length);
}
for(const f of [Symbol.prototype.valueOf,Symbol.prototype.toString,Object.getOwnPropertyDescriptor(Symbol.prototype,"description").get,Symbol.prototype[Symbol.toPrimitive],Error.prototype.toString,Object.prototype.toLocaleString]){
  try {f.call(null)}catch(e){console.log(e.name,e.message)}
}
try{Object.prototype.toLocaleString.call({toString:false})}catch(e){console.log(e.message)}
const out={get [Symbol.toStringTag](){return ("𝟙 "+churn()+" and a long name!").slice(0,-1)}};
console.log(Object.prototype.toString.call(out));
const fn=new Proxy(function(){},{get(){throw 9}});
console.log(Function.prototype.toString.call(fn));
