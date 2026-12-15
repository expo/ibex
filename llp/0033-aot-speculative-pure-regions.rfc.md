# LLP 0033: AOT Speculative Pure Regions

**Type:** RFC
**Status:** Implemented (2026-12-12)
**Systems:** AOT (`crates/ibex-aot/src/spec/`), VM (`crates/ibex-vm/src/spec_rt.rs`)
**Author:** Krzysztof Magiera
**Implementer:** Claude (Opus 5.5)
**Date:** 2026-12-12
**Related:** LLP 0004, LLP 0024

---

## 1. Summary

RayTrace (Octane) spent its time in the generic machinery JS object code goes through in an
AOT binary that only sees one bytecode instruction at a time: `Class.create` constructors that
`apply` an `arguments` object, prototype method lookups through three namespace objects, a heap
object plus three boxed doubles per `Vector`, and one call frame per method. A hand-written C
version of the same scene runs in 58 µs, Bun AOT in 193 µs, Ibex AOT in 7.25 ms (score 10.2k vs
Bun 384k).

A *speculative pure region* compiles a whole call — the function and everything it calls — as
one C function per non-inlined callee, on the assumption that the closed-world shape of the
program seen at compile time still holds. It never writes the heap while it runs, so whenever an
assumption fails it can bail out and the generic AOT code re-executes the call from the start
with nothing observable having happened.

Measured on `bench`-style Octane v7 sources (Apple M5 Max, Bun 1.5.0 `--compile --aot`, no PGO,
median of 3 isolated runs): RayTrace 10,202 → 143,558 (Bun 383,092). The other seven Octane
benchmarks are unchanged within noise (DeltaBlue 5,944 → 6,076 after entries were limited to
functions that allocate or loop).

## 2. Hints from a closed-world model

`spec/model.rs` runs the top-level script abstractly, following calls a few levels deep and
forward branches whose condition is known (`typeof x == 'undefined'`), and records which object
literal, closure or builtin each global access path holds after setup. It also lists, for every
property name, the closures the module stores under it. Loop bodies run once (a loop test
`cond -> body; jmp -> exit` takes the body), `f.apply(recv, arguments)` forwards the frame's
arguments, `for (k in src) dst[k] = src[k]` copies every property (`Object.extend`), and global
functions without parameters the run never entered are run too (benchmark harnesses call their
workload through closures). Objects built by `new` whose constructor ran within the depth limit
are *complete* instances; their prototypes and fields drive snapshots (§5). These are hints only: every path a
region relies on is loaded and checked at run time (closure function id or builtin id) before
the first use in a region invocation, and cached in the region context.

## 3. Pure regions: bail by re-execution

- Objects created in a region are *local* (fields in C variables, scalar-replaced by Clang) or,
  once they need an address, live in a thread-local arena with unboxed fields. A local object
  passed to or returned from a non-inlined callee is copied by value; the callee may not mutate
  it.
- Heap reads use the generic code's PICs; a miss calls `ibex_spec_lookup`, which fills the PIC
  but refuses accessors, dictionaries and exotic objects, never runs JS and never allocates.
  Because nothing in a region writes the heap, each read site memoizes its unpacked result per
  object in a thread-local table keyed by a per-entry epoch, so no stale entry outlives the
  invocation (and no GC can move objects during it). The miss path is out of line: on RayTrace
  99.6% of memoized reads hit, and inlining the miss at every site made the hottest region 50%
  larger for 2% more time. Element reads of heap arrays and the
  function id of a heap receiver's method are memoized the same way. Loads from a clone's heap inputs, and
  from an inlined frame's heap `this`/parameters, are additionally cached in C locals for the
  call or frame instance.
- An arena object stays reachable while a live register, a local object's field or a caller
  frame refers to it; only otherwise does a loop back edge reset the arena to the iteration's
  starting mark.
- Heap and global writes are deferred in the region context and committed at exit after
  `ibex_spec_put_check` and nursery-only packing succeed for all of them; a property add is
  only the transition the generic `PutById` site already cached.
- The returned value is materialized into the nursery by replaying cached add transitions, so
  the result has exactly the generic hidden class; anything ambiguous bails.
- Fuel: the region counts calls and back edges like the generic code; crossing a fuel slice is
  allowed only when the refill would be bookkeeping (`ibex_spec_refill`), otherwise it bails.
  GC stress, depth limits and arena exhaustion also bail. An entry that bails more than an
  eighth of the time disables itself.

