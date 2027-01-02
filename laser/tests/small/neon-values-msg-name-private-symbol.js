// both-msg-name-private-symbol.js
// `name_of` runs `s_private_tail` even on Symbol descriptions and normal property names, stripping `\x01<id>:` from a Symbol description.
class Priv { #x = 1; getX() { return this.#x; } }
new Priv().getX();
const s = Symbol(String.fromCharCode(1) + "0:#x");
try { null[s]; } catch (e) { console.log(JSON.stringify(e.message)); }
