console.log("\u{10FFFE}".length, "\u{10FFFE}" === String.fromCodePoint(0x10FFFE), "\u{10FFFE}\ud800".length);
