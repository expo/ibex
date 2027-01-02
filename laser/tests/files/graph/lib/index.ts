console.log("lib runs");
export { Shape } from "./shape";
export * from "./more";
export type { Only } from "./types";
export let count = 0;
export function up() { count++; hidden.push(count); }
const hidden: number[] = [];
export default function (x: string) { return "hi " + x + hidden.length; }
export const later = () => hidden.join();
