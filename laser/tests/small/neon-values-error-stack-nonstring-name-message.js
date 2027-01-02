// both-error-stack-nonstring-name-message.js
// `s_error_stack` ignores non-string `name`/`message` instead of converting them with ToString.
const e = new Error("msg");
e.name = 123;
e.message = 456;
console.log(JSON.stringify(e.stack.split("\n")[0]));
