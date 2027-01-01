// What is no object counts as frozen, and stays what it is. Compiled code has a way of its own for two of these.
for (const x of [123n, 2n ** 70n, Symbol("a"), "t", 5, true, null, undefined]) {
  console.log(typeof x, Object.isFrozen(x), Object.isSealed(x), Object.isExtensible(x), Object.freeze(x) === x, Object.seal(x) === x, Object.preventExtensions(x) === x);
}
console.log(Object.isFrozen(123n), Object.freeze(123n), Object.isSealed(9n), Object.isExtensible(9n), Object.seal(4n), Object.preventExtensions(3n));
try { const x = 123n; console.log(typeof x, "isFrozen", String(Object.isFrozen(x))); } catch (e) { console.log("isFrozen", e.message); }
try { const x = 123n; console.log(typeof x, "isSealed", String(Object.isSealed(x))); } catch (e) { console.log("isSealed", e.message); }
try { const x = 123n; console.log(typeof x, "isExtensible", String(Object.isExtensible(x))); } catch (e) { console.log("isExtensible", e.message); }
try { const x = 123n; console.log(typeof x, "freeze", String(Object.freeze(x))); } catch (e) { console.log("freeze", e.message); }
try { const x = 123n; console.log(typeof x, "seal", String(Object.seal(x))); } catch (e) { console.log("seal", e.message); }
try { const x = 123n; console.log(typeof x, "preventExtensions", String(Object.preventExtensions(x))); } catch (e) { console.log("preventExtensions", e.message); }
try { const x = Symbol("a"); console.log(typeof x, "isFrozen", String(Object.isFrozen(x))); } catch (e) { console.log("isFrozen", e.message); }
try { const x = Symbol("a"); console.log(typeof x, "isSealed", String(Object.isSealed(x))); } catch (e) { console.log("isSealed", e.message); }
try { const x = Symbol("a"); console.log(typeof x, "isExtensible", String(Object.isExtensible(x))); } catch (e) { console.log("isExtensible", e.message); }
try { const x = Symbol("a"); console.log(typeof x, "freeze", String(Object.freeze(x))); } catch (e) { console.log("freeze", e.message); }
try { const x = Symbol("a"); console.log(typeof x, "seal", String(Object.seal(x))); } catch (e) { console.log("seal", e.message); }
try { const x = Symbol("a"); console.log(typeof x, "preventExtensions", String(Object.preventExtensions(x))); } catch (e) { console.log("preventExtensions", e.message); }
try { const x = "t"; console.log(typeof x, "isFrozen", String(Object.isFrozen(x))); } catch (e) { console.log("isFrozen", e.message); }
try { const x = "t"; console.log(typeof x, "isSealed", String(Object.isSealed(x))); } catch (e) { console.log("isSealed", e.message); }
try { const x = "t"; console.log(typeof x, "isExtensible", String(Object.isExtensible(x))); } catch (e) { console.log("isExtensible", e.message); }
try { const x = "t"; console.log(typeof x, "freeze", String(Object.freeze(x))); } catch (e) { console.log("freeze", e.message); }
try { const x = "t"; console.log(typeof x, "seal", String(Object.seal(x))); } catch (e) { console.log("seal", e.message); }
try { const x = "t"; console.log(typeof x, "preventExtensions", String(Object.preventExtensions(x))); } catch (e) { console.log("preventExtensions", e.message); }
try { const x = 5; console.log(typeof x, "isFrozen", String(Object.isFrozen(x))); } catch (e) { console.log("isFrozen", e.message); }
try { const x = 5; console.log(typeof x, "isSealed", String(Object.isSealed(x))); } catch (e) { console.log("isSealed", e.message); }
try { const x = 5; console.log(typeof x, "isExtensible", String(Object.isExtensible(x))); } catch (e) { console.log("isExtensible", e.message); }
try { const x = 5; console.log(typeof x, "freeze", String(Object.freeze(x))); } catch (e) { console.log("freeze", e.message); }
try { const x = 5; console.log(typeof x, "seal", String(Object.seal(x))); } catch (e) { console.log("seal", e.message); }
try { const x = 5; console.log(typeof x, "preventExtensions", String(Object.preventExtensions(x))); } catch (e) { console.log("preventExtensions", e.message); }
