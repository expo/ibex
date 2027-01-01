const a = new Int32Array(999).map((_, i) => i * 3), b = a.map(x => x ^ 5); let n = 0; for (let i = 0; i < 999; i++) { const d = a[i] - b[i]; if (a[i] > 99) n += d } console.log(n)
