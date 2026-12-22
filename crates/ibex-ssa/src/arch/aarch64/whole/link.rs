//! @ref LLP 0037.000.000#4 — one level of guarded calls. Child exits own
//! the actual continuation. Nothing after entry retries the parent's call.
use super::*;
use ibex_aot::program::Prediction;

pub(super) type Links<'p> = BTreeMap<usize, Link<'p>>;

pub(super) struct Link<'p> {
    pub flow: Flow<'p>,
    pub entry: Option<Label>,
    pub numeric: bool,
}

pub(super) struct Caller<'a> {
    pub flow: &'a Flow<'a>,
    pub index: usize,
    pub target: u32,
    pub pending: FrameState,
}

// Bound code growth per parent before absolute object text accounting.
// Look through verified captures and measured methods. A dynamic callback
// passed as an argument remains an ordinary call, even with a profile.
pub(super) fn select<'p>(
    view: &ModuleView<'_>,
    program: &'p Program,
    id: u32,
    mode: Mode,
    buf: &mut CodeBuf,
) -> Links<'p> {
    let mut links = Links::new();
    if matches!(mode, Mode::Frames | Mode::Regions | Mode::Dynamic) {
        return links;
    }
    let mut edges: Vec<_> = program.functions[id as usize].calls.iter().collect();
    edges.sort_by_key(|e| (std::cmp::Reverse(e.hits), e.index));
    let mut remaining = 128;
    let mut entries = BTreeMap::new();
    for edge in edges {
        let Some(prediction) = edge.prediction else {
            continue;
        };
        if matches!(prediction, Prediction::Profile(_)) && edge.site.lookup.is_none() {
            continue;
        }
        let callee = prediction.id();
        let f = &program.bodies[callee as usize];
        if id == callee
            || f.has_loops
            || f.insts.len() > remaining.min(96)
            || f.meta.num_regs > 48
            || edge.site.args.len() > 8
        {
            continue;
        }
        // Trial lower without nested links. A refusal must leave all other
        // edges and root selection intact.
        let trial = if mode.dynamic() {
            Mode::Dynamic
        } else if mode.regions() {
            Mode::Regions
        } else {
            Mode::Frames
        };
        if emit(view, program, callee, trial).is_err() {
            continue;
        }
        if let Ok(flow) = verified(view, program, callee) {
            remaining -= f.insts.len();
            let numeric = mode == Mode::Private && numeric::eligible(&flow, edge.site.args.len());
            let entry = (mode == Mode::Private).then(|| {
                *entries
                    .entry((callee, numeric))
                    .or_insert_with(|| buf.new_label())
            });
            links.insert(
                edge.index,
                Link {
                    flow,
                    entry,
                    numeric,
                },
            );
            if links.len() == 4 {
                break;
            }
        }
    }
    links
}

