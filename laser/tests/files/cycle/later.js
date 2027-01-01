import { peek } from "./late.js"; let r; try { r = peek(); } catch (e) { r = e.name; } export const late = r;
