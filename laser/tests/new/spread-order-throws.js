function go(fail){
 let events='';
 let seq={[Symbol.iterator](){
  events+='i';let done=false;
  return {next(){events+='n';if(fail)throw 42;if(done)return {done:true};done=true;return {value:1,done:false}}};
 }};
 function arg(n){events+=n;return n}
 function f(...xs){return xs.join(',')}
 let result;
 try{result=f(...seq,arg(2),arg(3))}catch(e){result=e}
 console.log(events,result)
}
go(false)
go(true)
