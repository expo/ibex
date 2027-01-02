// how wide texts are in tables and in lists with columns
{ // Codes for terminals take no column
	console.table([{ ["\x1b[31mabc\x1b[0m"]: 1 }]);
}
{ // Control characters above 127
	console.table([{ ["a\u0080b"]: 1 }]);
	console.table([{ ["\u0080\u0081\u0082\u0083\u0084"]: 1 }]);
}
{ // Those below behind other characters
	console.table([{ ["é\n\n\nb"]: 1 }]);
	console.table([{ ["é\x7f\x7f\x7fb"]: 1 }]);
	console.table([{ ["\x7f\x7f\x7fb"]: 1 }]);
}
{ // Flags, and the first half of a Korean syllable without a second one
	console.table([{ ["X\u{1f1e6}\u{1f1fa}X"]: 1 }]);
	console.table([{ ["X\u1160X"]: 1 }]);
}
{ // Pieces of codes, marks and wide characters next to each other
	const names = ["\x1b[1;31mred\x1b[39m", "\x1b[", "\x1b[5", "\x1b[5;", "\x1b[5;x", "\x1b[12345m", "\x1b[1234;5;6:7H!", "\x1b(B!", "\x9b31m!", "\x1b]8;;http://a.b\x07link\x1b]8;;\x07", "\x1b]0;title\x1b\\!", "\x1b]0;title\x9c!", "\x1b]0;open", "\x1bQ", "\x1bS!", "\x1b\x1b[0m", "e\u0301", "\u09c7\u09be", "\u1100\u1161\u11a8", "가\u11a8", "\u2194\u0338", "©®™", "❤\ufe0f", "👍🏽", "👩\u200d👩\u200d👧", "\u{1f1e9}\u{1f1ea}", "か\u3099", "ｱＡ", "\xad\u200b", "\ud800x", "\u0344", "\uf900", "\uf870", "\u{e0041}"];
	for (const n of names) console.table([{ [n]: 1 }, [n]]); console.table(Object.fromEntries(names.map((n) => [n, { x: 1 }])));
	console.log(["日本", "a", "é", "👍", "\u{1f1e9}", "e\u0301", "가", "ab"]); console.log(["\x1b[31m", "\x9b", "\x7f", "\x80", "a", "b", "日"]); console.log(new Set(names)); console.log(Array.from({ length: 30 }, (_, i) => "\u1100\u1161".repeat(i % 4)));
}
