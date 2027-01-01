try { (1).toLocaleString("en", { get maximumFractionDigits() { throw 1 } }) } catch (e) { console.log(e) }
