const a = new Float64Array(999).map((_, i) => i / 7); let n = 0; for (let i = 0; i < 999; i++) if (Math.ceil(a[i]) > 50) n += i; console.log(n)
