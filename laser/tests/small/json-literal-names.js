// Names that JSON has to escape, in objects whose form the compiler knows.
const o = { "\u001f": 1, "\ud800": 2, "\u200b\u200d": 3, "\u0301": 4, "é": 5, "€": 6, "😀": 7, "a\"b\\c": 8, "\n\t\u007f\u0080": 9, "it's": 10, "??=": 11, "%d": 12 };
console.log(JSON.stringify(o)); console.log(JSON.stringify([o, { ...o, x: "\u200b" }]).length);
