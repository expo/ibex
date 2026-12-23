//! @ref LLP 0037.000.000#3 — retain call information for declined bodies.
use crate::aot_report::{PredictedCall, PrivateCall, ProgramReport, Report};
use ibex_aot::PgoFeedback;
use ibex_aot::program::{Effects, Locations, Prediction, Program};
use ibex_bc::ModuleView;
use ibex_ssa::arch::aarch64::whole::{self, Image, Mode};

pub(super) struct Plan<'v, 'm> {
    unit: whole::Unit<'v, 'm>,
    mode: Option<Mode>,
}

impl Plan<'_, '_> {
    pub fn enabled(&self) -> bool {
        self.mode.is_some()
    }

    pub fn try_body(&self, f: &mut crate::aot_report::Function) -> Option<Image> {
        let mode = self.mode?;
        let report = f.program.as_mut()?;
        match self.unit.emit(f.fn_id, mode) {
            Ok(image) => {
                report.checkpoints = Some(image.checkpoints);
                f.exit_pcs.clone_from(&image.stops);
                report.forwarded_fields = Some(image.forwarded);
                report.private_calls = image
                    .private
                    .iter()
                    .map(|&(pc, callee, numeric)| PrivateCall {
                        pc,
                        callee,
                        numeric,
                    })
                    .collect();
                Some(image)
            }
            Err(e) => {
                let op = self.unit.opcode(f.fn_id, e.pc).map_or("?", |op| op.name());
                report.refusal = Some(format!("{} at {} ({op})", e.reason, e.pc));
                None
            }
        }
    }
}

impl crate::aot_report::Function {
    // Both complete entry shortcuts and ordinary SSA bodies consume aligned text.
    pub(super) fn admit_body(&mut self, bytes: usize, remaining: &mut u64) -> bool {
        self.eligible = Some(true);
        let len = bytes as u64;
        let Some(left) = remaining.checked_sub(len.next_multiple_of(16)) else {
            self.reason = Some("text_budget".into());
            return false;
        };
        *remaining = left;
        self.selected = true;
        self.emitted = Some(true);
        self.aot_compiled = Some(true);
        self.text_bytes = Some(len);
        true
    }
}

pub(super) fn prepare<'v, 'm>(
    view: &'v ModuleView<'m>,
    feedback: Option<&PgoFeedback>,
    report: &mut Report,
) -> Result<Option<Plan<'v, 'm>>, String> {
    let Some(mode) = std::env::var_os("IBEX_AOT_IBEX4") else {
        return Ok(None);
    };
    let mode = match mode.to_str() {
        Some("analyze") => None,
        Some("frames") => Some(Mode::Frames),
        Some("inline") => Some(Mode::Inline),
        Some("private") => Some(Mode::Private),
        Some("scalar") => Some(Mode::Scalar),
        Some("verify") => Some(Mode::Verify),
        Some("regions") => Some(Mode::Regions),
        Some("linked") => Some(Mode::Linked),
        Some("dynamic") => Some(Mode::Dynamic),
        Some("joined") => Some(Mode::Joined),
        _ => {
            return Err(
                "IBEX_AOT_IBEX4 expects analyze, frames, inline, private, scalar, verify, regions, linked, dynamic or joined".into(),
            );
        }
    };
    let unit = whole::Unit::new(view, feedback)?;
    record(unit.graph(), report);
    Ok(Some(Plan { unit, mode }))
}

fn record(graph: &Program, report: &mut Report) {
    for (f, summary) in report.functions.iter_mut().zip(&graph.functions) {
        let body = &graph.bodies[f.fn_id as usize];
        let calls = summary
            .calls
            .iter()
            .map(|edge| PredictedCall {
                pc: body.insts[edge.index].pc,
                callee: edge.prediction.map(Prediction::id),
                source: match edge.prediction {
                    Some(Prediction::Closure(_)) => "closure",
                    Some(Prediction::Capture(_)) => "capture",
                    Some(Prediction::Origin(_)) => "origin",
                    Some(Prediction::Profile(_)) => "profile",
                    None => "dynamic",
                },
                hits: edge.hits,
            })
            .collect();
        f.program = Some(ProgramReport {
            effects: names(summary.effects),
            guarded_effects: names(summary.guarded),
            calls,
            checkpoints: None,
            private_calls: vec![],
            forwarded_fields: None,
            refusal: None,
        });
    }
}

fn names(e: Effects) -> Vec<&'static str> {
    let mut names = Vec::new();
    for (bit, read, write) in [
        (Locations::FIELDS, "readFields", "writeFields"),
        (Locations::PROTOTYPES, "readPrototypes", "writePrototypes"),
        (Locations::INDEXED, "readIndexed", "writeIndexed"),
        (Locations::CAPTURES, "readCaptures", "writeCaptures"),
        (Locations::BUFFERS, "readBuffers", "writeBuffers"),
    ] {
        if e.reads & bit != 0 {
            names.push(read);
        }
        if e.writes & bit != 0 {
            names.push(write);
        }
    }
    for (active, name) in [
        (e.allocates, "allocate"),
        (e.collects, "collect"),
        (e.publishes, "publish"),
        (e.calls, "call"),
        (e.throws, "throw"),
        (e.suspends, "suspend"),
    ] {
        if active {
            names.push(name);
        }
    }
    names
}
