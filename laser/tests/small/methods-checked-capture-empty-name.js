// Minimal test for Error.captureStackTrace with empty name and non-empty message
const o = { name: "", message: "hi" };
Error.captureStackTrace(o);
console.log(JSON.stringify(o.stack.split("\n")[0]));