impl Lower<'_> {
    pub(super) fn direct(
        &mut self,
        view: &ModuleView<'_>,
        caller: Caller<'_>,
        child: &Link<'_>,
        site: &CallSite,
        miss: Label,
    ) -> Result<()> {
        let parent_id = caller.pending.function;
        self.guards(&caller, &child.flow, site, miss);
        if child.numeric {
            // No effects or safepoints between the charge and result.
            // Argument conversion can still exit at the parent's call.
            for reg in child.flow.body().live_in[0].iter() {
                self.number(u32::from(reg), site.args[reg as usize], miss);
            }
            self.charge();
            self.a.bl(child.entry.expect("private numeric target"));
            self.result(site.dst);
            return Ok(());
        }
        self.push_child(&caller, &child.flow, site);
        if let Some(entry) = child.entry {
            self.a.bl(entry);
        } else {
            self.child_body(view, &child.flow, &[caller])?;
        }
        self.pop_child(parent_id);
        Ok(())
    }

    pub(super) fn private_entries(
        &mut self,
        view: &ModuleView<'_>,
        parent: &Flow<'_>,
        links: &Links<'_>,
    ) -> Result<()> {
        for (&i, child) in links {
            let Some(entry) = child.entry else { continue };
            if links
                .range(..i)
                .any(|(_, earlier)| earlier.entry == Some(entry))
            {
                continue;
            }
            self.a.buf.bind(entry);
            if child.numeric {
                numeric::body(&mut self.a, view, &child.flow)?;
            } else {
                // Every edge to this copy has its own caller-side map.
                let callers = links
                    .iter()
                    .filter(|(_, other)| other.entry == Some(entry))
                    .map(|(&index, _)| {
                        let pending = self.checkpoint(parent, index, Phase::Pending)?;
                        Ok(Caller {
                            flow: parent,
                            index,
                            target: child.flow.body().fn_id,
                            pending,
                        })
                    })
                    .collect::<Result<Vec<_>>>()?;
                self.a.str_x(X_LR, X_SP, SAVED_LR);
                self.child_body(view, &child.flow, &callers)?;
                self.a.ldr_x(X_LR, X_SP, SAVED_LR);
                self.a.ret();
            }
        }
        Ok(())
    }

    fn child_body(
        &mut self,
        view: &ModuleView<'_>,
        child: &Flow<'_>,
        callers: &[Caller<'_>],
    ) -> Result<()> {
        let done = self.a.buf.new_label();
        let mut inner = Lower {
            a: Arm64Asm::new(self.a.buf),
            done,
            checkpoints: 0,
            exits: 0,
            callers,
            mode: self.mode,
            scalars: scalar::Scalars::assign(self.mode, view, child, 11),
            inner_reads: 0,
            stops: vec![],
        };
        inner.scalars.save(&mut inner.a);
        inner.body(view, child, &Links::new())?;
        self.checkpoints += inner.checkpoints;
        self.exits += inner.exits;
        self.inner_reads += inner.scalars.count();
        inner.a.buf.bind(done);
        inner.scalars.restore(&mut inner.a);
        Ok(())
    }

    fn charge(&mut self) {
        self.a.sub_w_imm(14, 14, 1);
        self.a.str_w(14, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
    }

    // On success x12 is the callee metadata, w13 the current depth
    // and w14 the uncommitted budget. Neither closure nor this is inferred.
    fn guards(&mut self, caller: &Caller<'_>, child: &Flow<'_>, site: &CallSite, miss: Label) {
        let callee = caller.target;
        let regs = child.body().meta.num_regs.max(site.args.len() as u16);
        let a = &mut self.a;
        aot_call::check_target(a, callee, miss);
        aot_call::check_child_space(a, regs, miss);
        a.ldr_x(12, X_VM, VM_OFF_FUNCS as u32);
        a.add_x_offset(12, 12, 9, callee * SIZE_FUNC_EXEC_META as u32);
        a.ldr_x(10, 12, FM_OFF_CODE as u32);
        a.cbz_x(10, miss);
        a.ldr_w(13, X_VM, VM_OFF_AOT_DEPTH as u32);
        a.cmp_w_imm(13, C_AOT_MAX_DEPTH);
        a.b_cond(ArmCond::Cs, miss);
        a.ldr_w(14, X_VM, VM_OFF_FUEL_BUDGET_LEFT as u32);
        a.cmp_w_imm(14, 1);
        a.b_cond(ArmCond::Ls, miss);
    }

    fn push_child(&mut self, caller: &Caller<'_>, child: &Flow<'_>, site: &CallSite) {
        const {
            assert!(FP_OFF_SAVED_IP + 8 == FP_OFF_SAVED_REGS);
            assert!(FP_OFF_SAVED_ICS + 8 == FP_OFF_REGS);
            assert!(FP_OFF_CLOSURE + 8 == FP_OFF_THIS_VAL);
            assert!(FP_OFF_NUM_REGS == FP_OFF_FN_ID + 4);
            assert!(FP_OFF_DST_REG == FP_OFF_FN_ID + 6);
            assert!(FP_OFF_CALL_LEN == FP_OFF_FN_ID + 7);
            assert!(FP_OFF_ARGC + 4 == FP_OFF_MOD_ID);
        }
        let callee = caller.target;
        let argc = site.args.len() as u16;
        let regs = child.body().meta.num_regs.max(argc);
        let post = caller.pending.resume as u32;
        let len = post - caller.pending.pc as u32;
        let meta = u64::from(callee)
            | (u64::from(regs) << 32)
            | (u64::from(site.dst) << 48)
            | (u64::from(len) << 56);
        self.charge();
        let a = &mut self.a;
        // This is the same frame layout as the VM's compact call. Complete
        // the copy before changing the base, even when dst aliases an argument.
        a.ldrh_w(9, X_FP, FP_OFF_NUM_REGS as u32);
        a.add_x_lsl(15, SLOTS, 9, 3);
        for (i, &r) in site.args.iter().enumerate() {
            a.ldr_x(9, SLOTS, 8 * u32::from(r));
            a.str_x(9, 15, 8 * i as u32);
        }
        if regs > argc {
            a.mov_imm64(9, VAL_ETAG_UNDEFINED);
            let mut i = argc;
            while i + 1 < regs {
                a.stp_x(9, 9, 15, 8 * u32::from(i));
                i += 2;
            }
            if i < regs {
                a.str_x(9, 15, 8 * u32::from(i));
            }
        }

        a.add_x_imm(X_FP, X_FP, SIZE_CALL_FRAME as u32);
        a.ldr_x(9, META, FM_OFF_CODE as u32);
        a.add_x_offset(9, 9, 10, post);
        a.stp_x(9, SLOTS, X_FP, FP_OFF_SAVED_IP as u32);
        a.ldr_x(10, META, FM_OFF_ICS as u32);
        a.stp_x(10, 15, X_FP, FP_OFF_SAVED_ICS as u32);
        a.stp_x(5, 6, X_FP, FP_OFF_CLOSURE as u32);
        a.mov_imm64(9, meta);
        a.str_x(9, X_FP, FP_OFF_FN_ID as u32);
        a.mov_imm64(9, u64::from(argc));
        a.ldr_w(10, X_VM, VM_OFF_CUR_MODULE_ID as u32);
        a.stp_w(9, 10, X_FP, FP_OFF_ARGC as u32);
        a.add_w_imm(13, 13, 1);
        a.str_w(13, X_VM, VM_OFF_AOT_DEPTH as u32);
        a.str_x(X_FP, X_VM, VM_OFF_FP as u32);

        a.str_x(X_OUT, X_SP, SAVED_OUT);
        a.add_x_imm(X_OUT, SLOTS, u32::from(site.dst) * 8);
        a.mov_x(SLOTS, 15);
        a.mov_x(META, 12);
    }

    fn pop_child(&mut self, id: u32) {
        let a = &mut self.a;
        a.ldr_w(9, X_VM, VM_OFF_AOT_DEPTH as u32);
        a.sub_w_imm(9, 9, 1);
        a.str_w(9, X_VM, VM_OFF_AOT_DEPTH as u32);
        // The VM may own any number of deeper suspended activations.
        a.cmp_w_imm(0, ibex_vm::abi::DISPATCH_BUDGET as u32);
        a.b_cond(ArmCond::Eq, self.done);
        a.sub_x_imm(X_FP, X_FP, SIZE_CALL_FRAME as u32);
        a.str_x(X_FP, X_VM, VM_OFF_FP as u32);
        a.cbnz_w(0, self.done);
        a.ldr_x(X_OUT, X_SP, SAVED_OUT);
        self.reload(id);
    }
}
