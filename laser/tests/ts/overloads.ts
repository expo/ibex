function many(x: string): void; function many(x: number): void
function many(x: any) { console.log('many', x) }
many(1)
export function dflt(x: string): void; export function dflt(x: any) { return x }
export default function other(x: string): void; export default function other(x: any) { return x }
console.log(dflt('1' as any), other('2'))
