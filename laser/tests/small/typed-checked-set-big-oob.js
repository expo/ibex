try { new Int32Array(2).set(new BigInt64Array(5), 0); console.log('ok'); } catch (e) { console.log(e.name); }
