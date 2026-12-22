//! @ref LLP 0037.000#103 — opt-in offline lowering of effectful typed regions.
//! The sample chooses guards. The decoder, liveness and verified image authorize them.
use crate::aot_report::{Loop, Report};
use ibex_aot::analyze::{DecodedOp as Op, FuncAnalysis};
use ibex_aot::linked::analyze;
use ibex_bc::ModuleView;
use std::{collections::BTreeMap, env, fs, path::Path, process::Command};

use ibex_aot::linked::turns::{self, Samples, read_sample, site};
#[cfg(test)]
use ibex_aot::linked::turns::{Hint, REG, UV};
mod discovery;
mod iterator;

type Result<T> = std::result::Result<T, String>;

pub fn attach(
    view: &ModuleView<'_>,
    report: &mut Report,
    object: Vec<u8>,
    standalone: bool,
) -> Result<Vec<u8>> {
    let train = env::var_os("IBEX_AOT_TURN_TRAIN");
    let use_sample = env::var_os("IBEX_AOT_TURN_USE");
    if train.is_none() && use_sample.is_none() {
        return Ok(object);
    }
    if !standalone
        || !cfg!(all(target_os = "macos", target_arch = "aarch64"))
        || report.budget_bytes.is_some()
    {
        return Err(
            "typed turns require standalone ARM64 macOS SSA without a text budget or probes".into(),
        );
    }
    let hash = crate::sha256_hex_bytes(view.bytes);
    for id in 0..view.header.num_functions {
        ibex_bc::verify_function(view, id).map_err(|e| e.to_string())?;
    }
    let body = match (train, use_sample) {
        (Some(s), None) if s == "auto" => discovery::train(view, report, &hash)?,
        (Some(s), None) => {
            let (id, pc) = site(s.to_str().ok_or("invalid turn spec")?)?;
            let (code, _) = region(view, report, id, pc, None, &hash)?;
            report.functions[id as usize].native_regions.push(Loop {
                pc,
                kind: "typed_turn_sample",
            });
            code
        }
        (None, Some(path)) => {
            use std::io::Read;
            const LIMIT: u64 = 32 << 20;
            let mut text = String::new();
            fs::File::open(path)
                .and_then(|f| f.take(LIMIT + 1).read_to_string(&mut text))
                .map_err(|e| e.to_string())?;
            if text.len() > LIMIT as usize {
                return Err("oversized turn profile".into());
            }
            if text.starts_with("# ibex-pgo-feedback v1\n") {
                iterator::choose(view, report, &text)?
            } else if text.lines().any(|s| s.starts_with("ibex-turn-auto ")) {
                discovery::choose(view, report, &text, &hash)?
            } else {
                if text.len() > 1 << 20 {
                    return Err("oversized single turn profile".into());
                }
                let (id, pc, hints) = read_sample(&text, &hash)?;
                let (code, _) = region(view, report, id, pc, Some(hints), &hash)?;
                report.functions[id as usize].native_regions.push(Loop {
                    pc,
                    kind: "checked_typed_turn",
                });
                code
            }
        }
        _ => return Err("choose one turn mode".into()),
    };
    let source = format!(
        "{}\n{}\n{body}",
        include_str!("typed_turn/guard.h"),
        turns::GUARD
    );
    let (object, size) = combine(&object, &source)?;
    let added = size
        .checked_sub(report.total_text_bytes.ok_or("missing SSA text size")?)
        .ok_or("typed turn dropped existing text")?;
    report.total_text_bytes = Some(size);
    report.other_text_bytes = report.other_text_bytes.map(|v| v + added);
    Ok(object)
}

fn rank() -> Result<usize> {
    Ok(env::var("IBEX_AOT_TURN_RANK")
        .ok()
        .map(|s| s.parse::<usize>().map_err(|_| "invalid turn rank"))
        .transpose()?
        .unwrap_or(0))
}

