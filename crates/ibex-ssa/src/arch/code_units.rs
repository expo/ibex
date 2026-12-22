//! @ref LLP 0032.003#2.3 — verify the entire path from a byte view to a string.
use crate::abi::C_BID_BIGINT_STEP;
use ibex_aot::{
    analyze::Inst,
    byte_proof::{self, Collect},
};
use ibex_bc::decode::{DecodedInst, DecodedOp as Op};
use ibex_bc::format::{FunctionMeta, ModuleView};
use ibex_vm::builtin_ids::BuiltinId;

pub(crate) fn candidate(code: &[DecodedInst]) -> bool {
    code.len() >= 16
        && code.iter().take(5).any(|d| matches!(d.op, Op::NewArrayWithBuffer { .. }))
        && code.iter().rev().take(8).any(|d| {
            matches!(d.op, Op::CallBuiltin { bid, argc: 2, .. } if bid == BuiltinId::ArrayAppendIterable as u16)
        })
}

const _: () = assert!(C_BID_BIGINT_STEP == byte_proof::C_BID_BIGINT_STEP);
pub(crate) fn select(
    view: &ModuleView<'_>,
    meta: &FunctionMeta,
    code: &[DecodedInst],
) -> Option<Collect> {
    let body = code
        .iter()
        .map(|d| Inst {
            pc: d.pc,
            len: d.len,
            op: d.op,
        })
        .collect::<Vec<_>>();
    byte_proof::select(view, meta, &body)
}

pub(crate) fn emit(
    view: &ModuleView<'_>,
    meta: &FunctionMeta,
    code: &[DecodedInst],
) -> Option<Vec<u8>> {
    #[cfg(feature = "jit")]
    if std::env::var_os("IBEX_JIT_NO_CODE_UNITS").is_some() {
        return None;
    }
    use super::{CodeBuf, aarch64_enc::Arm64Asm};
    use ibex_vm::jit_rt::JitHelperId;

    if meta.flags != 0 || meta.exc_count != 0 || !candidate(code) {
        return None;
    }
    let p = select(view, meta, code)?;
    // Only the intrinsic spread form bypasses the observable .apply lookup.
    if p.apply.is_some()
        || [p.global, p.method, p.push]
            .iter()
            .any(|s| u16::from(s.ic) >= meta.num_ics)
    {
        return None;
    }
    let (slot, kind) = match p.limit {
        None => (0, 0),
        Some((i, cell)) => (i, if cell { 2 } else { 1 }),
    };
    let mut buf = CodeBuf::new();
    let mut a = Arm64Asm::new(&mut buf);
    a.mov_imm64(
        3,
        u64::from_le_bytes([
            p.source,
            p.start,
            p.count,
            slot,
            kind,
            u8::from(p.ascii),
            0,
            0,
        ]),
    );
    a.mov_imm64(
        4,
        u64::from(p.push.atom) | u64::from(p.global.atom) << 16 | u64::from(p.method.atom) << 32,
    );
    a.ldr_x(16, 0, crate::abi::VM_OFF_JIT_HELPERS as u32);
    a.ldr_x(16, 16, JitHelperId::ByteString as u32 * 8);
    a.buf.emit_u32(0xd61f_0200); // br x16
    #[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
    EMITTED.set(true);
    Some(buf.finish().ok()?.0)
}

#[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
thread_local! {
    pub(crate) static EMITTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(all(test, feature = "jit"))]
pub(crate) const CHUNKED: &str = r#"
    let batch=16;
    function decode(input, pos, len) {
        let i=pos;
        const end=i+len;
        const out=[];
        let text="";
        while(i<end) {
            const x=input[i++];
            if((x & 128)===0) out.push(x);
            else out.push(32);
            if(out.length>=batch) {
                text+=String.fromCharCode(...out);
                out.length=0;
            }
        }
        if(out.length>0) text+=String.fromCharCode(...out);
        return text;
    }
    const bytes=new Uint8Array([99,3,72,101,108,108,111,255]).subarray(1);
    for(let k=0;k<5;k++)print(decode(bytes,1,5));
    print(decode(bytes,3,4),decode(bytes,0,0));
    batch=3;
    print(decode(bytes,1,5));
    batch={valueOf(){print("limit");return 2;}};
    print(decode(bytes,1,5));
"#;

#[cfg(all(test, feature = "jit"))]
pub(crate) fn lookup_cases() -> impl Iterator<Item = String> {
    let warm = r#"
        function build(input, pos, len) {
            let i=pos;
            const end=i+len;
            const out=[];
            while(i<end) {
                const x=input[i++];
                out.push(x);
            }
            return String.fromCharCode(...out);
        }
        const bytes=new Uint8Array([99,72,0,233,10,255]);
        for(let k=0;k<5;k++)print(build(bytes,1,5));
    "#;
    [
        r#"print(build(bytes,-1,2),build(bytes,0.5,2),build(bytes,4,4),
           build(new Uint16Array([456,1234]),0,2));"#,
        r#"const old=String.fromCharCode;
           Object.defineProperty(String,"fromCharCode",{get(){ print("from");return old; }});
           print(build(bytes,1,3));"#,
        r#"String.fromCharCode.apply=function(_,a){print(a.length);return "changed";};
           print(build(bytes,1,3));"#,
        r#"Object.defineProperty(String.fromCharCode,"apply",{get(){throw "read apply";}});
           Reflect.apply=function(){throw "read Reflect.apply";};
           print(build(bytes,1,3));"#,
        r#"Array.prototype[Symbol.iterator]=function*(){ print("iter"); yield 87; };
           print(build(bytes,1,3));"#,
        r#"Array.prototype.push=function(x){this[this.length]=x+1;print(x);};
           print(build(bytes,1,3));"#,
        r#"String.fromCharCode = () => "swapped"; print(build(bytes,1,3));"#,
        r#"const alternate = {fromCharCode() {return this === alternate;}};
           globalThis.String = alternate; print(build(bytes,1,3));"#,
    ]
    .into_iter()
    .map(move |tail| format!("{warm}{tail}"))
}
