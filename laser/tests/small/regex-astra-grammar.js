const p = x=>console.log(JSON.stringify(x));
for(const [a,f,t] of [
 ["(?<a>a)|(?<a>b)","d","b"],["(?<=([ab]+)([bc]+))$","d","abc"],
 ["(?<=(?<a>a+))b\\k<a>","d","aabaa"], ["(?=(a+))a*b\\1","d","baabac"],
 ["(?:a?|b){2,5}?a","d","aaa"],["((?=a)?){2,4}a","d","a"],
 ["(?:(a)|()|(b)){90,120}","d","aab"], ["(?=(?=(a+)))(?:b|\\1)","d","aa"],
 ["(?:(?=(b))a|b)+","d","bbb"],["(𐐀)\\1","diu","𐐀𐐨"],
 ["[\\q{abc|ab|a|}]+","dv","abcd"],["[[\\q{ab|a|bc}]--[a]]","dv","abcd"],
 ["[[a-z]&&[^b-d]]","iv","BbE"],["(?:\\W|\\w){2}","iu","ſK"],
 ["(?i:ab)(?-i:cd)","d","ABcd"], ["(?<\\u{10400}>a)\\k<𐐀>","du","aa"],
 ["(?<=x)😀(?!e)","du","x😀"], ["(?<__proto__>a)(?<constructor>b)","d","ab"],
 ["^a[^]*b$","u","a\n😀b"], ["(a)(?!(b))\\2","dy","a"]
]){
 try{
  const e=new RegExp(a,f), x=e.exec(t);
  p([a,x,x?.index,x?.groups,x?.indices,x?.indices?.groups,e.lastIndex,t.replace(e,"<$01$2>$<a>")]);
 }catch(e){p(e.message)}
}
for(const [a,f] of [["(?<a>x)(?<a>y)",""],["(",""],["\\\\","uv"],["a{2,1}","u"],["\\",""],["[]]","u"],["\\p{xyz}","u"],["[^\\q{aa}]","v"],["[a&&]","v"],["\\y","u"]]){
 try{p(new RegExp(a,f).source)}catch(e){p(e.message)}
}
for(const s of ["","/x\\/[/]","\\\n\n\u2029","😀a\udc00\t-[/]","a\x00 b"]){
 p([new RegExp(s).source,RegExp.escape(s)]);
}
const e=/(?<a>a)/d, m=e.exec("ba"); p([m.indices.groups.a===m.indices[1],Object.getPrototypeOf(m.groups)===null]);
for (let k=0;k<200;k++){const r=new RegExp("a|"+k,"g");if(!r.test("a"))throw Error(k)}
const n = "a".repeat(6000)+"b";
p(new RegExp("^(a|aa)+b$","d").exec(n).indices);
p(new RegExp("(?:ab){1000,1002}c").test("ab".repeat(1001)+"c"));
p(new RegExp("(a)".repeat(40),"d").exec("a".repeat(40)).indices[40]);
for(const [pattern,flags] of [["\\w+(?<x>abc)","dg"],["[^€]+(?=€)","gu"],["[0-9]\\w+","g"]]){
 const r=new RegExp(("-----"+pattern+"------").slice(5,-6),flags);
 const t=("_____abcdef123abc€xyz_________").slice(5,-9);
 p([t.match(r),t.search(r),t.split(r),t.replace(r,"$&/$1/$<x>"),Array.from(t.matchAll(r),m=>m.index)]);
}
