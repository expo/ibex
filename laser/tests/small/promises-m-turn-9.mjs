const s = Date.now(); setTimeout(() => console.log("no"), 1).unref(); while (Date.now() - s < 5); await 1; console.log("end");
