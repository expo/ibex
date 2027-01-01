// The same function under two names: compiled code calls it by the name of the one it is asked of
const said = [];
const t = (n, f) => { try { said.push(n + " " + String(f())); } catch (e) { said.push(n + " " + e); } };
const a = new Uint8Array([3, 1, 2]), s = new Set([1, 2]), m = new Map([[1, 2]]), d = new Date(0);
t("ta toString", () => a.toString());
t("ta keys", () => [...a.keys()]); t("ta values", () => [...a.values()]);
t("set keys", () => [...s.keys()]); t("set values", () => [...s.values()]); t("set entries", () => [...s.entries()]);
t("map entries", () => [...m.entries()]);
t("array values", () => [...[1, 2].values()]);
t("date gmt", () => d.toGMTString()); t("date utc", () => d.toUTCString());
t("trimLeft", () => " a ".trimLeft() + "|"); t("trimRight", () => " a ".trimRight() + "|"); t("trimStart", () => " a ".trimStart() + "|"); t("trimEnd", () => "|" + " a ".trimEnd());
t("parse", () => Number.parseFloat("1.5") + Number.parseInt("7") + parseInt("2") + parseFloat("3"));
t("substr", () => "abc".substr(1));
t("own iter", () => [...a[Symbol.iterator]()]); t("set iter", () => [...s[Symbol.iterator]()]); t("map iter", () => [...m[Symbol.iterator]()]);
t("ta locale", () => a.toLocaleString());
t("same", () => [Uint8Array.prototype.toString === Array.prototype.toString, Set.prototype.keys === Set.prototype.values, Number.parseFloat === parseFloat]);
console.log(said.join("\n"));
