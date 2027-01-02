class A { z = 1; y = (this as any).x; constructor(private x: number, readonly w = x + 1, q?: string) { console.log("body", Object.keys(this).join(), this.x, this.w, q); } }
console.log(JSON.stringify(new A(5)));
class B extends A { b = (this as any).c; constructor(public c: string, protected d = "D") { const k = 9; super(k); console.log("B", Object.keys(this).join(), this.c, this.d); } }
console.log(JSON.stringify(new B("C")));
class Over { constructor(a: string); constructor(a: number, b: number); constructor(public a: any, private b = 2) { a = 0; } sum() { return this.a + this.b; } }
console.log(new Over("s").sum(), new (Over as any)(1, 3).sum());
class Out { constructor(override readonly in_: number, public make = class { constructor(public deep: number, plain: number) { this.deep += plain; } }) {} }
console.log(new (new Out(1).make)(2, 3).deep);
abstract class Service { protected constructor(protected readonly log: (x: string) => void) {} say() { this.log("said"); } }
class Real extends Service { constructor(private readonly name: string) { super(x => console.log(x, this.name)); } }
new Real("me").say();
class Set_ { set a(v: number) { console.log("no setter", v); } constructor(public b: number) {} } console.log(new Set_(3).b);
const words = class { constructor(readonly = 1, override = 2) { console.log(readonly, override); } }; new words();
