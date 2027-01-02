function run(fail) {
 let s='';
 function mark(){s+='m';return 9}
 const it={[Symbol.iterator](){
  s+='i';let i=0;
  return {next(){s+='n';if(fail)throw 42;return ++i===1?{value:3,done:false}:{done:true}}}
 }};
 function sink(x,y){s+='c';return x+y}
 try { console.log('return', sink(...it,mark()),s) }
 catch(e) { console.log('throw',e,s) }
 const a=[1,2];
 function mutate(){a[0]=7;return 3}
 console.log('value',sink(...a,mutate()))
}
run(false);run(true)
