// Source survives reordering, deletion, new equal strings and numeric keys.
// Duplicate members select the last token even if the holder's size is restored.
for (const tail of ["ö","語"]) {
  const text = '[0,{"\\"":"\\\\\\\"","7":-0,"2":12,"7":23e-1,"a":"\\u0061","b":"'+tail+'","n":1.0},0.5]';
  const log = [], saved = [];
  const parsed = JSON.parse(text, function(k,v,c) {
    if (k==="0") {
      const next=this[1];
      next.a=String.fromCharCode(97);
      delete next.b;
      next.c=4; next.extra=11;
    }
    if (k==="2" && !Array.isArray(this)) this.n=42;
    log.push([k, c.source]); saved.push(c);
    return v;
  });
  JSON.parse(JSON.stringify(parsed));
  console.log(JSON.stringify(parsed),JSON.stringify(log),saved.map(x=>x.source).join("|"));
}
