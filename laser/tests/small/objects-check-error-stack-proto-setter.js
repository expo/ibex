"use strict";
// An error has a `stack` of its own, also if nobody has asked for it yet. So the setter further up isn't meant.
Object.defineProperty(Error.prototype, "stack", { set(v) { console.log("setter called:", v); }, get() { return "PROTO"; }, configurable: true });
const child = Object.create(new Error("e1")); child.stack = "CHILD"; console.log(child.stack);
