// A range that goes from -0 to 0 isn't exactly -0, so 1 / x can be either infinity.
function f(a) {
  let x = -a
  if (x === 0) x = 0
  if (x <= 0) return 1 / -x
  return 2
}
function g(a) {
  let x = -a
  if (x === 0) x = 0
  if (x <= 0) return 1 / x
  return 2
}
function h(a) {
  let x = -a
  if (x === 0) x = 0
  if (x <= 0) return 1 / (x * -1)
  return 2
}
const list = [0.5, 1.5, 0]
let sum = ""
for (let i = 0; i < 3; i++) sum += f(list[i] - 1.5) + " " + g(list[i] - 1.5) + " " + h(list[i] - 1.5) + " "
console.log(sum)
