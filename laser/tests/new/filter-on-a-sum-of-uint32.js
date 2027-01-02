const a = new Uint32Array(999).map((_, i) => i * 4e6); let n = 0; for (let i = 0; i < 999; i++) if ((a[i] + a[i]) >>> 3 > 9e6 + .5) n += i; console.log(n)
