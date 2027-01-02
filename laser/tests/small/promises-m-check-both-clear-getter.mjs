// Test: `clearTimeout` reads `.id` on any object passed to it (throws if getter throws, clears another timer if { id: t.id })
const t = setTimeout(() => console.log("ran"), 20);
try {
  clearTimeout({ get id() { throw new Error("id-getter"); } });
  console.log("no throw");
} catch (e) {
  console.log("threw", e.message);
}
clearTimeout(t);
