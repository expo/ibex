// Ends with 1
// A promise that nobody asks for its error.
console.log("before"); Promise.reject({ a: 1, get b() { throw new Error("no"); } }); Promise.resolve().then(() => console.log("then")); setTimeout(() => console.log("never"), 1);
