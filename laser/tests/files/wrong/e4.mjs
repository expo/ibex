import { a, bad } from "./dep.js";
import { a as b } from "./short.js";
try { bad(); } catch (e) { console.log(e.stack.split("\n").slice(0, 3).join(" | ")); }

null.y;