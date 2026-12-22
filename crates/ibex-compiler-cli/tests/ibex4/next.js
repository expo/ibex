function score(a,b,c,d,e) { return Math.log(a+b)*c.d+d+e; }
function visit(rows,other,options,fn,index){
  let result=0, calls=0;
  for (const key of rows.keys()) {
    const x=rows.get(key);
    const y=other.get(key);
    const v=fn(x,y[index],options,key,index);
    result+=v;
    ++calls;
  }
  return [result,calls];
}
let rows=new Map(), other=new Map(), count=0;
for(let i=0;i<80;i++){rows.set(i,i+1);other.set(i,[i+3]);}
const out=[visit(rows,other,{d:2},score,0)];
out.push(visit(rows,other,{get d(){++count;return 3}},score,0));
out.push(visit(rows,other,{d:2},(x,y)=>x*y,0));
Object.defineProperty(other.get(3), "0",{get(){count++;return 99;}});
out.push(visit(rows,other,{d:2},score,0));
other.get=function(key){++count;if(key==7)throw "closed";return [key+5];};
try{visit(rows,other,{d:2},score,0)}catch(e){out.push(e)}
out.push(count);console.log(JSON.stringify(out));
