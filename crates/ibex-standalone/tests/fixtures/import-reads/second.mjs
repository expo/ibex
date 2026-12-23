import {first} from "./first.mjs";
export const early = [];
export function readFirst() { return first; }
// One read site, warmed before the binding is initialized.
for (let i = 0; i < 12; i++) {
  try { readFirst(); early.push("ok"); } catch (err) { early.push(err.name); }
}
