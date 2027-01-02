// A Map iterator with a property of its own is printed without its entries and with another name.
const i = new Map([[1, 2]]).keys(); i.foo = 1;
console.log(i); console.log("end");
