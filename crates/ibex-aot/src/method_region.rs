//! @ref LLP 0004#bounded-prototype-method-chains-2026-12-12 — version a loop
//! and its acyclic method graph together. No runtime shape ID enters the binary.
use super::*;
use crate::emit::emit_call::method_wrapper::method_atom_within;
use std::collections::BTreeSet;

// Every field in a receiver layout shares one live shape. Slot numbers
// are resolved at loop entry, never embedded from a training run.
struct ReceiverLayout {
    index: usize,
    receiver: u8,
    fields: BTreeMap<u16, (bool, u8)>,
}

#[derive(Default)]
pub(super) struct Region {
    pub(super) root: u32,
    pub(super) fixed_globals: bool,
    fixed_methods: BTreeSet<u16>,
    carried: BTreeMap<u16, usize>,
    owner_calls: BTreeMap<usize, u32>,
    loaded: BTreeMap<(u32, usize), usize>,
    direct: BTreeMap<(u32, usize), usize>,
    top: usize,
    pub(super) receiver: u8,
    order: Vec<u32>,
    costs: BTreeMap<u32, usize>,
    layouts: BTreeMap<u32, ReceiverLayout>,
    owners: BTreeMap<u32, u8>,
    slots: BTreeMap<u16, (u32, u8, usize)>,
    globals: BTreeMap<(u32, u8), usize>,
    edges: BTreeMap<(u32, usize), Vec<u32>>,
    bindings: BTreeMap<(u32, u8), usize>,
    /// Closed-world predictions: field atom -> slot, global site -> value, and other field
    /// sites -> (index of their shape in `owner.ps`, slot).
    pred: BTreeMap<u16, u32>,
    consts: BTreeMap<(u32, u8), u32>,
    psites: BTreeMap<(u32, u8), (usize, u32)>,
}

fn plan(
    f: &FuncAnalysis,
    methods: &BTreeMap<u16, Vec<u32>>,
    all: &[Option<FuncAnalysis>],
) -> Option<Region> {
    if !enabled(methods) || !f.has_loops || !eligible(f) || f.meta.num_params != 0 {
        return None;
    }
    // One loop-carried register, with the original continuation taking
    // over at the header on any failed iteration.
    let [.., tail, exit] = &f.insts[..] else {
        return None;
    };
    let JNotNullish { target, .. } = tail.op else {
        return None;
    };
    let top = *f.pc_to_idx.get(&target)?;
    let [first, ..] = &f.insts[..top] else {
        return None;
    };
    let LoadThis(receiver) = first.op else {
        return None;
    };
    if !matches!(exit.op, RetUndef)
        || top + 2 >= f.insts.len()
        || !f.live_in[top].iter().eq([receiver])
        || f.insts[1..].iter().any(|i| {
            crate::analyze::op_use_def(i.op, f.meta.num_regs)
                .1
                .contains(receiver)
        })
    {
        return None;
    }
    let has_nested_call = f.insts[top..].iter().any(|i| {
        let atom = match i.op {
            CallProp0 { atom, .. } | CallProp1 { atom, .. } | CallProp2 { atom, .. } => atom,
            _ => return false,
        };
        methods.get(&atom).is_some_and(|ids| {
            ids.iter().any(|&id| {
                all[id as usize]
                    .as_ref()
                    .is_some_and(|a| eligible(a) && !a.is_fast_leaf)
            })
        })
    });
    if !has_nested_call {
        return None;
    }
    let mut r = Region {
        root: f.fn_id,
        top,
        receiver,
        ..Default::default()
    };
    r.visit(f, methods, all, &mut BTreeSet::new())?;
    r.bind_receivers(all);
    Some(r)
}

impl Region {
    // A region has only named own stores and dense element overwrites.
    // Prove disjointness by spelling, since two pool indices can alias.
    // Leave either class of lookup live if its proof fails.
    fn invariant_names(&mut self, all: &[Option<FuncAnalysis>], view: &ibex_bc::ModuleView<'_>) {
        let name = |atom: u16| {
            let entry = view.string_entry(u32::from(atom))?;
            (!entry.is_two_byte && entry.raw.is_ascii()).then_some(entry.raw)
        };
        let mut writes = BTreeSet::new();
        let mut globals = BTreeSet::new();
        let mut methods = BTreeSet::new();
        for &id in &self.order {
            let f = all[id as usize].as_ref().unwrap();
            for inst in &f.insts[self.start(id)..] {
                match inst.op {
                    PutById { atom, .. } => {
                        let Some(key) = name(atom) else { return };
                        writes.insert(key);
                    }
                    GetGlobalById { atom, .. } => {
                        globals.insert(atom);
                    }
                    GetById { atom, .. }
                    | CallProp0 { atom, .. }
                    | CallProp1 { atom, .. }
                    | CallProp2 { atom, .. } => {
                        methods.insert(atom);
                    }
                    _ => {}
                }
            }
        }
        let stable = |atom| name(atom).is_some_and(|key| !writes.contains(key));
        self.fixed_globals = globals.into_iter().all(stable);
        self.fixed_methods = methods.into_iter().filter(|&atom| stable(atom)).collect();
    }

