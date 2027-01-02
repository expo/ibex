import greet, { count, up, Shape as S, type Only, twice } from "./lib";
import * as lib from "./lib/index.ts";
import { deep } from "./deep";
import { again } from "./again.js";
import "./effect.mjs";
const one: Only = { a: 1 };
console.log(greet("x"), count, one);
up(); up();
console.log(count, lib.count, new S(3).area(), new lib.Shape(4).area(), lib.twice(4), twice(5));
console.log(Object.keys(lib).join(), typeof lib, lib["count"], "nothing" in lib, (lib as any).nothing);
console.log(deep.name, deep.inner.a, again, Object.keys(deep).join());
function show(x: any) { return Object.keys(x).length; }
console.log(show(lib), lib.Color.Red, lib.later());
const hidden = "mine"; { const count = "shadow"; console.log(count, hidden); }
console.log([1, 2].map(twice), (() => { try { (lib as any).count = 5; return "set"; } catch (e) { return e.name; } })());