fn entry_decl(root: u32) -> String {
    format!("\nextern int32_t ibex_ssa_fn_{root}(VmState*,CallFrame*,uint64_t*);\n")
}

fn region(
    view: &ModuleView<'_>,
    report: &Report,
    root: u32,
    header: usize,
    sample: Option<Samples>,
    hash: &str,
) -> Result<(String, usize)> {
    let fa = analyze(view, root)?;
    let r = report
        .functions
        .get(root as usize)
        .ok_or("unknown turn owner")?;
    if !r.selected || r.emitted != Some(true) {
        return Err("turn owner must be a selected SSA body".into());
    }
    let start = *fa
        .pc_to_idx
        .get(&header)
        .ok_or("turn header must be an instruction boundary")?;
    let finish = fa
        .insts
        .iter()
        .rposition(|i| {
            i.pc > header && matches!(i.op,Op::Jmp{target}|Op::Jmp32{target} if target==header)
        })
        .ok_or("expected a backward jump to turn header")?;
    let body = if let Some(s) = sample {
        let code = turns::lower(view, &fa, start, finish, s)?;
        format!("#define IMAGE_LEN {}u\n{code}", view.bytes.len())
    } else {
        discovery::single(hash, view.bytes.len(), &fa, start)
    };
    let source = format!(
        "#define OWNER {root}u\n#define HEADER {header}u\n{}\n{body}\n__attribute__((used)) const struct IbexTurn ibex_aot_turn = {{.id=OWNER,.pc=HEADER,.entry=ibex_ssa_fn_{root},.run=turn}};\n",
        entry_decl(root)
    );
    Ok((source, finish - start + 1))
}

