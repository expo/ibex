// Iterators are objects that can have properties.
const it = [1, 2].values(); it.foo = 1;
console.log(it.foo, it.next().value); console.log("end");