## 4. The region compiler

`spec/region.rs` is a multi-pass abstract interpreter over bytecode that emits C. Each pass uses
the block-entry types, return types and field types the previous pass observed and records what
it sees; the first pass whose observations match its inputs is the output. Escapes are
monotone: a local object that meets a different object at a join, is stored into a field, or
reaches a C boundary that needs an address is allocated in the arena from the next pass on.
Differing local objects meeting at a label or return are copied into a merge site instead.
A local object stored into a field of another local object is held by value: its fields are
copied into variables of the field's nested site, reads copy them out, and a heap object of the
same class meeting such a field (store, merge, by-value argument) is imported field by field
after a prototype check, keeping the heap object as the origin for other properties. Copies equal
sharing only while nothing mutates a shared object, so sites holding or giving copies are frozen;
a write to a frozen site or its escape makes the field use ordinary storage from the next pass
(`spec/region/nest.rs`). Arena objects meeting such a field are imported too and marked frozen
in their header; stores into a frozen arena object re-execute generically.
An arena object whose inlined constructor stores fields before reading any field (and calls no
clone) is allocated with those presence bits already set, so its stores skip the presence update.

A heap or region object returned to a join where local objects of its class meet is imported
into the join's merge site the same way, so one heap return path (`return scene.background.color`)
does not send every local of the class to the arena. Escapes seen in a pass that discovered a new
merge site are retried: that pass's joins mixed sites the merge has not renamed yet.

Entries are generated only for functions that create objects, directly or in an inlined or cloned
callee, and whose own frame performs no write the region cannot defer. Small call-only wrappers
stay generic, and so do loops that only read the heap: a region made such a loop about 1.6 times
slower. `IBEX_AOT_NO_SPEC=1`
turns the tier off for comparison.

Each region invocation keeps a validity byte for each path and each compiled clone in the same table. A clone with at least four required paths marks its group valid only after all guards succeed. A deferred store that invalidates paths clears the group bytes alongside the individual bytes. Conditional paths remain lazy. A clone whose reads are invariant may refer directly to the shared value after checking its validity. Other clones copy the value into a temporary before a later write can invalidate it.

## 5. Scene snapshots

Reads of heap invariants (shapes, positions, materials, lights) went through the per-site memo
on every frame instance, and their numbers were boxed. A heap read whose result may be an
instance of a class the model saw constructed (§2) — a property the model stores such instances
under, or a heap array element — converts its result into a *snapshot* before memoizing it: a
frozen arena object of that class with unboxed fields, allocated down from the arena end so loop
resets never free it, and kept in a per-invocation table so each heap object has at most one
(`spec/region/snap.rs`). The first conversion of an object matches its prototype against every
snapshot class, reads each class field as an own property and checks it against the type the
region reads it as (model types joined with the region's stores; nested objects are snapshotted
recursively), and requires the object's own property count to match, so reads of other names
can use the prototype path. Anything unexpected leaves the heap value in place, typed `Val`.

Snapshot reads of a known class are arena loads; `Val` reads switch inline over the classes that
have the field, and a field every owning snapshot class requires as a number or boolean is read
as one (another value re-executes generically). A method call on a `Val` receiver switches over the classes whose prototype holds
the method and inlines each with a typed receiver; other receivers take the generic call path. A
snapshot keeps its heap object as origin: equality compares origins when one side is a snapshot
and the other a heap value, deferred writes and materialization use the origin, and a deferred
write to a snapshotted object re-executes generically and turns snapshots off for the module.
`IBEX_SPEC_NO_SNAP=1` turns snapshots off for comparison.

## 6. Measured and rejected: inline double fields for region reads

Storing numeric fields of closed-world classes as raw `f64` in the object, so a region read is
a shape check plus one load instead of a memo hit, does not pay on RayTrace (2026-12-13). Read
sites emulated on the emitted C with boxed doubles that the allocator already places at a fixed
offset from their object (shape and slot checked, then one `f64` load) ran 9–16 µs/frame slower
than the memo with fallbacks out of line, and 60 µs slower with predictions at every site; the
hand-written C model with presence checks and arena boxing measures the same (PIC read 249 µs,
memo 248 µs). A memo hit is two loads from a hot line that never touches the object, so the
layout change (every slot reader, GC tracing, PIC kinds) would buy nothing here.
