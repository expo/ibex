const l = [1,2,3,4,5]; console.log(l.map(x=>x*2), l.filter(x=>x&1), l.reduce((a,b)=>a+b), l.slice(1,3), l.concat([6,7],8,"x"), l.toReversed(), l.with(1,9), l.toSpliced(1,2,"a","b","c"));
console.log([3,1,2].sort(), [10,9,1].sort(), ["b","a","ab",""].sort(), [3,1,2].sort((a,b)=>b-a), [5,,undefined,1].sort());
console.log([1,[2,[3,[4]]]].flat(), [1,[2,[3,[4]]]].flat(Infinity), [1,2].flatMap(x=>[x,x]), Array.from("héy"), Array.from({length:3},(_, i)=>i*i), Array.of(1,2), new Array(3), new Array(3,4));
const q=[1,2,3]; q.push(4,5); console.log(q.pop(), q.shift(), q, q.unshift(0,1), q, q.splice(1,2,"x"), q, q.reverse(), q.fill(7,1,2), q.copyWithin(0,1));
console.log([1,2,3].join("-"), ["a",null,undefined,"b"].join(), [1.5,-2,1e21,NaN].join("/"), String([1,[2,[3]]]), [1,2,3].indexOf(2), [1,NaN].includes(NaN), [1,2,1].lastIndexOf(1), ["a","bcdefghijkl"].indexOf("bcdefghijk"+"l"));
console.log([1,2,3].find(x=>x>1),[1,2,3].findLast(x=>x>1),[1,2,3].findIndex(x=>x>1),[1,2,3].findLastIndex(x=>x>5),[1,2].some(x=>x>1),[1,2].every(x=>x>1), [..."ab"].entries().next(), [1,2,3].at(-1), [1234.5,2].toLocaleString());
