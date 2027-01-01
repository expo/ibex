function noisy(){return Array.from({length:12},(_,i)=>({a:i}))[4].a}
const defs = {
  get a(){noisy();return {get value(){return {x:17}},get writable(){return !!noisy()}}},
  get b(){noisy();return {get get(){let x=noisy();return ()=>x+2},get set(){noisy()}}},
  get c(){noisy();return {get set(){return function(v){this.d=v}}}},
  get d(){noisy();return {writable:true,value:0}}
};
const o=Object.create(null,defs);
o.c=7;console.log(o.a.x,o.b,o.d);
const ds=Object.getOwnPropertyDescriptors(new Proxy({},{
  ownKeys(){return ["first","second"]},
  getOwnPropertyDescriptor(t,k){noisy();return {configurable:true, value:{n:k.length}}}
}));
console.log(ds.first.value.n,ds.second.value.n);
const fresh = {toString(){return "temporary-"+noisy()}};
const next=Object.defineProperty({},fresh,{get value(){noisy();return {z:99}}});
console.log(next["temporary-4"].z);
const items={
  [Symbol.iterator](){let i=0;return {next(){noisy(); const j=i++;return {done:j===3,value:{get 0(){return {toString(){return "name"+j+noisy()}}},get 1(){noisy();return {value:j}}}}}}}
};
console.log(JSON.stringify(Object.fromEntries(items)));
console.log(JSON.stringify(Object.groupBy(items,(_,i)=>({toString(){noisy();return "group"+i}}))));
let closed=0;
const broken={ [Symbol.iterator](){return {next(){return {value:[{toString(){throw 11}},5]}},return(){closed++;throw 42}}}};
for(const fn of [()=>Object.fromEntries(broken),()=>Object.groupBy(broken,()=>{throw 12}),()=>Object.groupBy(broken,()=>({toString(){throw 13}}))]) {
  try{fn()}catch(e){console.log(e,closed)}
}
const messages={get name(){return {toString(){return "Long error name "+noisy()}}},get message(){noisy();return "☀ long message"}};
console.log(Error.prototype.toString.call(messages));
const err = new AggregateError(items,{toString(){return "error"+noisy()}},{get cause(){noisy();return {v:33}}});
console.log(err.cause.v,err.errors.length,err.message);
let b=Function.prototype.bind.call(new Proxy(function(){},{getPrototypeOf(){return {x:7}},get(t,k){noisy();return k==="name"?"generated"+noisy():1}}),{});
console.log(Object.getPrototypeOf(b).x,b.name);
const pp = new Proxy({}, {getPrototypeOf(){noisy();return {get data(){return 16}}}});
console.log(Object.prototype.__lookupGetter__.call(pp,'data')());
const hold = new Proxy(function(){},{get(t,k){if(k==="prototype")return {x:123};return t[k]}});
console.log(Function.prototype[Symbol.hasInstance].call(hold,new Proxy({},{getPrototypeOf(){noisy();return null}})));
