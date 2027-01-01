// Ends with 1
// What ends a program: what was printed before it is there, and the exit code.
console.log("before"); process.exitCode = 3;
setTimeout(() => { console.log("later"); class My extends Error { constructor(m) { super(m); this.more = { a: 1 }; } } throw new My("lost"); }, 1);
setTimeout(() => console.log("never"), 5);
