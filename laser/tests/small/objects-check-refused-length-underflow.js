"use strict";
const p = [];
const o = Object.create(p);
Object.preventExtensions(o);
try {
  o.length = 2;
  console.log("no throw");
} catch (e) {
  console.log("caught:", e.name);
}
