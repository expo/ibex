// A training run that ends in the middle of things writes its notes all the same
class P { constructor(x) { this.x = x; } } const l = []; for (let i = 0; i < 20; i++) l.push(new P(i)); console.log(l.length);
setTimeout(() => { console.log("never"); }, 5000);
Promise.resolve().then(() => { console.log("then"); try { process.exit(0); } finally { console.log("no finally"); } });
