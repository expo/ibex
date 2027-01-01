console.log("start"); const p = []; let r; const q = new Promise((x) => { r = x; }); for (;;) q.then(() => 1);
