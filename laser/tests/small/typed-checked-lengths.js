const t = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, e.name); } };
for (const n of [2 ** 53 - 1, -1, 1.5, NaN]) {
  t("u8 " + n, () => new Uint8Array(n).length < 9); t("f64 " + n, () => new Float64Array(n).length < 9); t("buffer " + n, () => new ArrayBuffer(n).byteLength < 9);
  t("from " + n, () => Uint8Array.from({ length: n }).length < 9); t("from f64 " + n, () => Float64Array.from({ length: n }, (x, i) => i).length < 9); t("like " + n, () => new Int16Array({ length: n }).length < 9);
}
