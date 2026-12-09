import { certify, ensures, type i32 } from "@ibex/prelude";

// True defect: violates declared postcondition `ensures(result >= 0)` when `x < 0`.
export function violatedPostcondition(x: i32): i32 {
    certify("no-alloc", "no-trap", "terminates");
    ensures(result >= 0);
    return x;
}
