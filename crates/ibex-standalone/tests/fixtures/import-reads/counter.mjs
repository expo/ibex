export let count = 0;
export let late;
export function bump() { count++; return count; }
export function setLate(value) { late = value; }
export default class Named { static id = 7; }
