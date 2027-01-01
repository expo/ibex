// A function without captured variables is a new object each time that it is made.
const mk = () => () => 1; console.log("same function:", mk() === mk());
