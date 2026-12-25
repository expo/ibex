# super() in an arrow function loses new.target

**Status:** Open
**Systems:** Compiler, VM
**Author:** Charlie Cheever
**Date:** 2026-12-25

The parent constructor sees `new.target` as undefined when the derived
constructor calls `super()` from an arrow function. The object itself is right.

```js
class A { constructor() { this.t = new.target?.name; } }
class B extends A { constructor() { const f = () => super(); f(); } }
console.log(new B().t); // Node: B. Ibex: undefined
```

An abstract class that throws when `new.target === Abstract` therefore still
works, but one that throws when `new.target` is undefined does not.

`call_super_impl` in `crates/ibex-vm/src/modules_rt.rs` finds `new.target` by
walking the frames up to the enclosing `new`. The frame of the arrow function
stops the walk. The compiler can already capture `new.target` for an arrow
function (`SynthId::ArrowNewTarget` in `class_scope.rs`). With that, `super(...)`
in an arrow function could be `Construct(base, args, newTarget)`, as in the
specification. Builtin 500 (`ReflectConstruct`) does this, but the bytecode
verifier in `crates/ibex-bc/src/verify_core.rs` and its Lean model accept only
two arguments for it.
