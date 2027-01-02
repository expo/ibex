// A getter that all objects inherit can change an object that is otherwise only read from.
const State = { A: 1, B: 2 }
Object.defineProperty(Object.prototype, 'touch', { configurable: true, get() { this.A = 7; return 3 } })
function read() { const x = State.touch; return [x, State.A, State.B] }
console.log(read().join())
delete Object.prototype.touch
console.log(State.touch, State.A)
