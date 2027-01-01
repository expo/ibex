// both-error-stack-symbol-name-message.js
// `s_error_stack` ignores Symbol `name`/`message` instead of calling ToString and throwing TypeError.
const e = new Error("msg");
e.name = Symbol("s");
try { console.log(e.stack.split("\n")[0]); } catch (err) { console.log(err.name, err.message); }
