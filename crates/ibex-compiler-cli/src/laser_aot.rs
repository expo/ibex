//! `--aot=laser`: the whole program goes to the engine in `laser/`, which is written in Laser and shares nothing with this one yet.
//! It is a program of its own, built by `laser/build.sh`. Without it this says so and compiles nothing.

use std::{env, ffi::OsString, path::PathBuf, process::Command};

pub fn asked(args: &[OsString]) -> bool {
    args.iter().any(|a| a == "--aot=laser")
}

/// `$IBEX_LASER`, or `laser/cc` beside this program.
fn engine() -> Result<PathBuf, String> {
    let beside = || Some(env::current_exe().ok()?.parent()?.join("laser/cc"));
    let path = env::var_os("IBEX_LASER")
        .map(PathBuf::from)
        .or_else(beside)
        .unwrap_or_default();
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!(
            "--aot=laser needs its engine at {}: laser/build.sh builds it",
            path.display()
        ))
    }
}

fn command(args: &[OsString], engine: PathBuf) -> Result<Command, String> {
    let (mut input, mut output, mut rest) = (None, None, Vec::new());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--aot=laser") => {}
            Some("-o") => output = Some(args.next().ok_or("-o requires a path")?),
            Some("--aot-no-lockdown") => rest.push("--no-lockdown".into()),
            Some(a)
                if matches!(
                    a,
                    "--script" | "--allow-all" | "--allow-unhandled-rejections"
                ) || a.starts_with("--allow=")
                    || a.starts_with("--max-heap-mb=") =>
            {
                rest.push(arg.clone())
            }
            Some(a) if a.starts_with('-') => {
                return Err(format!("{a} isn't there for --aot=laser"))
            }
            _ if input.is_none() => input = Some(arg),
            _ => return Err("--aot=laser compiles one program at a time".into()),
        }
    }
    let mut command = Command::new(engine);
    command
        .arg(input.ok_or("--aot=laser requires a program")?)
        .arg("-o")
        .arg(output.ok_or("--aot requires -o <output_bin>")?)
        .args(rest);
    Ok(command)
}

pub fn run(args: &[OsString]) -> Result<u8, String> {
    let status = command(args, engine()?)?
        .status()
        .map_err(|e| format!("cannot run the Laser engine: {e}"))?;
    Ok(u8::try_from(status.code().unwrap_or(2)).unwrap_or(2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built(args: &[&str]) -> Result<Vec<String>, String> {
        let args: Vec<OsString> = args.iter().map(Into::into).collect();
        Ok(command(&args, "cc".into())?
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect())
    }

    #[test]
    fn hands_over_what_it_knows_and_refuses_the_rest() {
        assert_eq!(
            built(&[
                "a.ts",
                "--aot=laser",
                "-o",
                "a",
                "--aot-no-lockdown",
                "--allow=print",
                "--allow-unhandled-rejections"
            ])
            .unwrap(),
            [
                "a.ts",
                "-o",
                "a",
                "--no-lockdown",
                "--allow=print",
                "--allow-unhandled-rejections"
            ]
        );
        for bad in [
            &["a.ts", "--aot=laser"][..],
            &["--aot=laser", "-o", "a"],
            &["a.ts", "b.ts", "--aot=laser", "-o", "a"],
            &["a.ts", "--aot=laser", "-o", "a", "--aot-select", "all"],
        ] {
            assert!(built(bad).is_err(), "{bad:?}");
        }
    }
}
