//! Behavior that only differs from Unix because of Windows paths and pipes.
use super::{Command, TempDir, ibex_bin};
use std::fs;

fn run(dir: &TempDir, args: &[&str]) -> String {
    let out = crate::compat::trusted(Command::new(ibex_bin()))
        .current_dir(dir.path())
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn copying_onto_a_hard_link_keeps_the_contents() {
    let dir = TempDir::new("hard-link");
    fs::write(dir.path().join("copy.cjs"), r#"
const fs = require("node:fs");
fs.writeFileSync("a", "contents");
fs.linkSync("a", "b");
fs.copyFileSync("a", "b");
console.log(fs.readFileSync("a", "utf8"), process.execPath.startsWith("\\\\?\\"));
"#).unwrap();
    assert_eq!(run(&dir, &["copy.cjs"]), "contents false\n");
}

#[test]
fn test_globs_match_inside_a_directory() {
    let dir = TempDir::new("test-glob");
    fs::create_dir(dir.path().join("sub")).unwrap();
    for name in ["sub/one.check.cjs", "sub/two.check.cjs", "sub/other.cjs"] {
        fs::write(dir.path().join(name), "require('node:test')('t', () => {});").unwrap();
    }
    let out = run(&dir, &["--test", "--test-reporter=tap", "sub/*.check.cjs"]);
    assert!(out.contains("# pass 2\n") && !out.contains("other"), "{out}");
}

#[test]
fn forked_children_exchange_large_messages_and_report_failures() {
    let dir = TempDir::new("windows-fork");
    fs::write(dir.path().join("child.cjs"), r#"
process.on("message", m => {
  if (m === "crash") process.exit(7);
  process.send({size:m.text.length, fd:process.env.IBEX_CHANNEL_HANDLE});
  // A small frame must survive an immediate exit.
  if (m.last) { process.send("bye"); process.exit(3); }
});
"#).unwrap();
    fs::write(dir.path().join("main.cjs"), r#"
const {fork} = require("node:child_process"), net = require("node:net");
const text = "x".repeat(3 << 20);
async function talk(serialization) {
  const child = fork("child.cjs", {serialization}), got = [];
  child.on("message", m => got.push(m));
  child.send({text});
  child.send({text, last:true});
  const code = await new Promise(done => child.on("close", done));
  console.log(serialization, JSON.stringify(got), code, child.connected);
}
(async () => {
  await Promise.all([talk("json"), talk("advanced")]);
  const child = fork("child.cjs");
  const server = net.createServer().listen(0, "127.0.0.1", () => {
    let code;
    try { child.send("socket", server, e => { if (e) code = e.code; }); } catch (e) { code = e.code; }
    server.close();
    setImmediate(() => { console.log(code); child.send("crash"); });
  });
  child.on("exit", code => console.log("exit", code));
})();
"#).unwrap();
    let out = run(&dir, &["main.cjs"]);
    let mut lines: Vec<_> = out.lines().collect();
    lines[..2].sort_unstable();
    let got = r#"[{"size":3145728},{"size":3145728},"bye"] 3 false"#;
    assert_eq!(lines, [&format!("advanced {got}"), &format!("json {got}"), "ENOTSUP", "exit 7"]);
}
