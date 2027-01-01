function show(a,b) {
  let seq="";
  function option(v,k) {
    seq+="g"+k;
    if (v===undefined) return undefined;
    if (v==="read") throw new Error("read");
    return {valueOf() {
      seq+="v"+k;
      if (v==="convert") throw new Error("convert");
      return v;
    }};
  }
  const opt={get minimumFractionDigits(){return option(a,"a")},get maximumFractionDigits(){return option(b,"b")}};
  try {console.log((1234.5).toLocaleString("en-US",opt),seq);}
  catch (e) {console.log(e.name,e.message,seq);}
}
show(2,4); show(3,2); show(1.8,1.2); show("convert","read");
show(undefined,1); show(2.9,undefined); show(0,"2");
show(4,undefined); show(0,0); show(100,100); show("read","convert");
show("convert",2); show(2,"convert");
show(-1,2); show(0,101); show(0,100.5); show(-0.1,2); show(NaN,0);
show(Infinity,1); show(0,-Infinity); show(1n,2); show(false,null);
