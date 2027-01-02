console.log("start"); let s = "a".repeat(5e6); let n = 0; for (;;) { n += s.split("").reverse().join("").length; }
