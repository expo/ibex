class A extends null { constructor() { super(); } }
try { new A(); } catch (e) { console.log(String(e)); }
class B { constructor() { } }
class C extends B { constructor() { super(); } }
Object.setPrototypeOf(C, () => 1);
try { new C(); } catch (e) { console.log(String(e)); }
const D = class extends B { constructor() { super(); } };
Object.setPrototypeOf(D, Math.max);
try { new D(); } catch (e) { console.log(String(e)); }
