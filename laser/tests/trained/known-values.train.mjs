function trueBit(r) { return r.ok === true ? 1 : 9; }
function word(r) { return r.tag === "red" ? 1 : 9; }
function num(r) { return r.level === 5 ? 1 : 9; }
function fun(r) { return r.f === num ? 1 : 9; }
function run(last) {
  const a={ok:true, tag:"red", level:5, f:num};
  let x=0,y=0,z=0,q=0;
  for(let i=0;i<1200;i++) {
    x+=trueBit(a);y+=word(a);z+=num(a);q+=fun(a);
    if(i===last) { a.ok=8; a.tag=17; a.level="cold"; a.f=41; }
  }
  console.log(x,y,z,q);
}
run(1199);
