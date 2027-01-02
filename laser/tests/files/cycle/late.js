import { late } from "./later.js"; export let early = 1; export const peek = () => early; early = late;
