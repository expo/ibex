//! Cross-product Authoring Diaries v2 conformance & CLI E2E tests for `ibex3c feedback`.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn ibex3c_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_ibex3c"))
}

fn make_temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ibex3c-fb-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_ibex3c(cwd: &PathBuf, cfg: &PathBuf, sid: &str, args: &[&str]) -> std::process::Output {
    Command::new(ibex3c_bin())
        .args(args)
        .current_dir(cwd)
        .env("IBEX3_FEEDBACK_CONFIG_DIR", cfg)
        .env("IBEX3_FEEDBACK_SESSION", sid)
        .env_remove("IBEX3_FEEDBACK")
        .env_remove("IBEX3_FEEDBACK_AUTO_SEND")
        .env_remove("IBEX3_FEEDBACK_TOKEN")
        .env_remove("CI")
        .env_remove("CODEX_SANDBOX")
        .env_remove("CODEX_THREAD_ID")
        .env_remove("CLAUDECODE")
        .output()
        .unwrap()
}

#[test]
fn ibex3c_feedback_lifecycle_redaction_and_identifier_free_surface() {
    let dir = make_temp("lifecycle");
    let cfg = make_temp("cfg");
    let sid = "ibex-test-sess-1";

    // Init git repo
    Command::new("git").args(["init", "-q"]).current_dir(&dir).status().unwrap();
    Command::new("git").args(["config", "user.email", "t@example.com"]).current_dir(&dir).status().unwrap();
    Command::new("git").args(["config", "user.name", "T"]).current_dir(&dir).status().unwrap();
    fs::write(dir.join("secretPayrollCalc.ts"), "export const secretPayrollRate = 42;\n").unwrap();
    Command::new("git").args(["add", "."]).current_dir(&dir).status().unwrap();
    Command::new("git").args(["commit", "-q", "-m", "seed"]).current_dir(&dir).status().unwrap();

    // Begin session
    let begin = run_ibex3c(&dir, &cfg, sid, &["feedback", "begin", "--label", "eval-ibx"]);
    assert!(begin.status.success(), "begin failed: {}", String::from_utf8_lossy(&begin.stderr));

    // Trigger 2 failed compiles + 1 passing compile (retry streak) + modify a file (diff-check)
    fs::write(dir.join("broken.ts"), "export const x = (;\n").unwrap();
    assert!(!run_ibex3c(&dir, &cfg, sid, &["broken.ts", "-o", "out.ibc"]).status.success());
    assert!(!run_ibex3c(&dir, &cfg, sid, &["broken.ts", "-o", "out.ibc"]).status.success());
    fs::write(dir.join("broken.ts"), "export const x: number = 1;\n").unwrap();
    assert!(run_ibex3c(&dir, &cfg, sid, &["broken.ts", "-o", "out.ibc"]).status.success());

    // Audit MUST exit 2 (retry streak r-001 + diff-check unresolved)
    let audit_fail = run_ibex3c(&dir, &cfg, sid, &["feedback", "audit"]);
    assert_eq!(audit_fail.status.code(), Some(2));

    // Record note containing secret vector -> MUST be redacted!
    let note = run_ibex3c(
        &dir,
        &cfg,
        sid,
        &[
            "feedback",
            "note",
            "--kind",
            "workaround",
            "--for",
            "r-001",
            "Fixed parse error after seeing Authorization: Bearer tok_live_9876543210abcdef123456",
        ],
    );
    assert!(note.status.success());

    // Audit now exits 0!
    let audit_ok = run_ibex3c(&dir, &cfg, sid, &["feedback", "audit", "--json"]);
    assert!(audit_ok.status.success());
    let audit_json: serde_json::Value = serde_json::from_slice(&audit_ok.stdout).unwrap();
    assert_eq!(audit_json["summary"]["unexplainedReceipts"], 0);
    assert_eq!(audit_json["summary"]["explainedReceipts"], 2);
    assert_eq!(audit_json["summary"]["ackedReceipts"], 0);

    // Tier 2 --surface preview MUST be identifier-free (zero `secretPayrollCalc` / `secretPayrollRate`)
    let preview = run_ibex3c(
        &dir,
        &cfg,
        sid,
        &[
            "feedback",
            "preview",
            "--surface",
            "--repro-url",
            "https://user:pass@github.com/expo/ibex3?token=leak#top",
        ],
    );
    assert!(preview.status.success());
    let preview_str = String::from_utf8_lossy(&preview.stdout);
    assert!(!preview_str.contains("tok_live_9876543210abcdef123456"), "secret leaked in preview");
    assert!(preview_str.contains("[redacted]"));
    assert!(!preview_str.contains("secretPayroll"), "Tier 2 leaked user identifier");
    let parsed: serde_json::Value = serde_json::from_str(&preview_str).unwrap();
    assert_eq!(parsed["schemaVersion"], 2);
    assert_eq!(parsed["product"], "ibex3");
    assert_eq!(parsed["tier"], 2);
    assert_eq!(parsed["reproUrl"], "https://github.com/expo/ibex3");
    assert_eq!(parsed["surfaceSummary"]["kind"], "ibex3-structural-v1");

    // Non-TTY send under default `ask` MUST stage locally
    let send_ask = run_ibex3c(&dir, &cfg, sid, &["feedback", "send", "--yes"]);
    assert!(send_ask.status.success());
    assert!(String::from_utf8_lossy(&send_ask.stdout).contains("Staged at"));

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&cfg);
}

#[test]
fn ibex3c_conforms_to_shared_redaction_vectors() {
    let vec_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/feedback_redaction.json");
    let json: serde_json::Value = serde_json::from_str(&fs::read_to_string(vec_path).unwrap()).unwrap();
    let dir = make_temp("vec");
    let cfg = make_temp("vec-cfg");
    let sid = "ibex-vec-sess";
    assert!(run_ibex3c(&dir, &cfg, sid, &["feedback", "begin"]).status.success());

    for case in json["redactionCases"].as_array().unwrap() {
        let input: String = if let Some(s) = case.get("input").and_then(|v| v.as_str()) {
            s.to_owned()
        } else {
            case["inputParts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect::<Vec<_>>()
                .join("")
        };
        let name = case["name"].as_str().unwrap();
        let res = run_ibex3c(&dir, &cfg, sid, &["feedback", "note", "--kind", "rough", "--", &input]);
        assert!(res.status.success(), "case `{name}` note failed");
    }
    let preview = run_ibex3c(&dir, &cfg, sid, &["feedback", "preview"]);
    assert!(preview.status.success());
    let parsed: serde_json::Value = serde_json::from_slice(&preview.stdout).unwrap();
    let items = parsed["items"].as_array().unwrap();
    for (idx, case) in json["redactionCases"].as_array().unwrap().iter().enumerate() {
        let name = case["name"].as_str().unwrap();
        let summary = items[idx]["summary"].as_str().unwrap();
        if let Some(forb) = case.get("mustNotContain").and_then(|v| v.as_array()) {
            for f in forb {
                let needle = f.as_str().unwrap();
                assert!(!summary.contains(needle), "case `{name}` leaked `{needle}` in `{summary}`");
            }
        }
        if let Some(req) = case.get("mustContain").and_then(|v| v.as_array()) {
            for r in req {
                let needle = r.as_str().unwrap();
                assert!(summary.contains(needle), "case `{name}` missing `{needle}` in `{summary}`");
            }
        }
    }

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&cfg);
}
