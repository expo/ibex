// Test Error.captureStackTrace with non-string name/message (e.g. number / object with toString)
const o = { name: 123, message: 456 };
Error.captureStackTrace(o);
console.log(o.stack.split("\n")[0]);
