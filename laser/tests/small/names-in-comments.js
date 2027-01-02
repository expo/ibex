// The name of a function goes into the C as a comment. A line break in it must not end that.
const o = { "a\n__attribute__((constructor)) static void hello(void) { puts(\"from C\"); }\n//": (x) => x + 1, "b\r#error in a name": (x) => x + 2, "c\\": (x) => x + 3, "d\\\n*/ } /*": (x) => x + 4 };
let t = 0; for (let i = 0; i < 300; i++) for (const k of Object.keys(o)) t = o[k](t);
console.log(t, Object.keys(o).length);
class A { ["e\n#error"](x) { return x * 2 } static "f\n}"(x) { return x * 3 } }
console.log(new A()["e\n#error"](4), A["f\n}"](5), JSON.stringify(o["a\n__attribute__((constructor)) static void hello(void) { puts(\"from C\"); }\n//"].name.slice(0, 5)));
