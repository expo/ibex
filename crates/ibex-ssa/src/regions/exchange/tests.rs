//! A four-way ring and a different predicate exercise the dataflow proof.
use crate::{
    CompileConfig, arch::TargetArch, build::BuildConfig, compile_function_detailed,
    snapshot::FeedbackSnapshot,
};
use ibex_compile::{CompileOptions, compile_source};

const WALK: &str = r#"
const spare=new Uint32Array(9);
function swap(ax,ay,bx,by,cx,cy,dx,dy){
    const p=ax-dx,q=ay-dy,r=bx-dx,s=by-dy; const u=cx-dx,v=cy-dy;return (p*s-q*r)*(u*u+v*v)+(p*q+r*s)*(p*q-r*s)+(p*p-q*q)*(r*r-s*s)<0;
}
class Ring {
    walk(pos) {
        const {rows, links, xy} = this;
        let n=0, prev=0;
        while(true){
            const mate=links[pos], left=pos-pos%4;
            prev=left+(pos+3)%4;
            if(mate===-1){
                if(n===0) break;
                pos=spare[--n];
                continue;
            }
            const right=mate-mate%4, next=left+(pos+1)%4, back=right+(mate+3)%4;
            const u=rows[prev], v=rows[pos], w=rows[next], z=rows[back];
            const ok=swap(xy[2*u],xy[2*u+1],xy[2*v],xy[2*v+1],
                          xy[2*w],xy[2*w+1],xy[2*z],xy[2*z+1]);
            if(ok){
                rows[pos]=z;
                rows[mate]=u;
                const to=links[back];
                if(to===-1) this.repair();
                this.connect(pos,to);
                this.connect(mate,links[prev]);
                this.connect(prev,back);
                const pending=right+(mate+1)%4;
                if(n<spare.length) spare[n++]=pending;
            }else{
                if(n===0) break;
                pos=spare[--n];
            }
        }
        return prev;
    }
    connect(x,y){
        this.links[x]=y;
        if(y!==-1) this.links[y]=x;
    }
}
"#;

fn stride(source: &str, count_blocks: bool) -> Option<u32> {
    let bytes = compile_source(
        &format!("function create(){{{source}}}"),
        &CompileOptions::default(),
    )
    .unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let id = (0..view.header.num_functions)
        .find(|&i| {
            view.function_meta(i)
                .is_some_and(|m| m.num_params == 1 && m.code_len > 300)
        })
        .unwrap();
    let cfg = CompileConfig {
        target: TargetArch::Aarch64,
        build: BuildConfig {
            skip_profitability: true,
            ..Default::default()
        },
        count_blocks,
        verify_always: true,
        ..Default::default()
    };
    let (_, lir, _) =
        compile_function_detailed(&view, id, &FeedbackSnapshot::default(), cfg).unwrap();
    lir.exchange.map(|p| p.stride)
}

#[test]
fn guard_every_operand_and_the_skipped_effects() {
    let enabled = std::env::var_os("IBEX_AOT_NO_ARM_EXCHANGE").is_none()
        && std::env::var_os("IBEX_AOT_NO_ARM_PROFILE_CALLS").is_none()
        && std::env::var("IBEX_AOT_ARM_STORE_CALLS").as_deref() != Ok("0")
        && std::env::var("IBEX_SSA_NO_OPT").as_deref() != Ok("1");
    assert_eq!(stride(WALK, false), enabled.then_some(4));
    assert_eq!(stride(WALK, true), None);
    for (before, after) in [
        ("pos+3", "pos+2"),
        ("2*w+1", "2*u+1"),
        ("rows[mate]=u", "rows[mate]=z"),
        ("links[prev]", "links[back]"),
        ("this.connect(prev,back)", "this.connect(back,prev)"),
        ("spare[n++]=pending", "spare[n++]=mate"),
        ("return prev", "return pos"),
        ("y!==-1", "y!==-2"),
        ("return (p*s", "spare[0]=p;return (p*s"),
        ("if(ok){", "if(ok){this.poke();"),
    ] {
        assert!(WALK.contains(before));
        assert_eq!(stride(&WALK.replace(before, after), false), None, "{after}");
    }
}
