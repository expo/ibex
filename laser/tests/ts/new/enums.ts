enum E { A, B = 5, C, D = "d", F = A | 2, G = "x".length, H = -G, "a b" = 9, I, J = -3, K, L = B * 2, M, N = `t`, O = D + "!", P = E.B | E.C, Q = 1 }
console.log(JSON.stringify(E), E[5], E.F, E["a b"], E[9], Object.keys(E).length);
const enum Small { One = 1, Two, default = 4 }
console.log(Small.One, Small.Two, Small.default, Small[2]);
export enum Color { Red, Green }
enum Color2 { Red = 1 } enum Color2 { Blue = 2 }
console.log(Color2, Color.Green, Color[0]);
function f(k: number) { enum In { X = 3, Y = k, Z = Y + 1 } return [In.X, In.Y, In.Z, In[3]]; }
console.log(f(4), f(8));
console.log(early()); enum Late { Z = 1 } function early() { return typeof Late; }
switch (Color.Green as Color) { case Color.Red: console.log("red"); break; case Color.Green: console.log("green"); }
declare enum Nowhere { A } declare const enum Nowhere2 { B }
enum Empty {}
console.log(Empty, typeof Empty);
enum Fn { A = (() => 6)(), B = [1, 2].map(x => x + A).length }
enum Other { U = Color2.Blue, V, W = (U | V) << 2, X2, Y2 = ~U, Z2 }
console.log(Other);
console.log(Fn);