    // @ref LLP 0024#10-closed-world-region-layouts-2026-12-13 — every prediction is checked at entry
    fn closed_world(
        &mut self,
        all: &[Option<FuncAnalysis>],
        view: &ibex_bc::ModuleView<'_>,
        slots: &BTreeMap<&[u8], u32>,
        consts: &BTreeMap<&[u8], u32>,
    ) {
        let name = |atom: u16| view.string_entry(u32::from(atom)).filter(|e| !e.is_two_byte).map(|e| e.raw);
        for &id in &self.order {
            let f = all[id as usize].as_ref().unwrap();
            // Fields of the checked receiver or owner have their own lowering.
            let own = self.layouts.get(&id).map(|l| l.receiver).or_else(|| self.owners.get(&id).copied());
            for (i, inst) in f.insts.iter().enumerate().skip(self.start(id)) {
                match inst.op {
                    GetById { atom, ic, obj, dst } | PutById { atom, ic, obj, val: dst } => {
                        let Some(&slot) = name(atom).and_then(|n| slots.get(n)) else { continue };
                        self.pred.insert(atom, slot);
                        if own == Some(obj) || (matches!(inst.op, GetById { .. }) && super::loaded_callee(f, i, dst)) {
                            continue;
                        }
                        let q = self.psites.len();
                        if q < 32 {
                            self.psites.entry((id, ic)).or_insert((q, slot));
                        }
                    }
                    GetGlobalById { atom, ic, .. } if self.fixed_globals => {
                        if let Some(&sv) = name(atom).and_then(|n| consts.get(n)) {
                            self.consts.insert((id, ic), sv);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub(super) fn is_loaded(&self, id: u32, i: usize) -> bool {
        self.loaded.contains_key(&(id, i))
    }

    pub(super) fn site(&self, id: u32, ic: u8) -> Option<(usize, u32)> {
        self.psites.get(&(id, ic)).copied()
    }

    // A loop-carried field can remain local only when all uses across the
    // graph go through the checked owner. Distinct indices may alias.
    fn promote_owner(&mut self, all: &[Option<FuncAnalysis>], view: &ibex_bc::ModuleView<'_>) {
        let root = all[self.root as usize].as_ref().unwrap();
        let name = |atom: u16| {
            let e = view.string_entry(atom.into())?;
            (!e.is_two_byte && e.raw.is_ascii()).then_some(e.raw)
        };
        'field: for inst in &root.insts[self.top..] {
            let PutById { obj, atom, .. } = inst.op else {
                continue;
            };
            if obj != self.receiver
                || !self.slots.contains_key(&atom)
                || self.carried.contains_key(&atom)
            {
                continue;
            }
            let Some(key) = name(atom) else { continue };
            for &id in &self.order {
                let f = all[id as usize].as_ref().unwrap();
                for (i, op) in f.insts.iter().enumerate().skip(self.start(id)) {
                    let other = match op.op {
                        GetById { atom, .. }
                        | PutById { atom, .. }
                        | GetGlobalById { atom, .. }
                        | CallProp0 { atom, .. }
                        | CallProp1 { atom, .. }
                        | CallProp2 { atom, .. } => atom,
                        _ => continue,
                    };
                    if other == atom && self.owner_field(f, i).is_some() {
                        continue;
                    }
                    if name(other).is_none_or(|k| k == key) {
                        continue 'field;
                    }
                }
            }
            self.carried.insert(atom, self.carried.len());
            if self.carried.len() == 2 {
                break;
            }
        }
    }

    // Bind a split GetById + CallThis across a pure argument read. The
    // function register is dead after the call and has no other use.
    fn bind_split_calls(&mut self, all: &[Option<FuncAnalysis>]) {
        for &(id, i) in self.edges.keys() {
            if i < 2 || self.bindings.len() >= 32 {
                continue;
            }
            let f = all[id as usize].as_ref().unwrap();
            let (dst, callee, recv) = match f.insts[i].op {
                CallThis1 {
                    dst,
                    callee,
                    this_r,
                    a0,
                } if a0 != callee => (dst, callee, this_r),
                CallThis2 {
                    dst,
                    callee,
                    this_r,
                    a0,
                    a1,
                } if a0 != callee && a1 != callee => (dst, callee, this_r),
                _ => continue,
            };
            let GetById {
                dst: tmp,
                obj,
                ic,
                atom,
            } = f.insts[i - 2].op
            else {
                continue;
            };
            if tmp != callee
                || obj != recv
                || tmp == obj
                || i - 2 < self.start(id)
                || (dst != callee && f.live_after[i].contains(callee))
                || f.label_pcs.contains(&f.insts[i].pc)
                || f.label_pcs.contains(&f.insts[i - 1].pc)
                || !self.fixed_methods.contains(&atom)
            {
                continue;
            }
            let arg = match f.insts[i - 1].op {
                GetGlobalById { dst, .. } => dst,
                GetById {
                    dst,
                    obj: base,
                    atom: key,
                    ..
                } if base != callee && key != atom => dst,
                _ => continue,
            };
            if arg == recv || arg == callee {
                continue;
            }
            let k = self.bindings.len();
            let idx = *self.bindings.entry((id, ic)).or_insert(k);
            self.loaded.insert((id, i - 2), idx);
        }
    }

    // A projected receiver is already compared by identity with the loop
    // owner. Resolve stable prototype calls on it once per region entry.
    // Keep a separate permission bit for every site so a cold branch does
    // not disable unrelated iterations.
    fn bind_owner_calls(&mut self, all: &[Option<FuncAnalysis>]) {
        for (&(id, i), targets) in &self.edges {
            let [target] = targets.as_slice() else {
                continue;
            };
            if !self.owners.contains_key(target) {
                continue;
            }
            let f = all[id as usize].as_ref().unwrap();
            let k = match f.insts[i].op {
                CallProp0 { atom, ic, .. }
                | CallProp1 { atom, ic, .. }
                | CallProp2 { atom, ic, .. }
                    if self.fixed_methods.contains(&atom) =>
                {
                    self.bindings[&(id, ic)]
                }
                CallThis1 { .. } | CallThis2 { .. } if i >= 2 => {
                    let Some(&k) = self.loaded.get(&(id, i - 2)) else {
                        continue;
                    };
                    k
                }
                _ => continue,
            };
            self.owner_calls.insert(k, *target);
        }
    }

    fn owner_target(&self, k: usize, obj: u8, dst: &str) -> Option<String> {
        let id = self.owner_calls.get(&k)?;
        Some(format!(
            "if(r{obj}!=owner->object||!(owner->permitted&(1u<<{k})))return 0;{dst}={id}u;"
        ))
    }

    // A callee with one incoming edge can fuse the method proof into its
    // layout. Other callers must not depend on a different site's warmup.
    fn fuse_direct(&mut self, all: &[Option<FuncAnalysis>]) {
        for (&(id, i), targets) in &self.edges {
            let [target] = targets.as_slice() else {
                continue;
            };
            let Some(layout) = self.layouts.get(target) else {
                continue;
            };
            if self.edges.values().filter(|v| v.contains(target)).count() != 1 {
                continue;
            }
            let op = all[id as usize].as_ref().unwrap().insts[i].op;
            if let CallProp0 { atom, .. } | CallProp1 { atom, .. } | CallProp2 { atom, .. } = op
                && self.fixed_methods.contains(&atom)
            {
                self.direct.insert((id, i), layout.index);
            }
        }
    }

    // A method that touches the same fields as the loop may be called
    // back on its owner. Sharing an atom is only a hint. Every nested use
    // still checks identity, even when the two objects have the same shape.
    fn bind_receivers(&mut self, all: &[Option<FuncAnalysis>]) {
        let mut root_fields = BTreeSet::new();
        for id in std::iter::once(self.root)
            .chain(self.order.iter().copied().filter(|&id| id != self.root))
        {
            let f = all[id as usize].as_ref().unwrap();
            let LoadThis(tv) = f.insts[0].op else {
                continue;
            };
            if f.insts[1..].iter().any(|i| {
                crate::analyze::op_use_def(i.op, f.meta.num_regs)
                    .1
                    .contains(tv)
            }) {
                continue;
            }
            let mut fields = BTreeMap::new();
            let mut accesses = 0;
            for (i, inst) in f.insts.iter().enumerate().skip(self.start(id)) {
                match inst.op {
                    GetById { obj, atom, ic, dst } if obj == tv && !loaded_callee(f, i, dst) => {
                        accesses += 1;
                        fields.entry(atom).or_insert((false, ic));
                    }
                    PutById { obj, atom, ic, .. } if obj == tv => {
                        accesses += 1;
                        fields.insert(atom, (true, ic));
                    }
                    _ => {}
                }
            }
            if id == self.root {
                root_fields.extend(fields.keys().copied());
            } else if !fields.keys().any(|atom| root_fields.contains(atom)) {
                if accesses >= 2 && fields.len() <= 8 {
                    let index = self.layouts.len();
                    self.layouts.insert(
                        id,
                        ReceiverLayout {
                            index,
                            receiver: tv,
                            fields,
                        },
                    );
                }
                continue;
            }
            self.owners.insert(id, tv);
            for (atom, (write, ic)) in fields {
                let k = self.slots.len();
                // Even at capacity upgrade an existing read to its store
                // proof. An own data load alone does not prove writability.
                if k >= 12 && !self.slots.contains_key(&atom) {
                    continue;
                }
                let entry = self.slots.entry(atom).or_insert((id, ic, k));
                if write {
                    *entry = (id, ic, entry.2);
                }
            }
        }
    }

    // @ref LLP 0004#bounded-prototype-method-chains-2026-12-12 — a
    // transaction cannot change a shape or move a receiver. Only values
    // need reloading through aliases after the entry guard.
    pub(super) fn guard_receiver(&self, out: &mut String, id: u32) {
        let Some(layout) = self.layouts.get(&id) else {
            return;
        };
        let writable = layout.fields.values().any(|&(write, _)| write);
        let k = layout.index;
        let known: Option<Vec<u32>> = layout.fields.keys().map(|a| self.pred.get(a).copied()).collect();
        let max = known.and_then(|s| s.into_iter().max()).map_or_else(|| "layout->max".to_owned(), |m| format!("{m}u"));
        let _ = writeln!(
            out,
            "    const MrLayout *layout=owner->layouts+{k};
    uint8_t *recv=cage+tv; uint64_t hdr; memcpy(&hdr,recv,8);
    if(!layout->shape || (hdr>>32)!=layout->shape || (uint16_t)(hdr>>16)<={max} ||
        (hdr & (255u|FLAG_FROZEN|FLAG_OBJ_NON_CONFIG))!=CELL_OBJECT) return 0;"
        );
        if writable {
            out.push_str("    if(tv-vm->nursery_start>=vm->nursery_size)return 0;\n");
        }
    }

    fn receiver_field(&self, f: &FuncAnalysis, i: usize) -> Option<String> {
        let layout = self.layouts.get(&f.fn_id)?;
        let op = f.insts[i].op;
        let (obj, atom) = match op {
            GetById { obj, atom, dst, .. } if !loaded_callee(f, i, dst) => (obj, atom),
            PutById { obj, atom, .. } => (obj, atom),
            _ => return None,
        };
        if obj != layout.receiver {
            return None;
        }
        let k = layout.fields.keys().position(|&a| a == atom)?;
        let addr = match self.pred.get(&atom) {
            Some(slot) => format!("recv+OFF_OBJ_SLOTS+{}u", 4 * slot),
            None => format!("recv+OFF_OBJ_SLOTS+4u*layout->slots[{k}]"),
        };
        Some(match op {
            GetById { dst, .. } => format!("if((r{dst}=rd_u32({addr}))==SV_EMPTY)return 0;"),
            PutById { val, .. } => format!("if(t->count==24u)return 0;mc_write(t,{addr},r{val});"),
            _ => unreachable!(),
        })
    }

    fn bind_layouts(&self, out: &mut String) {
        if self.layouts.is_empty() {
            return;
        }
        let _ = writeln!(
            out,
            "    MrLayout layouts[{}]={{{{0}}}};owner.layouts=layouts;",
            self.layouts.len()
        );
        for (id, layout) in &self.layouts {
            let k = layout.index;
            for (j, (atom, &(_, ic))) in layout.fields.iter().enumerate() {
                let _ = writeln!(
                    out,
                    "    mr_bind_field(&layouts[{k}],{j},vm->funcs[{id}].ics[{ic}].entries);"
                );
                if let Some(slot) = self.pred.get(atom) {
                    let _ = writeln!(out, "    if(layouts[{k}].slots[{j}]!={slot}u)layouts[{k}].shape=0;");
                }
            }
        }
    }

    fn owner_field(&self, f: &FuncAnalysis, i: usize) -> Option<String> {
        let id = f.fn_id;
        let tv = *self.owners.get(&id)?;
        let (obj, atom) = match f.insts[i].op {
            GetById { obj, atom, dst, .. } if !loaded_callee(f, i, dst) => (obj, atom),
            PutById { obj, atom, .. } => (obj, atom),
            _ => return None,
        };
        if obj != tv {
            return None;
        }
        let k = self.slots.get(&atom)?.2;
        let check = if id == self.root {
            ""
        } else {
            "tv!=owner->object||"
        };
        if let Some(j) = self.carried.get(&atom) {
            let guard = if id == self.root {
                ""
            } else {
                "if(tv!=owner->object)return 0;"
            };
            return Some(match f.insts[i].op {
                PutById { val, .. } => format!("{guard}owner->carry[{j}]=r{val};"),
                GetById { dst, .. } => {
                    format!("{guard}if((r{dst}=owner->carry[{j}])==SV_EMPTY)return 0;")
                }
                _ => unreachable!(),
            });
        }
        Some(match f.insts[i].op {
            PutById { val, .. } => format!(
                "if({check}!owner->slot[{k}]||t->count==24u)return 0;mc_write(t,owner->slot[{k}],r{val});"
            ),
            GetById { dst, .. } => format!(
                "if({check}!owner->slot[{k}]||(r{dst}=rd_u32(owner->slot[{k}]))==SV_EMPTY)return 0;"
            ),
            _ => unreachable!(),
        })
    }

    fn visit(
        &mut self,
        f: &FuncAnalysis,
        methods: &BTreeMap<u16, Vec<u32>>,
        all: &[Option<FuncAnalysis>],
        path: &mut BTreeSet<u32>,
    ) -> Option<()> {
        let id = f.fn_id;
        if self.order.contains(&id) {
            return Some(());
        }
        if path.len() >= 8
            || !path.insert(id)
            || self.order.len() + path.len() > 24
            || f.meta.flags != 0
        {
            return None;
        }
        let start = if id == self.root { self.top } else { 0 };
        let mut cost = f.insts.len();
        for (i, inst) in f.insts.iter().enumerate().skip(start) {
            if id == self.root {
                match inst.op {
                    Jmp { target }
                    | Jmp32 { target }
                    | JNotNullish { target, .. }
                    | JNullish { target, .. }
                    | JTrue { target, .. }
                    | JFalse { target, .. }
                    | JLess { target, .. }
                        if target <= inst.pc && i + 2 != f.insts.len() =>
                    {
                        return None;
                    }
                    Ret(_) | RetUndef if i + 1 != f.insts.len() => return None,
                    _ => {}
                }
            }
            if let GetGlobalById { ic, .. } = inst.op {
                let k = self.globals.len();
                if k >= 64 {
                    return None;
                }
                self.globals.entry((id, ic)).or_insert(k);
            }
            let n = match inst.op {
                CallProp0 { .. } => 0,
                CallProp1 { .. } | CallThis1 { .. } => 1,
                CallProp2 { .. } | CallThis2 { .. } => 2,
                _ => continue,
            };
            let atom = method_atom_within(f, i, 24)?;
            let mut ids = Vec::new();
            for &callee in methods.get(&atom)? {
                let Some(g) = all[callee as usize].as_ref() else {
                    continue;
                };
                if g.meta.num_params != n || !eligible(g) {
                    continue;
                }
                self.visit(g, methods, all, path)?;
                // Count every expanded edge, including repeated uses of shared children.
                cost = cost.saturating_add(self.costs[&callee]);
                if cost > 1536 {
                    return None;
                }
                ids.push(callee);
            }
            if ids.is_empty() || ids.len() > 4 {
                return None;
            }
            if let CallProp0 { ic, .. } | CallProp1 { ic, .. } | CallProp2 { ic, .. } = inst.op {
                let slot = self.bindings.len();
                if slot >= 32 {
                    return None;
                }
                self.bindings.entry((id, ic)).or_insert(slot);
            }
            self.edges.insert((id, i), ids);
        }
        path.remove(&id);
        self.costs.insert(id, cost);
        self.order.push(id);
        Some(())
    }

    pub(super) fn start(&self, id: u32) -> usize {
        if id == self.root { self.top } else { 0 }
    }
    pub(super) fn instruction(&self, f: &FuncAnalysis, i: usize) -> Option<String> {
        let id = f.fn_id;
        if let GetGlobalById { dst, ic, .. } = f.insts[i].op {
            let k = self.globals[&(id, ic)];
            if let Some(sv) = self.consts.get(&(id, ic)) {
                return Some(format!("r{dst}={sv}u;"));
            }
            if self.fixed_globals {
                return Some(format!("if((r{dst}=globals[{k}])==SV_EMPTY)return 0;"));
            }
            return Some(format!(
                "if(!globals[{k}]||(r{dst}=rd_u32(globals[{k}]))==SV_EMPTY)return 0;"
            ));
        }
        if let Some(k) = self.loaded.get(&(id, i)) {
            let GetById { obj, dst, .. } = f.insts[i].op else {
                unreachable!()
            };
            if let Some(line) = self.owner_target(*k, obj, &format!("r{dst}")) {
                return Some(line);
            }
            return Some(format!(
                "if((r{obj}&7u)||!mc_bound(cage,r{obj},&links[{k}],&r{dst},1))return 0;"
            ));
        }
        if let Some(line) = self.owner_field(f, i).or_else(|| self.receiver_field(f, i)) {
            return Some(line);
        }
        let targets = self.edges.get(&(id, i))?;
        let (obj, dst, a, b, check) = match f.insts[i].op {
            CallProp0 {
                obj, dst, ic, atom, ..
            }
            | CallProp1 {
                obj, dst, ic, atom, ..
            }
            | CallProp2 {
                obj, dst, ic, atom, ..
            } => {
                let k = self.bindings[&(id, ic)];
                let (a, b) = match f.insts[i].op {
                    CallProp1 { a0, .. } => (format!("r{a0}"), "0".into()),
                    CallProp2 { a0, a1, .. } => (format!("r{a0}"), format!("r{a1}")),
                    _ => ("0".into(), "0".into()),
                };
                (
                    obj,
                    dst,
                    a,
                    b,
                    if let Some(line) = self.owner_target(k, obj, "fid") {
                        line
                    } else if self.direct.contains_key(&(id, i)) {
                        format!("fid={}u;", targets[0])
                    } else {
                        format!(
                            "if(!mc_bound(cage,r{obj},&links[{k}],&fid,{}))return 0;",
                            u8::from(self.fixed_methods.contains(&atom))
                        )
                    },
                )
            }
            CallThis1 {
                this_r,
                dst,
                callee,
                a0,
            }
            | CallThis2 {
                this_r,
                dst,
                callee,
                a0,
                ..
            } => {
                let b = if let CallThis2 { a1, .. } = f.insts[i].op {
                    format!("r{a1}")
                } else {
                    "0".into()
                };
                (
                    this_r,
                    dst,
                    format!("r{a0}"),
                    b,
                    if i >= 2 && self.loaded.contains_key(&(id, i - 2)) {
                        format!("fid=r{callee};")
                    } else {
                        format!(
                            "if((r{callee}&7u)||cage[r{callee}]!=CELL_CLOSURE||rd_u32(cage+r{callee}+20)!=vm->cur_module_id)return 0;fid=rd_u32(cage+r{callee}+4);"
                        )
                    },
                )
            }
            _ => return None,
        };
        let mut line = format!(
            "{{uint32_t fid;if((r{obj}&7u)||!depth)return 0;--t->fuel;{check}switch(fid){{"
        );
        for callee in targets {
            let _ = write!(
                line,
                "case {callee}:if(!mr_{}_{callee}(vm,t,depth-1u,r{obj},{a},{b},&r{dst},links,globals,owner))return 0;break;",
                self.root
            );
        }
        line.push_str("default:return 0;}}");
        Some(line)
    }
}

const HEADER: &str = r#"
/* No allocation or shape transitions inside a region. Retain the live
   slot for any lookup with a potentially aliased store. */
static const uint8_t *mr_global(const VmState *vm,const PicEntry *e){
    const uint8_t *c=vm->cage_base,*p=c+vm->global_obj;
    if(!e->shape_id || e->shape_id!=rd_u32(p+4))return NULL;
    if((e->kind_epoch&255u)==PIC_OWN_INLINE && e->slot<(rd_u32(p)>>16))
        return p+OFF_OBJ_SLOTS+4u*e->slot;
    if((e->kind_epoch&255u)==PIC_OWN_OVERFLOW){
        uint32_t o=rd_u32(p+OFF_OBJ_OVERFLOW);
        if(o&&e->slot<rd_u32(c+o+OFF_SVA_LEN))return c+o+OFF_SVA_SLOTS+4u*e->slot;
    }
    return NULL;
}
typedef struct { uint32_t shape; uint32_t max, slots[8]; } MrLayout;
typedef struct { uint32_t object, permitted; uint8_t *slot[12]; const MrLayout *layouts; uint32_t *carry; uint32_t ps[32]; } MrOwner;
/* A field read or write at a slot predicted at compile time, on the shape its site had at entry.
   `h` is the object's header: no shape or flag changes inside a region, so one load serves
   every access to the same register until it is redefined. */
IBEX_ALWAYS_INLINE uint64_t mr_hdr(const uint8_t *cage,uint32_t v){ uint64_t h; memcpy(&h,cage+v,8); return h; }
IBEX_ALWAYS_INLINE int mr_get_c(const uint8_t *cage,uint64_t h,uint32_t sh,uint32_t slot,uint32_t v,uint32_t *ret){
    if((uint8_t)h!=CELL_OBJECT || !sh || (uint32_t)(h>>32)!=sh || slot>=(uint16_t)(h>>16))return 0;
    uint32_t x=rd_u32(cage+v+OFF_OBJ_SLOTS+4u*slot); if(x==SV_EMPTY)return 0; *ret=x; return 1;
}
IBEX_ALWAYS_INLINE int mr_put_c(VmState *vm,uint8_t *cage,McTxn *t,uint64_t h,uint32_t sh,uint32_t slot,uint32_t v,uint32_t val){
    if(v-vm->nursery_start>=vm->nursery_size || t->count==24u)return 0;
    if(((uint32_t)h&(255u|FLAG_FROZEN|FLAG_OBJ_NON_CONFIG))!=CELL_OBJECT || !sh || (uint32_t)(h>>32)!=sh || slot>=(uint16_t)(h>>16))return 0;
    mc_write(t,cage+v+OFF_OBJ_SLOTS+4u*slot,val); return 1;
}
IBEX_ALWAYS_INLINE void mr_bind_field(MrLayout *l,unsigned j,const PicEntry *e){
    if(!j)l->shape=e->shape_id;
    if(l->shape!=e->shape_id || (e->kind_epoch&255u)!=PIC_OWN_INLINE)l->shape=0;
    l->slots[j]=e->slot;
    if(l->max<e->slot)l->max=e->slot;
}
typedef struct { uint32_t shape,cv,fid; const uint8_t *addr; } McTarget;
typedef struct { McTarget e[4]; } McBindings;
static void mc_bind(VmState *vm,const Pic4 *pic,McBindings *links){
    const uint8_t *c=vm->cage_base;
    for(unsigned j=0;j<4;j++){
        const PicEntry *e=pic->entries+j;
        if(!e->shape_id || (e->kind_epoch&~255u)!=(vm->proto_epoch<<8))continue;
        uint32_t o=e->aux_u32;
        const uint8_t *p;
        if((e->kind_epoch&255u)==PIC_PROTO_INLINE)p=c+o+OFF_OBJ_SLOTS+4u*e->slot;
        else if((e->kind_epoch&255u)==PIC_PROTO_OVERFLOW){
            uint32_t ov=rd_u32(c+o+OFF_OBJ_OVERFLOW);
            if(!ov||e->slot>=rd_u32(c+ov+OFF_SVA_LEN))continue;
            p=c+ov+OFF_SVA_SLOTS+4u*e->slot;
        }else continue;
        uint32_t cv=rd_u32(p);
        if((cv&7u)||c[cv]!=CELL_CLOSURE||rd_u32(c+cv+20)!=vm->cur_module_id)continue;
        links->e[j]=(McTarget){e->shape_id,cv,rd_u32(c+cv+4),p};
    }
}
static void mr_permit(MrLayout *layout,const McBindings *links,uint32_t fid){
    for(unsigned j=0;j<4;j++){
        const McTarget *e=links->e+j;
        if(e->shape==layout->shape){
            if(e->fid==fid)return;
            break;
        }
    }
    layout->shape=0;
}
IBEX_ALWAYS_INLINE int mc_bound(const uint8_t *c,uint32_t v,const McBindings *links,uint32_t *fid,int fixed){
    uint64_t h;memcpy(&h,c+v,8);
    if((uint8_t)h!=CELL_OBJECT || !(h>>32))return 0;
    for(unsigned j=0;j<4;j++){
        const McTarget *e=links->e+j;
        if(e->shape==(h>>32)){
            if(!fixed && rd_u32(e->addr)!=e->cv)return 0;
            *fid=e->fid;return 1;
        }
    }
    return 0;
}
"#;

pub(super) fn helpers(
    out: &mut String,
    methods: &BTreeMap<u16, Vec<u32>>,
    all: &[Option<FuncAnalysis>],
    prefix: &str,
    view: &ibex_bc::ModuleView<'_>,
) {
    let mut header = false;
    // Uncompiled functions (the top-level script among them) still construct and assign.
    let every: Vec<Option<FuncAnalysis>> = (0..view.header.num_functions)
        .map(|id| crate::analyze::analyze_function(view, id).ok())
        .collect();
    let slots = crate::closed_world::ctor_slots(view, &every);
    let consts = crate::closed_world::global_consts(view, &every);
    for f in all.iter().flatten() {
        let Some(mut r) = plan(f, methods, all) else {
            continue;
        };
        r.invariant_names(all, view);
        r.closed_world(all, view, &slots, &consts);
        r.fuse_direct(all);
        r.promote_owner(all, view);
        r.bind_split_calls(all);
        r.bind_owner_calls(all);
        if !header {
            out.push_str(HEADER);
            header = true;
        }
        for &id in &r.order {
            super::body(
                out,
                all[id as usize].as_ref().unwrap(),
                methods,
                all,
                Some(&r),
            );
        }
        let root = r.root;
        let n = r.bindings.len();
        let ng = r.globals.len().max(1);
        let ty = if r.fixed_globals {
            "uint32_t"
        } else {
            "const uint8_t *"
        };
        let _ = writeln!(
            out,
            "static int mr_loop_{root}(VmState *vm,uint32_t *budget,uint32_t tv) {{
    McBindings links[{n}]={{0}}; {ty} globals[{ng}]={{0}};"
        );
        for id in &r.order {
            let _ = writeln!(
                out,
                "    if(!vm->funcs[{id}].ics || vm->funcs[{id}].aot_fn!={prefix}_fn_{id})return 0;"
            );
        }
        let _ = writeln!(
            out,
            "    MrOwner owner={{.object=tv}}; McTxn txn; txn.count=0;"
        );
        r.bind_layouts(out);
        for (id, ic, k) in r.slots.values() {
            let _ = writeln!(
                out,
                "    owner.slot[{k}]=mc_slot(vm,vm->cage_base,&txn,&vm->funcs[{id}].ics[{ic}],tv);"
            );
        }
        for (&(id, ic), k) in &r.globals {
            let load = format!("mr_global(vm,vm->funcs[{id}].ics[{ic}].entries)");
            if r.fixed_globals {
                let _ = writeln!(
                    out,
                    "    {{const uint8_t *p={load};globals[{k}]=p?rd_u32(p):SV_EMPTY;}}"
                );
                if let Some(sv) = r.consts.get(&(id, ic)) {
                    let _ = writeln!(out, "    if(globals[{k}]!={sv}u)return 0;");
                }
            } else {
                let _ = writeln!(out, "    globals[{k}]={load};");
            }
        }
        for (&(id, ic), &(q, slot)) in &r.psites {
            let _ = writeln!(
                out,
                "    {{const PicEntry *e=vm->funcs[{id}].ics[{ic}].entries;owner.ps[{q}]=e->slot=={slot}u&&(e->kind_epoch&255u)==PIC_OWN_INLINE?e->shape_id:0u;}}"
            );
        }
        for (&(id, ic), k) in &r.bindings {
            let _ = writeln!(
                out,
                "    mc_bind(vm,&vm->funcs[{id}].ics[{ic}],&links[{k}]);"
            );
        }
        for (&k, &target) in &r.owner_calls {
            let _ = writeln!(
                out,
                "    {{uint32_t fid;if(mc_bound(vm->cage_base,tv,&links[{k}],&fid,1)&&fid=={target}u)owner.permitted|=1u<<{k};}}"
            );
        }
        for (&(id, i), layout) in &r.direct {
            let op = all[id as usize].as_ref().unwrap().insts[i].op;
            let (CallProp0 { ic, .. } | CallProp1 { ic, .. } | CallProp2 { ic, .. }) = op else {
                unreachable!()
            };
            let k = r.bindings[&(id, ic)];
            let target = r.edges[&(id, i)][0];
            let _ = writeln!(
                out,
                "    mr_permit(&layouts[{layout}],&links[{k}],{target}u);"
            );
        }
        let mut begin = String::new();
        let mut commit = String::new();
        let mut publish = String::new();
        if !r.carried.is_empty() {
            out.push_str("    uint32_t carry[2];owner.carry=carry;\n");
        }
        for (&atom, j) in &r.carried {
            let slot = r.slots[&atom].2;
            let _ = writeln!(
                out,
                "    if(!owner.slot[{slot}])return 0;uint32_t saved{j}=rd_u32(owner.slot[{slot}]);"
            );
            let _ = writeln!(begin, "        carry[{j}]=saved{j};");
            let _ = writeln!(commit, "        saved{j}=carry[{j}];");
            let _ = writeln!(publish, "    memcpy(owner.slot[{slot}],&saved{j},4);");
        }
        let _ = writeln!(
            out,
            "    int done=0;
    while (*budget>1u){{
        uint32_t start=*budget>65u?65u:*budget;
        txn.fuel=(int32_t)start; txn.count=0;
{begin}        int ok=mr_{root}_{root}(vm,&txn,8u,tv,0,0,NULL,links,globals,&owner);
        /* Calls charge without a check: the method graph is acyclic and every back edge
           checks, so a run that overdrew is caught here and undone like any other miss. */
        if(txn.fuel<1)ok=0;
        if(!ok){{
            while(txn.count){{McWrite *w=&txn.log[--txn.count];memcpy(w->addr,&w->old,4);}}
            break;
        }}
        *budget-=start-txn.fuel;
{commit}        if(ok==2){{done=1;break;}}
    }}
{publish}    return done;
}}"
        );
    }
}

pub(crate) fn emit(out: &mut String, ctx: &EmitCtx<'_>, idx: usize) {
    let f = ctx.fa;
    let Some(r) = plan(f, ctx.hints.method_targets, ctx.hints.analyses) else {
        return;
    };
    if idx != r.top {
        return;
    }
    let id = r.root;
    let tv = r.receiver;
    let _=writeln!(out,"    if((r{tv}&PTAG_MASK)==PTAG_OBJECT && !vm->gc_stress && vm->fuel_remaining_u64==UINT64_MAX &&
        vm->frames_end-fp>=9 && vm->reg_stack_end-(fp->regs+fp->num_regs)>=96 && vm->aot_depth+8u<=IBEX_AOT_MAX_DEPTH){{
        if(mr_loop_{id}(vm,&budget,(uint32_t)r{tv})){{ SAVE_BUDGET(); *out_ret=ETAG_UNDEFINED; return DISPATCH_OK; }}");
    for i in 0..ctx.cse.num_slots {
        let _ = writeln!(out, "        _cse_hdr_{i}=0;");
    }
    out.push_str("    }\n");
}
