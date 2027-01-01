// finally() makes the function that gives the old value, and then reads `then` from a promise with a getter for it, which collects
class P extends Promise {
  get then() { const l = []; for (let i = 0; i < 9999; i++) l.push([i], () => i); return super.then; }
}
P.resolve("kept").finally(() => 1).then((x) => console.log(x));
