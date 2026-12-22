//! @ref LLP 0037.000#103 — compare the final linked region, deliberate
//! rollbacks and empty native selection on the same bytecode.
#![cfg(all(target_arch = "aarch64", target_os = "macos"))]
use std::{
    fs,
    process::{Command, Output},
};

const PROGRAM: &str = include_str!("ibex4/chain.js");

fn check(out: Output) -> Output {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

fn observed(out: &Output) -> (bool, Vec<u8>, Vec<String>) {
    let log = String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter(|s| !s.starts_with("ibex-turn"))
        .map(str::to_owned)
        .collect();
    (out.status.success(), out.stdout.clone(), log)
}

#[test]
#[ignore = "requires clang and IBEX_AOT_RT_LIB built with the aot-turns feature"]
fn typed_turn_effects_and_recovery() {
    let dir = std::env::temp_dir().join(format!("ibex-turn-test-{}", getrandom::u64().unwrap()));
    fs::create_dir(&dir).unwrap();
    let compiler = dir.join("ibex3c");
    fs::copy(env!("CARGO_BIN_EXE_ibex3c"), &compiler).unwrap();
    fs::copy(
        std::env::var_os("IBEX_AOT_RT_LIB").unwrap(),
        dir.join("libibex_aot_rt.a"),
    )
    .unwrap();
    fs::write(dir.join("chain.mjs"), PROGRAM).unwrap();
    fs::write(dir.join("none.json"), "[]").unwrap();
    let run = |k: &str, args: &[&str]| {
        Command::new(dir.join(k))
            .current_dir(&dir)
            .arg("--print-fuel")
            .args(args)
            .output()
            .unwrap()
    };
    check(
        Command::new(&compiler)
            .current_dir(&dir)
            .args(["chain.mjs", "-o", "chain.ibc"])
            .output()
            .unwrap(),
    );
    let bytes = fs::read(dir.join("chain.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let (f, h) = (0..view.header.num_functions)
        .find_map(|i| {
            use ibex_bc::decode::DecodedOp::{GetLength, Jmp};
            let fa = ibex_aot::analyze::analyze_function(&view, i).ok()?;
            if !fa.handlers.is_empty() {
                return None;
            }
            fa.insts.iter().find_map(|x| match x.op {
                Jmp { target }
                    if target < x.pc
                        && matches!(fa.insts[fa.pc_to_idx[&target]].op, GetLength { .. }) =>
                {
                    Some((i, target))
                }
                _ => None,
            })
        })
        .unwrap();
    let compile = |k: &str, profile: &str| {
        let mut cmd = Command::new(&compiler);
        cmd.current_dir(&dir).args([
            "chain.mjs",
            "--aot=ssa",
            "--aot-select",
            if k == "empty" { "none.json" } else { "all" },
            "-o",
            k,
        ]);
        cmd.env_remove("IBEX_AOT_TURN_TRAIN")
            .env_remove("IBEX_AOT_TURN_USE")
            .env_remove("IBEX_AOT_TURN_LOG")
            .env_remove("IBEX_AOT_TURN_RANK")
            .env_remove("IBEX_AOT_TURN_TRACE");
        if k == "train" {
            cmd.env("IBEX_AOT_TURN_TRAIN", format!("{f}:{h}"));
        }
        if k == "discover" {
            cmd.env("IBEX_AOT_TURN_TRAIN", "auto");
        }
        if k == "no-rank" {
            cmd.env("IBEX_AOT_TURN_RANK", "129");
        }
        if !profile.is_empty() {
            cmd.env("IBEX_AOT_TURN_USE", profile)
                .env("IBEX_AOT_TURN_TRACE", "1");
        }
        if k == "force" {
            cmd.env("IBEX_AOT_TURN_LOG", "1");
        }
        cmd.output().unwrap()
    };
    check(compile("empty", ""));
    check(compile("train", ""));
    let sample = check(run("train", &[])).stderr;
    fs::write(dir.join("sample"), &sample).unwrap();
    check(compile("checked", "sample"));
    check(compile("force", "sample"));
    // @ref LLP 0037.000#107 — discover the same effectful region without
    // passing either its function index or its bytecode offset to training.
    check(compile("discover", ""));
    let profile = check(run("discover", &[])).stderr;
    fs::write(dir.join("profile"), &profile).unwrap();
    let picked = check(compile("picked", "profile"));
    assert!(String::from_utf8_lossy(&picked.stderr).contains(&format!("rank=0 {f}:{h} ")));
    assert!(!compile("no-rank", "profile").status.success());
    for args in [
        &[][..],
        &["--step-fuel", "3"],
        &["--step-fuel", "11"],
        &["--step-fuel", "47"],
        &["--step-fuel", "127"],
        &["--fuel", "578"],
        &["--fuel", "4000"],
    ] {
        let reference = run("empty", args);
        if args.is_empty() {
            let output = String::from_utf8_lossy(&reference.stdout);
            assert!(output.contains("[57600,240,238,479,57600,240,401"));
            assert!(output.contains("97,1,1,0,52680,0,0,238]"));
        }
        for k in ["checked", "force", "picked", "discover"] {
            let out = run(k, args);
            assert_eq!(observed(&out), observed(&reference), "{k} {args:?}");
            if args.is_empty() && k != "discover" {
                let log = String::from_utf8_lossy(&out.stderr);
                let field = if k != "force" {
                    "commits="
                } else {
                    "rollbacks="
                };
                assert!(
                    log.split(field)
                        .nth(1)
                        .unwrap()
                        .split_whitespace()
                        .next()
                        .unwrap()
                        .parse::<u32>()
                        .unwrap()
                        > 100
                );
            }
        }
    }
    let generic = run("checked", &["--no-lockdown"]);
    assert_eq!(
        observed(&generic),
        observed(&run("empty", &["--no-lockdown"]))
    );
    assert!(String::from_utf8_lossy(&generic.stderr).contains("commits=0 "));
    let mut stale = String::from_utf8(sample).unwrap();
    stale = stale.replacen("ibex-turn ", "ibex-turn bad", 1);
    fs::write(dir.join("stale"), stale).unwrap();
    assert!(!compile("wrong", "stale").status.success());
    fs::remove_dir_all(&dir).unwrap();
}

// @ref LLP 0037.000#113 — one call site alternates plain data, accessors,
// a different function and a throwing map override. A failed prefix must
// preserve the iterator key and publish no speculative scratch registers.
#[test]
#[ignore = "requires clang and IBEX_AOT_RT_LIB built with the aot-turns feature"]
fn iterator_recovery_after_step() {
    let dir = std::env::temp_dir().join(format!("ibex-next-{}", getrandom::u64().unwrap()));
    fs::create_dir(&dir).unwrap();
    let compiler = dir.join("ibex3c");
    fs::copy(env!("CARGO_BIN_EXE_ibex3c"), &compiler).unwrap();
    fs::copy(
        std::env::var_os("IBEX_AOT_RT_LIB").unwrap(),
        dir.join("libibex_aot_rt.a"),
    )
    .unwrap();
    let source = include_str!("ibex4/next.js");
    fs::write(dir.join("rows.mjs"), source).unwrap();
    let compile = |name: &str, mode: &str| {
        let mut cmd = Command::new(&compiler);
        cmd.current_dir(&dir).args(["rows.mjs", "-o", name]);
        for key in ["TRAIN", "USE", "TRACE", "RANK"] {
            cmd.env_remove(format!("IBEX_AOT_TURN_{key}"));
        }
        if !mode.is_empty() {
            cmd.args(["--aot=ssa", "--aot-select", mode]);
        }
        if mode == "one" {
            cmd.env("IBEX_AOT_TURN_USE", "profile")
                .env("IBEX_AOT_TURN_TRACE", "1");
        }
        cmd.output().unwrap()
    };
    check(compile("input.ibc", ""));
    let bytes = fs::read(dir.join("input.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let id = |name: &str| {
        (0..view.header.num_functions)
            .find(|&i| {
                view.string_to_rust(view.function_meta(i).unwrap().name_str)
                    .as_deref()
                    == Some(name)
            })
            .unwrap()
    };
    let (caller, callee) = (id("visit"), id("score"));
    let fa = ibex_aot::analyze::analyze_function(&view, caller).unwrap();
    let call = fa
        .insts
        .iter()
        .find(|i| matches!(i.op, ibex_bc::decode::DecodedOp::Call { argc: 5, .. }))
        .unwrap();
    let last = call.pc + call.len - 1;
    fs::write(dir.join("none"), "[]").unwrap();
    fs::write(dir.join("one"), format!(r#"["fn#{callee}"]"#)).unwrap();
    let profile = |hash: u64| {
        fs::write(
            dir.join("profile"),
            format!(
                "# ibex-pgo-feedback v1\n# hash={hash:016x}\ncall {caller} {last} {callee} 80\n"
            ),
        )
        .unwrap()
    };
    let hash = ibex_aot::fnv1a64(&bytes);
    profile(hash ^ 1);
    assert!(!compile("stale", "one").status.success());
    profile(hash);
    check(compile("plain", "none"));
    check(compile("region", "one"));
    for args in [
        &[][..],
        &["--step-fuel", "1"],
        &["--step-fuel", "3"],
        &["--step-fuel", "17"],
        &["--fuel", "540"],
        &["--fuel", "829"],
        &["--fuel", "830"],
        &["--no-lockdown"],
    ] {
        let run = |name: &str| {
            Command::new(dir.join(name))
                .arg("--print-fuel")
                .args(args)
                .output()
                .unwrap()
        };
        let a = run("plain");
        let b = run("region");
        assert_eq!(observed(&a), observed(&b), "{args:?}");
        if args.is_empty() {
            assert!(b.status.success());
            assert!(String::from_utf8_lossy(&b.stdout).contains(r#""closed",89"#));
            assert!(String::from_utf8_lossy(&b.stderr).contains("visits=328 commits=158"));
        }
    }
    fs::remove_dir_all(dir).unwrap();
}