fn combine(object: &[u8], source: &str) -> Result<(Vec<u8>, u64)> {
    let dir = env::temp_dir().join(format!(
        "ibex-turn-{}",
        getrandom::u64().map_err(|e| e.to_string())?
    ));
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let result = link(&dir, object, source);
    let _ = fs::remove_dir_all(&dir);
    result
}
fn link(dir: &Path, object: &[u8], source: &str) -> Result<(Vec<u8>, u64)> {
    for (name, bytes) in [
        ("base.o", object),
        ("turn.c", source.as_bytes()),
        ("ibex_turn_guards.h", ibex_aot::linked::GUARDS.as_bytes()),
        (
            "dispatch_abi.h",
            include_bytes!("../../ibex-vm/src/dispatch_abi.h").as_slice(),
        ),
        (
            "dispatch_cell_layout.h",
            include_bytes!("../../ibex-vm/src/dispatch_cell_layout.h").as_slice(),
        ),
        (
            "dispatch_turn.h",
            include_bytes!("../../ibex-vm/src/dispatch_turn.h").as_slice(),
        ),
        (
            "dispatch_map_lookup.h",
            include_bytes!("../../ibex-vm/src/dispatch_map_lookup.h").as_slice(),
        ),
        (
            "dispatch_map_method.h",
            include_bytes!("../../ibex-vm/src/dispatch_map_method.h").as_slice(),
        ),
    ] {
        fs::write(dir.join(name), bytes).map_err(|e| e.to_string())?;
    }
    let run = |name: &str, args: &[&str]| -> Result<Vec<u8>> {
        let q = Command::new(name)
            .args(args)
            .current_dir(dir)
            .output()
            .map_err(|e| e.to_string())?;
        if !q.status.success() {
            return Err(format!(
                "turn {name} failed: {}",
                String::from_utf8_lossy(&q.stderr)
            ));
        }
        Ok(q.stdout)
    };
    let mut flags = vec![
        "-std=c11",
        "-O3",
        "-ffp-contract=off",
        "-fno-fast-math",
        "-mno-outline",
        "-DIBEX_SSA_ABI=1",
        "-arch",
        "arm64",
        "-mmacosx-version-min=14.0",
        "-c",
        "turn.c",
        "-o",
        "turn.o",
    ];
    if env::var_os("IBEX_AOT_TURN_TRACE").is_some() {
        flags.push("-DTURN_TRACE=1");
    }
    let limit = env::var("IBEX_AOT_TURN_LOG")
        .ok()
        .map(|s| {
            s.parse::<u8>()
                .map(|n| format!("-DLOG_CAP={n}"))
                .map_err(|_| "invalid undo capacity")
        })
        .transpose()?;
    if let Some(n) = &limit {
        flags.push(n);
    }
    run("clang", &flags)?;
    run(
        "ld",
        &[
            "-r",
            "-arch",
            "arm64",
            "-platform_version",
            "macos",
            "14.0",
            "14.0",
            "base.o",
            "turn.o",
            "-o",
            "output.o",
        ],
    )?;
    // Existing SSA reports count __text only. Keep literals, IBC and unwind
    // data out of this number and include alignment introduced by the linker.
    let text = run("size", &["-m", "output.o"])?;
    let size = std::str::from_utf8(&text)
        .ok()
        .and_then(|s| {
            s.lines().find_map(|line| {
                line.trim()
                    .strip_prefix("Section (__TEXT, __text): ")?
                    .parse::<u64>()
                    .ok()
            })
        })
        .ok_or("cannot measure linked turn text")?;
    Ok((
        fs::read(dir.join("output.o")).map_err(|e| e.to_string())?,
        size,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sibling_closure_cannot_authorize_root_upvalues() {
        use ibex_bc::{Emitter, FuncBuild, ModuleBuilder, Opcode};

        for fused in [false, true] {
            let mut code = Emitter::new();
            if fused {
                code.emit_u8_u8_u8(Opcode::GetUpvals, 2, 0, 2);
            } else {
                code.emit_u8_u8(Opcode::GetUpval, 2, 0);
            }
            code.emit_u8_u8_u8(Opcode::Add, 1, 1, 2);
            code.emit_u8_u8_i8(Opcode::JLess8, 2, 1, 6);
            code.emit_u8(Opcode::Jmp8, (-(code.pos() as i8)) as u8);
            // The caller can pass a different closure of the same function
            // in r0. Returning it keeps the sibling live across the backedge.
            code.emit_u8(Opcode::Ret, 0);
            let mut builder = ModuleBuilder::new();
            let name_str = builder.intern_string("loop");
            for (count, body) in [(0, vec![Opcode::RetUndef as u8]), (2, code.finish())] {
                builder.add_function(FuncBuild {
                    name_str,
                    num_regs: 4,
                    num_params: count,
                    num_ics: 0,
                    num_upvalues: count,
                    flags: 0,
                    code: body,
                    handlers: vec![],
                });
            }
            builder.set_entry(0);
            let bytes = builder.finish();
            let view = ibex_bc::verify_module_header(&bytes).unwrap();
            ibex_bc::verify_function(&view, 1).unwrap();
            let fa = analyze(&view, 1).unwrap();
            assert!(fa.live_in[0].contains(0));
            let hints = Samples::from([
                ((1, REG, 0), Hint::Closure(1)),
                ((1, REG, 1), Hint::Integer),
                ((1, UV, 0), Hint::Integer),
                ((1, UV, 1), Hint::Integer),
            ]);
            assert_eq!(
                turns::lower(&view, &fa, 0, 3, hints).unwrap_err(),
                "loop lacks a complete checked backedge"
            );
        }
    }

    #[test]
    fn hints_require_one_complete_exact_sample() {
        let good = "noise\nibex-turn abc 7:18\nibex-turn 7 r 0 V6\nibex-turn end\n";
        assert_eq!(
            read_sample(good, "abc").unwrap().2[&(7, REG, 0)],
            Hint::View(6)
        );
        assert!(read_sample(good, "abcd").is_err());
        assert!(read_sample(&good.replace("ibex-turn end", ""), "abc").is_err());
        assert!(read_sample(&good.replace("V6", "F357;"), "abc").is_err());
        assert!(read_sample(&good.replace("V6", "V6\nibex-turn 7 r 0 I"), "abc").is_err());
    }
}
