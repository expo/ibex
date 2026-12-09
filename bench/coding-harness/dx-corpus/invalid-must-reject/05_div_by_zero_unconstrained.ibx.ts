import { certify, type i32 } from "@ibex/prelude";

// True defect: unconstrained divisor `b` can be `0` (division-by-zero trap).
export function unsafeDiv(a: i32, b: i32): i32 {
    certify("no-alloc", "no-trap", "terminates");
    return (a / b) | 0;
}
