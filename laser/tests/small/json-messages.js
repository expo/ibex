// Truncate after each possible initial part of a character. The console
// and Proxy descriptor diagnostics have different byte limits.
for (const ch of ["é", "漢", "🌀"]) for (let n=0; n<4; n++) {
  const x = "a".repeat(n) + ch.repeat(50);
  try { null[x] = true; } catch (e) { console.log(e.name, e.message.startsWith("Cannot set properties of null")); }
  try { null[Symbol(x)]; } catch (e) { console.log(e.name, e.message.startsWith("Cannot read properties of null")); }
  for (const k of ["get","set"]) {
    try { JSON.stringify(new Proxy({}, {ownKeys() { return ["a"]; }, getOwnPropertyDescriptor() { return {[k]:x}; }})); }
    catch (e) { console.log(e.name, e.message.includes("must be a function")); }
  }
}
