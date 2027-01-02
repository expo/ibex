// Ends with 9
// The exit code stays when nothing goes wrong, and the last one counts
process.exitCode = "5"; console.log(process.exitCode); setTimeout(() => { process.exitCode = 9; console.log("last"); }, 1);
