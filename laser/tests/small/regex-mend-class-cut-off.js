// A class of the v flag that ends too early is a SyntaxError, wherever it ends.
const all = ["[a--", "[a--b--", "[a&&", "[a&&b&&", "[a-", "[a--[b", "[a--[b]", "[^a--", "[a--\\q{b", "[\\q{", "[\\q{a|", "[[a]--", "[\\d--", "[\\d&&"];
for (const s of all) for (const f of ["v", "iv"]) {
  try { new RegExp(s, f); console.log(s, f, "fits"); } catch (e) { console.log(e.name, e.message); }
}
