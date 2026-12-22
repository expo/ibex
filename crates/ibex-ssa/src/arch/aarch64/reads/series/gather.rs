//! @ref LLP 0037.000#53 — speculative indirect reads, all or none.
//! A chain of packed indices feeding interleaved numbers can be evaluated
//! in scratch registers. Nothing touches the ordinary allocation until
//! both views, every index and every loaded number have passed.
use super::*;

// x1..x6 are outside the allocator and private_view's scratch set.
// d16..d27 are scratch under AAPCS64. No call is allowed in the run.
const MAX: usize = 6;
const DATA: u32 = 16;

#[derive(Clone, Copy, PartialEq)]
enum Value {
    Row(u32),         // W register numbering starts at one
    Offset(u32, u32), // 2 * row + component
    Element(u32),     // D register
    Wrapped(ValId),   // existing unboxed input before the run
    Constant(u64),
}

struct Gather {
    start: usize,
    end: usize,
    rows: ValId,
    values: ValId,
    keys: Vec<ValId>,
    commit: Vec<(ValId, Value)>,
}

fn analyze(hir: &HirFunction, ids: &[InstId], start: usize) -> Option<Gather> {
    let HirOp::GetByVal {
        obj: rows,
        can_speculate: true,
        ..
    } = hir.insts[ids[start].0 as usize].op
    else {
        return None;
    };
    let mut values = None;
    let mut keys = Vec::new();
    let mut data = 0;
    let mut commit = Vec::new();
    for (offset, id) in ids[start..].iter().enumerate().take(96) {
        let inst = &hir.insts[id.0 as usize];
        if inst.dead {
            continue;
        }
        let local = |v| commit.iter().find_map(|&(k, x)| (v == k).then_some(x));
        let literal =
            |v, num: f64| matches!(hir.inst(v).op, HirOp::ConstF64(x) if x == num.to_bits());
        let value = match inst.op {
            HirOp::GetByVal {
                obj,
                key,
                can_speculate: true,
                ..
            } if obj == rows && values.is_none() && keys.len() < MAX => {
                let key = match local(key) {
                    None => key,
                    Some(Value::Wrapped(v)) => v,
                    _ => return None,
                };
                keys.push(key);
                Value::Row(keys.len() as u32)
            }
            HirOp::GetByVal {
                obj,
                key,
                can_speculate: true,
                ..
            } if obj != rows && keys.len() >= 3 => {
                if local(obj).is_some()
                    || *values.get_or_insert(obj) != obj
                    || local(key) != Some(Value::Offset(1 + data / 2, data % 2))
                {
                    return None;
                }
                data += 1;
                Value::Element(DATA + data - 1)
            }
            HirOp::BoxF64(x) => match local(x) {
                Some(Value::Constant(_)) => return None,
                known => known.unwrap_or(Value::Wrapped(x)),
            },
            HirOp::ConstTagged(x) | HirOp::ConstF64(x) => Value::Constant(x),
            HirOp::GuardNum { val, .. } => match local(val)? {
                row @ Value::Row(_) => row,
                _ => return None,
            },
            HirOp::F64Bin {
                op: NumBinOp::Mul,
                a,
                b,
            } => {
                let x = if literal(a, 2.0) {
                    b
                } else if literal(b, 2.0) {
                    a
                } else {
                    return None;
                };
                let Value::Row(reg) = local(x)? else {
                    return None;
                };
                Value::Offset(reg, 0)
            }
            HirOp::F64Bin {
                op: NumBinOp::Add,
                a,
                b,
            } => {
                let x = if literal(a, 1.0) {
                    b
                } else if literal(b, 1.0) {
                    a
                } else {
                    return None;
                };
                let Value::Offset(reg, 0) = local(x)? else {
                    return None;
                };
                Value::Offset(reg, 1)
            }
            _ => return None,
        };
        commit.push((inst.val, value));
        if data > 0 && data as usize == 2 * keys.len() {
            return Some(Gather {
                start,
                end: start + offset + 1,
                rows,
                values: values?,
                keys,
                commit,
            });
        }
    }
    None
}

