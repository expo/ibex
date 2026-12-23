// @ref LLP 0037.000#135 — a committed store precedes both leaf calls.
// Miss first in a later getter, then inside the indexed comparison.
let chunk=16;
function units(input, start, length) {
    let i=start;
    const end=i+length;
    const out=[];
    let text="";
    while (i<end) {
        const x=input[i++];
        if ((x&128)===0) out.push(x);
        else out.push(32);
        if (out.length>=chunk) {
            text+=String.fromCharCode(...out);
            out.length=0;
        }
    }
    if (out.length>0) text+=String.fromCharCode(...out);
    return text;
}
class Reader {
    constructor() {
        this.hits=0;
        this.watch={guard:0};
        this.rows=[{bytes:new Uint8Array([65,66]),value:"yes"}];
    }
    lookup(input, offset, count) {
        outer: for (const row of this.rows) {
            const bytes=row.bytes;
            for (let i=0;i<count;i++) {
                if (bytes[i]!==input[offset+i]) continue outer;
            }
            return row.value;
        }
        return null;
    }
    scan(input,count) {
        let result, i=0;
        while(i++<count) {
            this.hits++;
            result=this.lookup(input,0,2);
            if(result===null) result=units(input,0,2);
            this.watch.guard;
        }
        return result;
    }
}
const r=new Reader(), x=new Uint8Array([65,66]);
for(let i=0;i<3;i++){
    console.log(r.scan(x,2),r.hits);
    x[1]=i%2?66:67;
}
r.watch={get guard(){console.log("watch",r.hits);if(r.hits===8)throw 40}};
try {r.scan(x,3)} catch(e){console.log("caught",e,r.hits)}
r.watch={guard:0};
let seen=0;
Object.defineProperty(r.rows[0],"bytes",{get(){++seen;throw 97}});
try {r.scan(x,1)} catch(e){console.log("read",e,seen,r.hits)}
Object.defineProperty(r,"lookup",{value:function(){return "changed"}});
console.log(r.scan(x,1),r.hits);
