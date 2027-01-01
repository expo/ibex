export let x = 1; export const f = () => x; export const obj = { deep: { y: 2 } }; export function set(v) { x = v; }
export class C { v = "v"; static s = "s"; } export function tag(s, ...v) { return s.join("|") + v; }
export default "dflt";
