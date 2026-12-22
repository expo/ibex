function walk(key, empty, node) {
    const length = key.length;
    outer: for (let pos = 0; node && pos < length;) {
        for (const part of node.keys()) {
            if (part !== empty && key[pos] === part[0]) {
                const bound = Math.min(length - pos, part.length);
                let offset = 1;
                while (offset < bound && key[pos + offset] === part[offset]) ++offset;
                const child = node.get(part);
                if (offset === part.length) node = child;
                else node = null;
                pos += offset;
                continue outer;
            }
        }
        return null;
    }
    return node;
}
const root = new Map(), leaf = new Map();
root.set("gone", 1);
root.set("", 2);
root.set("ignored", 3);
root.set("prefix", leaf);
root.delete("gone");
let score = 0;
for (let r = 0; r < 60; r++) score += walk("prefix", "", root) === leaf;
globalThis.answer = score;
if (score !== 60 || walk("partial", "", root) !== null) throw "prefix";
if (walk("pre", "", root) !== null || walk("prefix", "prefix", root) !== null) throw "guard";
const cases = new Map();
cases.set("λ", leaf);
cases.set("a", leaf);
if (walk("λ", "", cases) !== leaf || walk("a", "", cases) !== leaf) throw "mixed";
let calls = 0;
const saved = root.get;
root.get = function(k) { calls++; return saved.call(this, k) };
if (walk("prefix", "", root) !== leaf || calls !== 1) throw "get";
delete root.get;
const proto = Object.getPrototypeOf(root.keys());
const next = proto.next;
proto.next = function() { calls++; return next.call(this) };
if (walk("prefix", "", root) !== leaf || calls !== 4) throw "next";
proto.next = next;
proto.return = function() { calls++; return {} };
if (walk("prefix", "", root) !== leaf || calls !== 5) throw "close";
delete proto.return;
Math.min = function() { throw "changed" };
try { walk("prefix", "", root) } catch (e) { if (e === "changed") calls++; }
Object.defineProperty(root, "keys", {get() { throw "keys" }});
try { walk("prefix", "", root) } catch (e) { if (e === "keys") calls++; }
globalThis.answer = score + calls;
