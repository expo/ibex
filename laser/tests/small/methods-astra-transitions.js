// Each result depends on the order of the operations that precede it.
const log = [];
const proto = {get configurable(){log.push("inherited");return true}, value:23};
const source = {get enumerable(){Object.setPrototypeOf(this,proto);return true}};
const dst = Object.defineProperty({}, "a", source);
console.log(dst.a, Object.keys(dst).join(), delete dst.a, log.join());
const names = {get a(){delete this.b; Object.defineProperty(this,"c",{enumerable:true}); this.d=9; return 1},b:2};
Object.defineProperty(names, "c", {value:3,configurable:true});
console.log(JSON.stringify(Object.entries(names)));
const trap = new Proxy({a:1,b:2},{
  ownKeys(){log.push("keys");return ["b","a"]},
  getOwnPropertyDescriptor(t,k){log.push("own "+k);return {enumerable:k==="a",configurable:true}},
  get(t,k){log.push("get "+k);return t[k]}
});
console.log(Object.keys(trap).join(),JSON.stringify(Object.values(trap)),JSON.stringify(Object.assign({},trap)),log.join());
Object.defineProperty(Object.prototype,"catchHere",{configurable:true,set(v){log.push("set "+v)}});
try {
  const a = Object.assign({}, {catchHere:123});
  console.log(Object.hasOwn(a,"catchHere"), log[log.length-1]);
} finally {delete Object.prototype.catchHere}
for(const f of [()=>Object.hasOwn(null,{toString(){log.push("bad");return "x"}}),()=>Object.prototype.hasOwnProperty.call(null,{toString(){log.push("key");return "x"}})]) {
  try{f()}catch(e){console.log(e.name,log[log.length-1])}
}
log.length=0;
const target = new Proxy(function fun(a,b){}, {
  getPrototypeOf(t){log.push("proto");return Reflect.getPrototypeOf(t)},
  getOwnPropertyDescriptor(t,k){log.push("own "+k);return Reflect.getOwnPropertyDescriptor(t,k)},
  get(t,k){log.push("get "+k);return Reflect.get(t,k)}
});
const f = target.bind(null,2);
console.log(f.name, f.length, log.join());
for (const x of [Symbol("s"), 13n, "a", true, 42]) console.log(Object.getPrototypeOf(x)===Object.getPrototypeOf(Object(x)));
const arr = [1,,3];
Object.defineProperty(arr,1,{get(){arr.length=2;arr.push(7);return 4}});
console.log((function(){return Array.from(arguments).join()}).apply(null,arr));
