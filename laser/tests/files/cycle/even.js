import { odd } from "./odd.js"; export const log = []; export function even(n) { log.push(n); return n === 0 ? true : odd(n - 1); }
