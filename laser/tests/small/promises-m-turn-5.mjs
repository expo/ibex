// Immediates run together, whether they keep the program running or not.
const t = x => () => console.log(x); setImmediate(t(1)); setImmediate(t(2)).unref(); setImmediate(() => { console.log(3); setImmediate(t("no")).unref(); }).unref(); setTimeout(t("no"), 50).unref();
