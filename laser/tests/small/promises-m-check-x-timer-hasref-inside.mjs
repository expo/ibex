// Test: `this.hasRef()` inside `setTimeout` callback!
setTimeout(function () {
  console.log(this.hasRef());
}, 1);
