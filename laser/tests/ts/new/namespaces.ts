namespace N { export const a = 1; export function f() { return a + 1; } export enum K { Q, R } const hid = 2; export class P { v = hid; } export const { b, c: [d, ...e], ...g } = { b: 1, c: [2, 3, 4], h: 5 }; console.log("in N", Object.keys(N).join()); }
console.log(Object.keys(N).join(), N.f(), new N.P().v, N.K.R, N.b, N.d, N.e, N.g);
namespace A.B.C { export const deep = "deep"; }
console.log(A.B.C.deep, JSON.stringify(A));
namespace Types { export interface X { a: number } export type Y = X; }
namespace Nested { export namespace In { export const x = 1; } const In2 = In.x + 1; export const y = In2; }
console.log(Nested.In.x, Nested.y);
namespace Twice { export const one = 1; } namespace Twice { export const two = 2; }
console.log(Twice);
namespace Same { export class Same { x = 1; } export const other = new Same().x; }
console.log(new Same.Same().x, Same.other);
declare namespace Gone { const x: number; }
namespace Old { export const o = 1; } console.log(Old.o);
namespace Late { export async function go() { return await Promise.resolve(5); } }
Late.go().then(x => console.log(x));
