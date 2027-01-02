try {
  JSON.stringify(new Proxy({}, {
    ownKeys: () => ["a"],
    getOwnPropertyDescriptor: () => ({ get: "a" + "漢".repeat(40) })
  }));
} catch (e) {
  console.log(e.name, e.message.length > 0, e.message.startsWith("Getter must be a function: a"));
}
