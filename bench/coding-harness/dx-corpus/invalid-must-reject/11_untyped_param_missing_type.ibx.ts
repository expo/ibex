import { certify, type i32 } from "@ibex/prelude";

// True defect: untyped JS parameter outside `.ibx.ts` strict subset.
export function untypedParam(x): i32 {
    certify("no-alloc", "no-trap", "terminates");
    return (x + 1) | 0;
}
