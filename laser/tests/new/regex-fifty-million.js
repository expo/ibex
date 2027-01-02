try { console.log(/^(?:a|ab)*$/.test("a".repeat(5e7))) } catch (e) { console.log(e.message) }
