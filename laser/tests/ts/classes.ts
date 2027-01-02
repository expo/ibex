abstract class C { protected abstract readonly k: string; declare private static s: number; #p(x: string): void; #p(x: any) { return x } go() { return this.#p(5 as any) } static make(): C; static make(a?: any): C { return new (class extends C { k = 'k' })() } }
const c = C.make(); console.log(c.go(), Object.keys(c).join(), 's' in C)
abstract class A { abstract hello(x: string): void; abstract n: number; name!: string; over(x: string): void; over(x: number): void; over(x: any) { console.log('over', x) } constructor(a: string); constructor(a: any) { console.log('made', a) } abstract get g(): number }
class B extends A { n = 3; hello(x: string) { console.log('hello', x) } get g() { return 4 } declare z: string }
const b = new B('q'); b.hello('w'); b.over(3); console.log(Object.keys(b).join(), b.g)
