declare function outside(x: number): void; declare class Far { m(): void } declare const zz: number; declare global { interface W { a: 1 } }
console.log(1)
export {}
import type { X } from "nowhere"
export type { X }
export type { Q } from 'nowhere'
declare module 'q' { export function f(): void }
declare enum F { A }
declare namespace M { const a: 1 }
let v = 3 as number; let w = v!; let s = { a: 1 } satisfies object; console.log(v, w, s.a, typeof outside, typeof M)
