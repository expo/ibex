//! Offline Laser S optimizer and recovery experiment. No plan enters the VM.
//! @ref LLP 0037.000.001#use-laser-s-for-the-optimizer-and-recovery-planner — run and validate separately.
mod input;
mod schema;
mod validate;

use ibex_aot::{load_pgo_feedback, program::Program};
use ibex_bc::verify_module_header;
use input::Input;
use std::io::{Read, Write};
use std::path::Path;
use validate::{output_size, validate};

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if !(2..=3).contains(&args.len()) || (args[0] != "emit" && args[0] != "verify") {
        return Err("usage: native_regions (emit|verify) MODULE.ibc [PROFILE.pgo]".into());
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
    let input = Input::from_program(&program, profile.as_ref())?;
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
