// A no that nobody asked for: `"abc".x = 1` below a proxy that refuses. The note about it stays, and the next refusal of the same key anywhere else gets its words.
Object.setPrototypeOf(String.prototype, new Proxy({}, { set() { return false; } }));
try { "abc".foo = 1; } catch (e) { console.log(e.name); }
try { Object.freeze({ foo: 2 }).foo = 1; } catch (e) { console.log(e.message); }
try { "abc".bar = 1; } catch (e) { console.log(e.message); }
