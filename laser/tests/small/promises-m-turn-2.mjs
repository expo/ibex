// What is due gets its turn beside the last timer that keeps the program running, before it or behind it.
const s = Date.now(), t = x => () => console.log(x); setTimeout(t("a"), 1).unref(); setTimeout(t("b"), 1); setTimeout(t("c"), 1).unref(); setTimeout(t("d"), 2).unref(); while (Date.now() - s < 10);
