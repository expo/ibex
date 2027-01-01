const t = setInterval(() => { console.log("once"); t.unref(); }, 5);
