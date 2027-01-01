// Two big integers that the program writes down in different ways, and none that it computes.
const eq = (x, y) => x === y, id = o => o.id;
console.log(eq(5n, 0x5n), eq(5n, 6n), eq(5n, 5n), eq(id({ id: 0b101n }), id({ id: 0o5n })), eq(5n, 5));
