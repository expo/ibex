// A handler's getter that takes the proxy away: what was begun goes on with the handler and the target from before, as ECMA-262 10.5 says it.
const junk = () => { let l = []; for (let i = 0; i < 300; i++) l.push({ i }); return l.length; };
const run = (name, use, target = {}) => {
  let r; const handler = { mark: "h", get [name]() { r.revoke(); junk(); return function (...a) { junk(); return Reflect[name](...a) + "" + this.mark; }; } };
  r = Proxy.revocable(target, handler); let y; try { y = String(use(r.proxy)); } catch (e) { y = e.name; }
  let z; try { z = String(use(r.proxy)); } catch (e) { z = e.name; } console.log(name, y, z);
};
run("get", (p) => p.a, { a: 1 }); run("has", (p) => "a" in p, { a: 1 }); run("set", (p) => Reflect.set(p, "a", 2), { a: 1 }); run("deleteProperty", (p) => Reflect.deleteProperty(p, "a"), { a: 1 });
run("apply", (p) => p(3), (x) => x + 1); run("defineProperty", (p) => Reflect.defineProperty(p, "b", { value: 1, configurable: true }));
console.log("end");
