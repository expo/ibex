//! @ref LLP 0037.000.000#3 — carry dense storage inside a read-only
//! transaction. The guest register can change, so each use compares
//! its current owner. Every selected element is read at its own PC.
use super::*;
use crate::pgo_feedback::{IcFeedbackKind as Kind, ValueFeedback as V};

#[derive(Default)]
pub(super) struct Slices {
    regs: BTreeSet<u8>,
    steps: BTreeMap<usize, String>,
}

impl Slices {
    pub(super) fn analyze(f: &FuncAnalysis, fb: &PgoFeedback, verify: bool) -> Self {
        let mut plan = Self::default();
        for (i, inst) in f.insts.iter().enumerate() {
            let pc = inst.pc;
            let data = fb.values.get(&(f.fn_id, pc as u32));
            if let GetById { obj, dst, ic, atom } = inst.op
                && fb.ic_kind(f.fn_id, ic) == Some(Kind::MonoOwnInline)
                && let Some(v) = data.filter(|v| v.first == V::PLAIN)
            {
                let get = Self::load(dst, v.result);
                let audit = if verify {
                    format!(
                        "uint64_t check; if (!tx_read(vm,v{obj},ic+{ic},{atom}u,&check)) __builtin_trap();"
                    )
                } else {
                    String::new()
                };
                let compare = if verify {
                    format!("if(check!=v{dst}) __builtin_trap();")
                } else {
                    String::new()
                };
                let code = format!(
                    "if ((v{obj}&PTAG_MASK)!=PTAG_OBJECT) return 0; \
                    const uint8_t *o=cage+(uint32_t)v{obj}; const PicEntry *p=ic[{ic}].entries; \
                    uint32_t header=rd_u32(o); \
                    if ((uint8_t)header!=CELL_OBJECT || !p->shape_id || p->shape_id!=rd_u32(o+OFF_HDR_EXTRA) || \
                        (uint8_t)p->kind_epoch!=PIC_OWN_INLINE || p->slot>=header>>16) return 0; \
                    {audit} uint32_t raw=rd_u32(o+OFF_OBJ_SLOTS+4u*p->slot); {get} {compare}"
                );
                plan.steps.insert(pc, code);
                continue;
            }
            let (obj, op) = match inst.op {
                CallBuiltin {
                    dst,
                    bid: 408,
                    base,
                    argc: 1,
                } => (
                    base,
                    format!(
                        "if(vm->fast_array_valid_epoch!=vm->proto_epoch) return 0; v{dst}=ETAG_TRUE;"
                    ),
                ),
                GetLength { obj, dst } if data.is_some_and(|v| v.first == V::ARRAY) => {
                    (obj, format!("v{dst}=f64_to_u64((double)length{obj});"))
                }
                GetByVal { obj, dst, key }
                    if let Some(values) = data.filter(|v| v.first == V::ARRAY)
                        && crate::ascii_decode::byte_compare(f, i).is_none() =>
                {
                    let get = Self::load(dst, values.result);
                    (
                        obj,
                        format!(
                            "if(v{key}>=f64_to_u64((double)length{obj})) return 0; \
                            uint32_t i=(uint32_t)u64_to_f64(v{key}); if((double)i!=u64_to_f64(v{key}))return 0; \
                            uint32_t raw=rd_u32(array{obj}+4u*(size_t)i); if(raw==SV_EMPTY)return 0; {get}"
                        ),
                    )
                }
                _ => continue,
            };
            plan.regs.insert(obj);
            let audit = if verify {
                format!(
                    "const uint8_t *s; uint32_t n; if(!vf_dense(vm,v{obj},&n,&s) || n!=length{obj} || s!=array{obj}) __builtin_trap();"
                )
            } else {
                String::new()
            };
            plan.steps.insert(pc,format!("if (!array{obj} || owner{obj}!=v{obj}) {{ if(!vf_dense(vm,v{obj},&length{obj},&array{obj})) return 0; owner{obj}=v{obj}; }} {audit} {op}"));
        }
        plan
    }

    fn load(dst: u8, result: u16) -> String {
        if result == V::OBJECT {
            format!("if (!raw || (raw&STAG_MASK)!=STAG_OBJECT) return 0; v{dst}=PTAG_OBJECT|raw;")
        } else {
            format!("v{dst}=unpack_sv(cage,raw);")
        }
    }

    pub(super) fn emit(&self, out: &mut String) {
        for r in &self.regs {
            writeln!(
                out,
                "    const uint8_t *array{r}=NULL; uint32_t length{r}=0; uint64_t owner{r}=0;"
            )
            .unwrap();
        }
    }

    pub(super) fn at(&self, pc: usize) -> Option<String> {
        self.steps.get(&pc).cloned()
    }
}