impl Arm64Emitter<'_> {
    pub(in super::super::super) fn emit_gathers(
        &mut self,
        bi: usize,
        ids: &[InstId],
    ) -> Result<(), String> {
        let run = if ids.len() >= 9
            && self.views.shared
            && !ids
                .iter()
                .any(|id| matches!(self.hir.insts[id.0 as usize].op, HirOp::AllocObjBuf { .. }))
            && std::env::var_os("IBEX_AOT_NO_ARM_GATHER").is_none()
        {
            ids.iter()
                .enumerate()
                .filter(|(_, id)| !self.hir.insts[id.0 as usize].dead)
                .find_map(|(at, _)| {
                    let run = analyze(self.hir, ids, at)?;
                    // A scalar miss must not use a previous group's registers.
                    // Both descriptor probes can have overwritten them.
                    if Self::neighboring_reads(self.hir, run.rows, ids[..at].iter().rev()) != 0 {
                        return None;
                    }
                    let inputs = [run.rows, run.values];
                    if inputs.iter().chain(&run.keys).any(|&v| {
                        matches!(
                            self.lir.val_loc[v.0 as usize],
                            Loc::None | Loc::RematUpval(_)
                        )
                    }) {
                        return None;
                    }
                    Some(run)
                })
        } else {
            None
        };
        let Some(run) = run else {
            return self.emit_batches(bi, ids);
        };
        self.emit_range(bi, ids, 0..run.start)?;
        let slow = self.buf.new_label();
        let join = self.buf.new_label();
        self.load_gp(X_SCR0, run.rows);
        self.private_view(slow);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.cmp_w_imm(KIND, UINT);
        a.b_cond(ArmCond::Ne, slow);
        for (at, &key) in run.keys.iter().enumerate() {
            self.load_fp(D_SCR0, key);
            self.check_index(slow);
            Arm64Asm::new(&mut self.buf).ldr_w_scaled(1 + at as u32, BASE, X_SCR3);
        }
        self.load_gp(X_SCR0, run.values);
        self.private_view(slow);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.cmp_w_imm(KIND, FLOAT);
        a.b_cond(ArmCond::Ne, slow);
        // Check the row, before doubling, against complete pairs.
        a.lsr_w_imm(LEN, LEN, 1);
        for lane in 0..run.keys.len() as u32 {
            a.cmp_w(lane + 1, LEN);
            a.b_cond(ArmCond::Cs, slow);
            a.add_x_lsl(X_SCR0, BASE, lane + 1, 4);
            let d = DATA + 2 * lane;
            a.ldp_d(d, d + 1, X_SCR0);
            a.fcmp_d(d, d);
            a.b_cond(ArmCond::Vs, slow);
            a.fcmp_d(d + 1, d + 1);
            a.b_cond(ArmCond::Vs, slow);
        }
        // End the descriptor lifetime even if the scalar emitter sees
        // a longer group than this run.
        a.mov_w(LEN, X_ZR);
        // Entry recovery makes all intermediate exits unreachable on
        // this path. Rebuild the last value in each physical location
        // before joining the ordinary continuation and its recovery maps.
        for (at, &(dst, value)) in run.commit.iter().enumerate() {
            let loc = self.lir.val_loc[dst.0 as usize];
            if loc == Loc::None
                || run.commit[at + 1..]
                    .iter()
                    .any(|(other, _)| self.lir.val_loc[other.0 as usize] == loc)
            {
                continue;
            }
            match value {
                Value::Constant(bits) => {
                    Arm64Asm::new(&mut self.buf).mov_imm64(X_SCR0, bits);
                    self.store_gp(dst, X_SCR0);
                }
                Value::Wrapped(x) => {
                    self.materialize_val_to_scr0(x);
                    self.store_gp(dst, X_SCR0);
                }
                Value::Row(reg) => {
                    Arm64Asm::new(&mut self.buf).ucvtf_d_w(D_SCR0, reg);
                    self.store_fp(dst, D_SCR0);
                }
                Value::Offset(reg, add) => {
                    let mut a = Arm64Asm::new(&mut self.buf);
                    a.add_w(X_SCR0, reg, reg);
                    if add != 0 {
                        a.add_w_imm(X_SCR0, X_SCR0, add);
                    }
                    a.ucvtf_d_w(D_SCR0, X_SCR0);
                    self.store_fp(dst, D_SCR0);
                }
                Value::Element(d) => self.store_fp(dst, d),
            }
        }
        Arm64Asm::new(&mut self.buf).b(join);
        self.buf.bind(slow);
        self.last_store = None;
        self.emit_range(bi, ids, run.start..run.end)?;
        self.buf.bind(join);
        self.last_store = None;
        self.emit_range(bi, ids, run.end..ids.len())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{compile, count};
    use super::*;

    #[test]
    fn paired_read_requires_the_whole_dataflow() {
        let source = r#"function read(f,t,p,i,j,k,l) {
            const a=t[i],b=t[j],c=t[k],d=t[l];
            return f(p[2*a],p[2*a+1],p[2*b],p[2*b+1],p[2*c],p[2*c+1],p[2*d],p[2*d+1]);
        }"#;
        let pairs = |src: &str| count(&compile(src).bytes, |a| a.ldp_d(16, 17, X_SCR0));
        assert_eq!(
            pairs(source) > 0,
            std::env::var_os("IBEX_AOT_NO_ARM_GATHER").is_none()
                && std::env::var_os("IBEX_AOT_NO_ARM_SHARED_VIEWS").is_none()
        );
        assert_eq!(pairs(&source.replace("2*b+1", "2*b+2")), 0);
        assert_eq!(pairs(&source.replace("return f", "t[k]=b; return f")), 0);
        assert_eq!(pairs(&source.replace("2*d+1", "2*c+1")), 0);
    }

    #[test]
    fn only_a_unique_checked_method_gets_a_shared_reservation() {
        let source = r#"function link(m,arr,i,j,k,x,y,z) {
            m.put(i,x); m.put(j,arr[k]); m.put(y,z);
            return arr[j];
        }
        class Links{put(a,b){this.data[a]=b; if(b!==-1)this.data[b]=a;}}"#;
        let batches = |src: &str| count(&compile(src).bytes, |a| a.subs_w_imm(6, 6, 3));
        let enabled = std::env::var_os("IBEX_AOT_NO_ARM_BATCH").is_none()
            && std::env::var_os("IBEX_AOT_NO_ARM_PROFILE_CALLS").is_none()
            && std::env::var("IBEX_AOT_ARM_STORE_CALLS").as_deref() != Ok("0");
        assert_eq!(batches(source) > 0, enabled);
        assert_eq!(batches(&source.replace("m.put(i,x)", "arr[i]=x")), 0);
        assert_eq!(batches(&source.replace("b!==-1", "b!==a")), 0);
        assert_eq!(
            batches(&format!(
                "{source} class More{{put(a,b){{this.data[a]=b;}}}}"
            )),
            0
        );
    }
}
