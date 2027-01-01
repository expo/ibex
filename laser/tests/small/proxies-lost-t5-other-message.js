"use strict";
const junk = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, t: "x".repeat(30) + i }, [i, i], () => i); return l.length; };
const T = (name, f) => { let r; try { r = f(); } catch (e) { r = "!! " + e.name + ": " + e.message; } console.log(name, typeof r === "object" ? JSON.stringify(r) : String(r)); };
const o = {};
Object.defineProperty(o, "x", { configurable: true, get: new Proxy(function () {}, { get apply() { delete o.x; junk(); return 5; } }) });
T("get", () => Reflect.get(o, "x"));
const q = {};
Object.defineProperty(q, "x", { configurable: true, get: new Proxy(function () {}, { get apply() { delete q.x; junk(); return undefined; } }) });
T("get none", () => Reflect.get(q, "x"));
