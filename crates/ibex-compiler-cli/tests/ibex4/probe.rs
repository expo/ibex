use super::*;

/// Census entries do not count direct native calls. Relink a diagnostic
/// copy to distinguish child entry from a path that always declines.
pub(super) fn check_entry(dir: &Path, mode: &str) {
    let code = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
    let marker = if dir.join("inline.json").is_file() {
        let start = code
            .find("u, NULL)) return 0;")
            .expect("unselected closure");
        let end = start + code[start..].find(" return 1;").expect("successful return");
        &code[start..end]
    } else if code.contains("34u,0,&tmp))") && code.contains("goto general_fields;") {
        let start = code.find("34u,0,&tmp))").unwrap();
        &code[start..=start + code[start..].find(';').unwrap()]
    } else if code.contains("goto general_fields;") {
        let start = code.find("    *out=b").expect("numeric return");
        &code[start..=start + code[start..].find(';').unwrap()]
    } else if mode == "scan" {
        "if (_n) {"
    } else if mode == "check-static-length" {
        let pos = code.find("if(ib4_bound_length(").expect("bound getter");
        &code[pos..=pos + code[pos..].find('{').unwrap()]
    } else if matches!(mode, "check-demand" | "check-static-demand" | "check-static-sites") {
        "cv=PTAG_OBJECT|layout->methods[0].closure;"
    } else if matches!(mode, "check-index" | "check-producer") {
        let pos = code.find("pos=layout->numbers[").expect("unboxed index");
        &code[pos..=pos + code[pos..].find(';').unwrap()]
    } else if matches!(mode, "check-cursor" | "check-static-cursor") {
        "memcpy(s->pos,&packed,4);"
    } else if mode == "check-collections" {
        let start = code
            .find("((ib4_lookup(vm,cage,ics[")
            .expect("collection read");
        &code[start..=start + code[start..].find('{').unwrap()]
    } else if mode == "check-private" {
        "if (_path_status) { --budget;"
    } else if mode == "check-search" {
        "--(*left);"
    } else if mode == "check-restart" {
        "*committed=1;"
    } else if mode == "check-leaves" {
        // Success after both the call guard and the empty write log.
        "&remaining,out,&journal) && !journal.count) {"
    } else if mode == "check-static" {
        let start = code
            .find("if (!aot_store_slot(vm,c,place.storage,place.offset,")
            .expect("pinned field store");
        &code[start..=start + code[start..].find(';').unwrap()]
    } else if mode == "check-change" {
        "memcpy(a+OFF_HDR_EXTRA,&n,4);"
    } else if mode == "check-stamp" {
        "group->stamp=h;"
    } else if mode == "check-separated" {
        "/* disjoint store */"
    } else if mode == "check-dense" {
        "*out=PTAG_OBJECT|raw;"
    } else if mode == "check-scalars" {
        let pos = code.find("=layout->numbers[").expect("unboxed field load");
        &code[pos..=pos + code[pos..].find(';').unwrap()]
    } else if mode == "check-getters" {
        "tmp=f64_to_u64((double)(((int32_t)sv>>3)+1));"
    } else if matches!(mode, "check-fixed" | "check-demand-fixed") {
        "int32_t result=b[0];"
    } else if mode == "check-borrows" {
        "tmp=PTAG_OBJECT|layout->methods[1].closure;"
    } else if matches!(mode, "steps" | "check-steps") {
        "COUNT(turns);"
    } else if mode == "shared" {
        "budget-=spent-1u;"
    } else if mode == "check-rejections" {
        "rows += dropped;"
    } else if mode == "check-shared" {
        "window,ics,&budget);\n    if (done) {"
    } else if mode == "check-extent" {
        "ib4_box_i(x)!=tmp) __builtin_trap();"
    } else if mode == "check-headers" {
        "/* reuse row */"
    } else if mode == "check-carry" {
        "(int32_t)(uint32_t)tmp;"
    } else if mode == "check-integers" {
        "uint32_t raw=((uint32_t)n<<3)|STAG_SMI;"
    } else if mode == "trace-groups" {
        "*out=(Ib4Slot){(uint32_t)value,offset};"
    } else if mode == "methods" {
        "=result; budget-=ticks;"
    } else if matches!(mode, "pair" | "resolve" | "props") {
        "AotRes res=ib4_read_pair(vm,c,obj,atom,pic);"
    } else if mode == "reads" {
        "#ifdef IBEX_AOT_AUDIT_READS\n"
    } else if mode == "attest" {
        "*fn=PTAG_OBJECT|m->closure;"
    } else if mode == "witness" {
        "    data->raw=raw;"
    } else if mode == "inspect" {
        "*out=f64_to_u64(value);"
    } else if mode == "audit" {
        "*out=f64_to_u64((double)(((int32_t)v>>3)+1));"
    } else {
        "    --*left;\n"
    };
    let gate = if matches!(mode, "pair" | "resolve" | "props") {
        "if(res.status==2) "
    } else {
        ""
    };
    let report = if mode == "check-leaves" {
        r#"fprintf(stderr, "leaf %s\n", __func__);"#
    } else {
        r#"fputs("child entered\n",stderr);"#
    };
    let probe = code.replace(marker, &format!("{marker} {gate}{report}\n"));
    assert_ne!(probe.len(), code.len());
    fs::write(dir.join("probe.c"), format!("#include <stdio.h>\n{probe}")).unwrap();
    // Match the default AOT driver. The generated C can contain
    // __builtin_assume even when the system cc is GCC.
    let mut cc = Command::new("clang");
    cc.current_dir(dir).args([
        "-O0",
        "-ffp-contract=off",
        "-w",
        "probe.c",
        "libibex_aot_rt.a",
        "-o",
        "probe",
    ]);
    if cfg!(target_os = "linux") {
        cc.args(["-lm", "-ldl", "-lpthread"]);
    }
    // @ref LLP 0037.000#208 — exercise the checked prologue on the
    // same pair of helpers used by the optimized property reader.
    if mode == "props" && cfg!(target_os = "macos") {
        cc.args([
            "-fsanitize=undefined",
            "-fsanitize-trap=undefined",
            "-DIBEX_AOT_CHECK_FACTS",
        ]);
    }
    let build = cc.output().unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let probe = Command::new(dir.join("probe"))
        .args(["--no-lockdown", "--max-heap-mb", "1"])
        .output()
        .unwrap();
    assert!(probe.status.success());
    if mode == "check-leaves" {
        let log = String::from_utf8_lossy(&probe.stderr);
        let seen: std::collections::BTreeSet<_> = log
            .lines()
            .filter_map(|line| line.strip_prefix("leaf "))
            .collect();
        assert_eq!(seen.len(), 2, "{log}");
        return;
    }
    assert!(
        String::from_utf8_lossy(&probe.stderr)
            .matches("child entered")
            .count()
            >= 2,
        "{mode}"
    );
}
