"use strict";
// Whoever else gets a new `stack`: that of the error itself stays.
const err = new Error("boom"); Reflect.set(err, "stack", "OTHER", {}); console.log(typeof err.stack, err.stack === "OTHER");
const two = new Error("boom2"); Reflect.set(two, "stack", "X", 42); console.log(typeof two.stack, two.stack === "X");
