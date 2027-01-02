// A rejection that nobody handles ends the program, unless it was compiled with --allow-unhandled-rejections.
Promise.reject(new Error("nobody waits"));
Promise.resolve().then(() => console.log("later"));
console.log("first");
