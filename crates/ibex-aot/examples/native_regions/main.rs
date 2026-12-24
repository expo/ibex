//! Offline Laser S optimizer and recovery experiment. No plan enters the VM.
//! @ref LLP 0037.000.001#use-laser-s-for-the-optimizer-and-recovery-planner — run and validate separately.
mod budget;
mod capacity;
mod input;
mod profile;
mod publication;
mod schema;
mod validate;

use ibex_aot::{load_pgo_feedback, program::Program};
use ibex_bc::verify_module_header;
use input::Input;
use std::io::{Read, Write};
use std::path::Path;
use validate::{output_size, validate};

fn run() -> Result<(), String> {
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    let policy = args.first().and_then(|arg| capacity::Policy::parse(arg));
    let publish = args.first().is_some_and(|arg| arg == "--publish");
    let compact = policy.is_some() || publish;
    let demand = args.first().is_some_and(|arg| arg == "--demand");
    if demand || compact {
        args.remove(0);
    }
    let max_args = if compact { 3 } else { 5 };
    let planning =
        (2..=max_args).contains(&args.len()) && (args[0] == "emit" || args[0] == "verify");
    let pricing = !compact && args.len() == 7 && (args[0] == "price" || args[0] == "choose");
    if !planning && !pricing {
        return Err(
            "usage: native_regions [--demand] (emit|verify) MODULE.ibc [PROFILE.pgo [CALLS [VALUES]]]\n       native_regions (--capacity|--reserve|--selective|--publish) (emit|verify) MODULE.ibc [PROFILE.pgo]\n       native_regions [--demand] (price|choose) MODULE.ibc PROFILE.pgo CALLS VALUES BASE_REPLY FULL_REPLY".into(),
        );
    }
    let ibc = std::fs::read(&args[1]).map_err(|e| e.to_string())?;
    let view = verify_module_header(&ibc).map_err(|e| format!("invalid bytecode: {e}"))?;
    let profile = args
        .get(2)
        .map(|s| load_pgo_feedback(Path::new(s)))
        .transpose()?;
    let program = Program::analyze(&view, profile.as_ref())?;
    if profile
        .as_ref()
        .is_some_and(|p| p.module_hash == 0 || p.module_hash != program.digest)
    {
        return Err("feedback does not match bytecode".into());
    }
    // @ref LLP 0037.000.001#19-price-operations-with-all-their-operands — charge every optional local check.
    // Keep the original feedback for call prediction. Use only counted
    // observations to speculate on the results of local operations.
    let hints = profile.as_ref().filter(|_| !demand);
    let mut input = Input::from_program(&program, hints)?;
    if let Some(policy) = policy {
        return capacity::run(&program, &input, &ibc, args[0] == "emit", policy);
    }
    if publish {
        return publication::run(&program, &input, &ibc, args[0] == "emit");
    }
    input.demand = demand;
    let mut sites = if pricing {
        vec![0u64; input.ops.len()]
    } else {
        Vec::new()
    };
    for (i, path) in args.iter().enumerate().skip(3).take(2) {
        let mut data = String::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(profile::MAX_BYTES + 1).read_to_string(&mut data))
            .map_err(|e| e.to_string())?;
        if data.len() as u64 > profile::MAX_BYTES {
            return Err("observations exceed trial limit".into());
        }
        if i == 3 {
            input.graph.votes = profile::read(&program, &input, &ibc, &data, |at, n| {
                if pricing {
                    sites[at] += u64::from(n)
                }
            })?;
        } else {
            input.graph.locals = profile::definitions(&input, &ibc, &data)?;
        }
    }
    if pricing {
        return budget::run(&program, input, &ibc, &sites, &args);
    }
    let request = input.encode(&ibc);
    if args[0] == "emit" {
        return std::io::stdout()
            .lock()
            .write_all(&request)
            .map_err(|e| e.to_string());
    }
    let mut response = Vec::new();
    std::io::stdin()
        .lock()
        .take(output_size(&input) as u64 + 1)
        .read_to_end(&mut response)
        .map_err(|e| e.to_string())?;
    let stats = validate(&program, &input, &request, &response)?;
    println!(
        "{} operations, {} exceptional edges, {stats:?}",
        input.ops.len() - 1,
        input.handlers.len()
    );
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            std::process::ExitCode::FAILURE
        }
    }
}
