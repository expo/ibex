use super::*;

/// A compiled program fails on an uncaught asynchronous error, as it does under `ibex3`.
#[test]
fn uncaught_rejections_fail_the_process() {
    let rt = ensure_aot_rt_lib();
    let dir = TempDir::new("rejections");
    for (i, (src, code, report)) in [
        ("await 0; missing.now();", 1, "ReferenceError: missing is not defined"),
        ("Promise.reject(new TypeError('left'));", 1, "rejection: "),
        ("Promise.reject(7);", 1, "rejection: 7"),
        ("for (let i = 0; i < 100; i++) Promise.reject(i); 0;", 1, "more unhandled promise rejections"),
        ("const p = Promise.reject(1); p.catch(() => {}); await 0;", 0, ""),
        ("try { await Promise.reject(1); } catch {}", 0, ""),
    ]
    .into_iter()
    .enumerate()
    {
        let ibc = compile_js(&format!("print('ran');\n{src}"));
        for trimmed in [false, true] {
            let bin = dir.path().join(format!("r{i}{trimmed}")).with_extension(EXE_EXTENSION);
            let options = CompileAotOptions {
                optimize_size: trimmed,
                rt_lib_path: Some(rt.clone()),
                ..CompileAotOptions::default()
            };
            compile_aot_binary(&ibc, &bin, &options).unwrap();
            for args in [&[][..], &["--step-fuel", "3"]] {
                let out = Command::new(&bin).args(args).env("IBEX_GC_STRESS", "1").output().unwrap();
                let stderr = String::from_utf8_lossy(&out.stderr);
                assert_eq!(out.status.code(), Some(code), "{src} {trimmed} {args:?}: {stderr}");
                assert_eq!(String::from_utf8_lossy(&out.stdout), "ran\n", "{src}");
                assert!(stderr.contains(report), "{src} {trimmed} {args:?}: {stderr}");
                assert_eq!(stderr.is_empty(), code == 0, "{src}: {stderr}");
            }
        }
    }
}
