// Classes get their names from the variables of a pattern.
class C { static m([a = class {}, b = class X {}, c = class { static name() {} }] = []) { console.log(a.name, b.name, typeof c.name) } }
C.m();
