# Reproduce budget failures in stepped contour generation

**Status:** Closed
**Resolution:** Direct forEach callbacks resume on the guest stack. The contour replay matches Node and 7,994,804 ticks with 503, 1,000 and 65,536 tick grants in C11 and empty SSA on both hosts.
**Systems:** VM, AOT, Fuel
**Author:** Codex
**Date:** 2026-12-22

At `4101e7de`, bundle the following ES module against `d3-contour@4.0.2`
with `esbuild --bundle --format=esm --platform=neutral --target=es2022 --main-fields=module,main`.
Compile with `ibex3c --aot` and run with `--print-fuel`. The ordinary
executable and `--step-fuel 20000000` return all twelve Node results
with 7,994,804 fuel. A slice of 1,000 ends with execution budget
exceeded after 126 pauses. At 65,536 it fails after one pause.
Both behaviors persist with the indexed caller and initializer enabled.
Check the first failing boundary and compare the interrupted call to
uninterrupted execution before expanding loop selection in this guest.

```js
import {contours} from 'd3-contour';
// Six elevation bands over a clipped integer raster with missing points.
function bench(pass) {
 const w=144,h=112,data=new Int32Array(w*h);
 for(let y=0;y<h;y++)for(let x=0;x<w;x++){
   const a=x-72,b=y-56;
   if(a*a*4+b*b*7>18100)continue;
   data[x+w*y]=180-((a*a+b*b)>>5)+((x*37+y*13+pass)%21);
 }
 const levels=contours().size([w,h]).thresholds([15,45,75,105,135,165])(data);
 let rings=0,points=0,sum=0;
 for (const band of levels)for(const poly of band.coordinates)for(const ring of poly) {
  rings++;points+=ring.length;
  for(const p of ring)sum=(sum+Math.round(p[0]*16)+Math.round(p[1]*16)*31)|0;
 }
 return [rings,points,sum];
}
const clock=typeof __ibex_now_ms==='function'?__ibex_now_ms:()=>performance.now(),times=[],answers=[];
for(let i=0;i<12;i++){const start=clock();answers.push(bench(i));times.push(clock()-start);}
console.log(JSON.stringify([answers,times]));

```
