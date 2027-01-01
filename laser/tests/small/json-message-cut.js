// A message of the runtime that is cut in the middle of a character should lose its end, not all of it.
try { null["xx" + "😀".repeat(20)]; } catch (e) { console.log(e.message.startsWith("Cannot read properties of null")); }
