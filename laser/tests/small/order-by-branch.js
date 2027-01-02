// A constructor that sets the same properties in another order.
class P { constructor(b) { if (b) { this.x = 1; this.y = 2 } else { this.y = 3; this.x = 4 } } }
console.log(JSON.stringify(new P(true)), JSON.stringify(new P(false)), Object.keys(new P(false)).join());
