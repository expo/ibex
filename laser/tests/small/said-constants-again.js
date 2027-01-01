// Constants that end up beside each other in programs written as Laser, which refuses a question with a known answer
const z = [3, -1, 0][Math.floor(2)];
console.log(Math.max(0, 1, z), Math.min(0, 1, z), Math.max(5, 5, 2, z), Math.min(-3, 7, -3), Math.max(-1, -2), Object.is(Math.max(-0, 0), 0), Object.is(Math.min(0, -0), -0), Math.max(1.5, 2, z), Math.max(), Math.min(1, NaN));
console.log((0 | Object) < (0 | Object), (0 | Object) <= (0 | Object), (0 | Object) > (0 | Object), (0 | Object) >= (0 | Object), (0 | Object) === (0 | Object), (null | 0) < (undefined | 0));
