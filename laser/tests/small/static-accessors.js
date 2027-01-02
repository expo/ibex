// Static getters and setters.
let s; class C { static get k() { return "got" } static set k(x) { s = x } static get only() { return 5 } }
console.log(C.k); C.k = "set"; console.log(s, C.only);
