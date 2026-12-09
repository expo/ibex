#!/usr/bin/env python3
"""Shared formal-proof audit engine invoked by `scripts/verify-proofs.sh` and `scripts/verify-proofs.test.sh`.

@ref LLP 0015.001#2-settled-scope-1b--bounded-repair--tcb-shrink-100150-loc — hardened zero-waiver proof audit
"""

from __future__ import annotations

import json
import pathlib
import re
import subprocess
import sys

# Strictly Lean's three standard kernel axioms only (zero sorryAx, zero native/compiler-trust).
ALLOWED_LEAN_AXIOMS = {
    "propext",
    "Classical.choice",
    "Quot.sound",
}

LEAN_FORBIDDEN_RE = re.compile(
    r"\baxiom\b"
    r"|@\s*\[[^\]]*\b(?:implemented_by|extern|csimp)\b"
    r"|\battribute\s*\[[^\]]*\b(?:implemented_by|extern|csimp)\b"
)

# Default-deny Verus cheat/waiver audit run on whitespace-collapsed raw source (no comment stripping).
VERUS_TOKEN_FORBIDDEN_RE = re.compile(
    r"\b(?:assume_?|admit|assume_specification|external_body|axiom)\b"
    r"|\bverifier\s*(?::|\()"
)

VERUS_PROOF_ONLY_FORBIDDEN_RE = re.compile(
    r"#\s*\[\s*cfg(?:_attr)?\b"
    r"|\bmacro_rules\s*!"
)

CORE_CFG_NOT_VERUS_RE = re.compile(
    r"#\s*\[\s*cfg\s*\(\s*not\s*\(\s*verus_keep_ghost\s*\)\s*\)\s*\]"
)

CORE_CFG_VERUS_ONLY_RE = re.compile(
    r"#\s*\[\s*cfg\s*\(\s*verus_keep_ghost\s*\)\s*\]"
)

CORE_CFG_ATTR_NOT_VERUS_DERIVE_RE = re.compile(
    r"#\s*\[\s*cfg_attr\s*\(\s*not\s*\(\s*verus_keep_ghost\s*\)\s*,\s*derive\s*\(\s*[A-Za-z0-9_,\s]+\s*\)\s*\)\s*\]"
)

CORE_CFG_ATTR_VERUS_SPEC_HEAD_RE = re.compile(
    r"#\s*\[\s*cfg_attr\s*\(\s*verus_keep_ghost\s*,\s*verus_spec\s*\("
)

ALLOWED_CORE_CFG_VERUS_PREFIXES = (
    "use vstd::prelude::*;",
    "use vstd::prelude::verus as verus_items;",
    "verus! {",
)

VERUS_EXTERNAL_INCLUDE_RE = re.compile(
    r'#\s*\[\s*path\s*=\s*"([^"]+)"\s*\]|\binclude!\s*\(\s*"([^"]+)"\s*\)'
)

CBMC_VACUOUS_ASSUME_RE = re.compile(
    r"\b__CPROVER_assume\s*\(\s*(?:0+[uUlL]*|false)\s*\)"
)

EXPECTED_SHARED_CORES = {
    "crates/ibex-value/src/value_core.rs",
    "crates/ibex-heap/src/ept_core.rs",
    "crates/ibex-bc/src/verify_core.rs",
    "crates/ibex-compile/src/package_policy_core.rs",
    "crates/ibex-vm/src/cap_table_core.rs",
}

# Explicit allowlist of documented #[cfg(not(verus_keep_ghost))] item prefixes in shared cores.
ALLOWED_CORE_CFG_PREFIXES_COMMON = (
    "macro_rules! verus_items",
)
ALLOWED_CORE_CFG_PREFIXES_CAP_TABLE = ALLOWED_CORE_CFG_PREFIXES_COMMON + (
    "#[derive(Clone, Debug)] pub struct CapTableCore",
    "impl Default for CapTableCore",
    "impl CapTableCore",
)


def collapse_ws(src: str) -> str:
    return re.sub(r"\s+", " ", src)


def audit_lean_output(axiom_out: str, formal_dir: pathlib.Path | None = None):
    forbidden_hits = []
    if formal_dir is not None:
        for p in sorted(formal_dir.rglob("*.lean")):
            if ".lake" in p.parts or "aristotle" in p.parts or p.name == "CheckAxioms.lean":
                continue
            flat = collapse_ws(p.read_text(encoding="utf-8"))
            for m in LEAN_FORBIDDEN_RE.finditer(flat):
                forbidden_hits.append(f"{p.name}:{m.group(0)}")
    theorems = 0
    sorry_count = 0
    unexpected = []
    for m in re.finditer(
        r"^'([^']+)' (?:depends on axioms: \[(.*?)\]|does not depend on any axioms)\s*$",
        axiom_out,
        flags=re.M | re.S,
    ):
        theorems += 1
        thm = m.group(1)
        body = m.group(2)
        if body is None:
            continue
        for ax in [a.strip() for a in body.split(",") if a.strip()]:
            if ax == "sorryAx" or ax.endswith(".sorryAx"):
                sorry_count += 1
            if ax not in ALLOWED_LEAN_AXIOMS:
                unexpected.append(f"{thm}->{ax}")
    return theorems, sorry_count, unexpected, forbidden_hits


def iter_cfg_attrs(flat: str):
    """Yield `(attr_text, end_index)` for every balanced `#[cfg...]` / `#[cfg_attr...]` attribute."""
    for m in re.finditer(r"#\s*\[\s*cfg(?:_attr)?\b", flat):
        i = flat.find("[", m.start())
        depth = 0
        in_str = False
        esc = False
        end = -1
        for j in range(i, len(flat)):
            ch = flat[j]
            if in_str:
                if esc:
                    esc = False
                elif ch == "\\":
                    esc = True
                elif ch == '"':
                    in_str = False
                continue
            if ch == '"':
                in_str = True
            elif ch == "[":
                depth += 1
            elif ch == "]":
                depth -= 1
                if depth == 0:
                    end = j + 1
                    break
        if end > 0:
            yield flat[m.start() : end], end


def is_sole_verus_spec_cfg_attr(attr: str) -> bool:
    """Return True iff `attr` is strictly `#[cfg_attr(verus_keep_ghost, verus_spec(...))]`."""
    m = CORE_CFG_ATTR_VERUS_SPEC_HEAD_RE.match(attr)
    if not m:
        return False
    depth = 1
    i = m.end()
    while i < len(attr) and depth > 0:
        if attr[i] == "(":
            depth += 1
        elif attr[i] == ")":
            depth -= 1
        i += 1
    if depth != 0:
        return False
    return re.fullmatch(r"\s*\)\s*\]", attr[i:]) is not None


def audit_verus_files(proof_paths: list[pathlib.Path], core_paths: list[pathlib.Path]) -> list[str]:
    hits = []
    seen_cores = {p.resolve() for p in core_paths}
    seen_proofs = {p.resolve() for p in proof_paths}
    extra_cores: list[pathlib.Path] = []
    for p in proof_paths:
        raw = p.read_text(encoding="utf-8")
        for m in VERUS_EXTERNAL_INCLUDE_RE.finditer(raw):
            rel = m.group(1) or m.group(2)
            target = (p.parent / rel).resolve()
            if not target.is_file():
                hits.append(f"{p.name}: unresolved external include/path {rel!r}")
            elif target not in seen_cores and target not in seen_proofs:
                seen_cores.add(target)
                extra_cores.append(target)
    all_cores = list(core_paths) + extra_cores
    for is_core, paths in ((False, proof_paths), (True, all_cores)):
        for p in paths:
            flat = collapse_ws(p.read_text(encoding="utf-8"))
            for m in VERUS_TOKEN_FORBIDDEN_RE.finditer(flat):
                hits.append(f"{p.name}: forbidden token {m.group(0)!r}")
            if not is_core:
                for m in VERUS_PROOF_ONLY_FORBIDDEN_RE.finditer(flat):
                    hits.append(f"{p.name}: forbidden proof construct {m.group(0)!r}")
            else:
                allowed = (
                    ALLOWED_CORE_CFG_PREFIXES_CAP_TABLE
                    if p.name == "cap_table_core.rs"
                    else ALLOWED_CORE_CFG_PREFIXES_COMMON
                )
                for attr, end_idx in iter_cfg_attrs(flat):
                    if not re.search(r"\bverus_keep_ghost\b", attr):
                        continue
                    tail = flat[end_idx:].lstrip()
                    if CORE_CFG_NOT_VERUS_RE.fullmatch(attr):
                        if not any(tail.startswith(pref) for pref in allowed):
                            hits.append(
                                f"{p.name}: undocumented #[cfg(not(verus_keep_ghost))] before {tail[:48]!r}"
                            )
                    elif CORE_CFG_VERUS_ONLY_RE.fullmatch(attr):
                        if not any(tail.startswith(pref) for pref in ALLOWED_CORE_CFG_VERUS_PREFIXES):
                            hits.append(
                                f"{p.name}: undocumented #[cfg(verus_keep_ghost)] before {tail[:48]!r}"
                            )
                    elif CORE_CFG_ATTR_NOT_VERUS_DERIVE_RE.fullmatch(attr):
                        continue
                    elif is_sole_verus_spec_cfg_attr(attr):
                        continue
                    else:
                        hits.append(
                            f"{p.name}: forbidden verus cfg construct {attr[:80]!r}"
                        )
    return hits


SMT_TOK_RE = re.compile(r';[^\n]*|"(?:""|[^"])*"|\(|\)|[^\s()]+')


def parse_smt2_top_forms(src: str) -> list[str]:
    """Split an SMT-LIB2 file into balanced top-level S-expressions."""
    forms, depth, start = [], 0, -1
    for m in SMT_TOK_RE.finditer(src):
        tok = m.group(0)
        if tok.startswith(";"):
            continue
        if tok == "(":
            if depth == 0:
                start = m.start()
            depth += 1
        elif tok == ")":
            depth -= 1
            if depth < 0:
                raise ValueError(f"unmatched ')' at offset {m.start()}")
            if depth == 0:
                forms.append(src[start : m.end()])
        elif depth == 0:
            raise ValueError(f"unexpected top-level token {tok!r} at offset {m.start()}")
    if depth != 0:
        raise ValueError("unbalanced parentheses in SMT-LIB2 file")
    return forms


def run_z3(z3_bin: str, smt_src: str, expect: str, count: int, label: str) -> list[str]:
    r = subprocess.run([z3_bin, "-in"], input=smt_src, text=True, capture_output=True)
    if r.returncode != 0:
        return [f"{label}: z3 exited {r.returncode}: {r.stderr.strip()}"]
    lines = [ln.strip() for ln in r.stdout.splitlines() if ln.strip()]
    if len(lines) != count or any(ln != expect for ln in lines):
        return [f"{label}: expected {count} {expect!r}, got {lines!r}"]
    return []


def audit_z3_file(smt_path: pathlib.Path, z3_bin: str, expected_unsat: int) -> tuple[int, list[str]]:
    src = smt_path.read_text(encoding="utf-8")
    try:
        forms = parse_smt2_top_forms(src)
    except ValueError as exc:
        return 0, [f"{smt_path.name}: {exc}"]

    errors, vac_forms, block = [], [], None
    declared_syms: set[str] = set()
    block_syms: set[str] = set()
    for form in forms:
        hm = re.match(r"^\(\s*([^\s()]+)", form)
        head = hm.group(1) if hm else ""
        if head in ("declare-const", "declare-fun", "define-fun"):
            sm = re.match(r"^\(\s*(?:declare-const|declare-fun|define-fun)\s+([^\s()]+)", form)
            if sm:
                (block_syms if block is not None else declared_syms).add(sm.group(1))
        if re.match(r"^\(\s*assert\s+false\s*\)$", collapse_ws(form)):
            errors.append(f"{smt_path.name}: forbidden literal (assert false)")
        if head == "check-sat-assuming":
            errors.append(f"{smt_path.name}: forbidden (check-sat-assuming ...)")
        if head == "push":
            if block is not None:
                errors.append(f"{smt_path.name}: nested (push) not permitted")
            block = [form]
            block_syms = set()
        elif head == "pop":
            if block is None:
                errors.append(f"{smt_path.name}: unbalanced (pop)")
                continue
            block.append(form)
            checks = [i for i, f in enumerate(block) if re.match(r"^\(\s*check-sat\s*\)$", collapse_ws(f))]
            any_check = [i for i, f in enumerate(block) if re.match(r"^\(\s*check-sat\b", f)]
            if len(any_check) != len(checks):
                errors.append(f"{smt_path.name}: only bare (check-sat) is permitted")
            asserts = [i for i, f in enumerate(block) if checks and i < checks[0] and re.match(r"^\(\s*assert\b", f)]
            if len(checks) != 1 or not asserts:
                errors.append(f"{smt_path.name}: push/pop block must have 1 (check-sat) and >=1 (assert)")
            elif len(asserts) == 1:
                a_src = block[asserts[0]]
                all_syms = declared_syms | block_syms
                toks = set(re.findall(r"[^\s()]+", a_src))
                if not (toks & all_syms):
                    errors.append(f"{smt_path.name}: single-assert block references no declared symbols")
                else:
                    # Extract body of `(assert <body>)`. If top-level `(and h1 ... goal)`, drop last conjunct
                    # so contradictory bundled hypotheses fail vacuity; otherwise drop the single assert.
                    inner = a_src.strip()[1:-1].strip()
                    body = inner[len("assert"):].strip()
                    if re.match(r"^\(\s*and\b", body):
                        # Split `(and c1 c2 ... cn)` balanced top-level conjuncts
                        and_inner = body[1:-1].strip()
                        and_rest = re.sub(r"^and\b", "", and_inner, count=1).strip()
                        try:
                            conjuncts = []
                            cur_depth, c_start = 0, -1
                            for cm in SMT_TOK_RE.finditer(and_rest):
                                ct = cm.group(0)
                                if ct.startswith(";"):
                                    continue
                                if ct == "(":
                                    if cur_depth == 0:
                                        c_start = cm.start()
                                    cur_depth += 1
                                elif ct == ")":
                                    cur_depth -= 1
                                    if cur_depth == 0:
                                        conjuncts.append(and_rest[c_start : cm.end()])
                                elif cur_depth == 0:
                                    conjuncts.append(ct)
                        except ValueError:
                            conjuncts = []
                        if len(conjuncts) >= 2:
                            rewritten = f"(assert (and {' '.join(conjuncts[:-1])}))"
                            vac_forms.extend(
                                rewritten if i == asserts[0] else f
                                for i, f in enumerate(block)
                            )
                        else:
                            vac_forms.extend(f for i, f in enumerate(block) if i != asserts[0])
                    else:
                        vac_forms.extend(f for i, f in enumerate(block) if i != asserts[0])
            else:
                # Drop only the final negated-goal assert; earlier hypotheses must remain sat.
                vac_forms.extend(f for i, f in enumerate(block) if i != asserts[-1])
            block = None
            block_syms = set()
        elif block is not None:
            block.append(form)
        else:
            if head == "assert":
                errors.append(f"{smt_path.name}: forbidden top-level (assert ...) outside (push)...(pop)")
            vac_forms.append(form)

    if block is not None:
        errors.append(f"{smt_path.name}: unclosed (push)")
    if errors:
        return 0, errors

    errors += run_z3(z3_bin, src, "unsat", expected_unsat, smt_path.name)
    errors += run_z3(z3_bin, "\n".join(vac_forms) + "\n", "sat", expected_unsat, f"{smt_path.name} (vacuity)")
    return (0 if errors else expected_unsat), errors


def audit_cbmc_file(c_path: pathlib.Path) -> list[str]:
    flat = collapse_ws(c_path.read_text(encoding="utf-8"))
    return [
        f"{c_path.name}: vacuous assume {m.group(0)!r}"
        for m in CBMC_VACUOUS_ASSUME_RE.finditer(flat)
    ]


def check_ledger_consistency(
    ledger_path: pathlib.Path,
    root: pathlib.Path,
    live_lean: int,
    live_z3_fpbv: int,
    live_z3_bv: int,
    live_verus: int,
    live_verus_ver: str,
    live_z3_ver: str,
    live_cbmc: int,
    live_cbmc_proofs: list[str],
) -> list[str]:
    if not ledger_path.is_file():
        return ["VERIFICATION.json missing"]
    data = json.loads(ledger_path.read_text(encoding="utf-8"))
    errors = []
    if data.get("schema_version") != 1:
        errors.append(f"unexpected schema_version={data.get('schema_version')}")
    if data.get("dirty_files_at_generation") != 0:
        errors.append(
            f"VERIFICATION.json generated from dirty tree ({data.get('dirty_files_at_generation')})"
        )

    toolchain = (root / "formal" / "lean-toolchain").read_text(encoding="utf-8").strip()
    m_ver = re.search(r"v(\d+\.\d+\.\d+)", toolchain)
    provers = data.get("provers", {})
    if m_ver and f"version {m_ver.group(1)}" not in str(provers.get("lean4", "")):
        errors.append(
            f"provers.lean4 ({provers.get('lean4')!r}) does not match formal/lean-toolchain ({toolchain!r})"
        )
    if provers.get("verus") != live_verus_ver:
        errors.append(f"provers.verus ({provers.get('verus')!r}) != live ({live_verus_ver!r})")
    if provers.get("z3") != live_z3_ver:
        errors.append(f"provers.z3 ({provers.get('z3')!r}) != live ({live_z3_ver!r})")
    if not str(provers.get("cbmc", "")).strip():
        errors.append("provers.cbmc missing from VERIFICATION.json")

    res = data.get("results", {})
    lean = res.get("lean4", {})
    if lean.get("status") != "passed" or lean.get("sorry_count") != 0 or lean.get("unexpected_axioms") != 0:
        errors.append(f"lean4 ledger status/axioms invalid: {lean}")
    if int(lean.get("audited_headline_theorems", 0)) != live_lean:
        errors.append(
            f"ledger Lean theorems ({lean.get('audited_headline_theorems')}) != live ({live_lean}) — refresh VERIFICATION.json"
        )

    z3_fpbv = res.get("z3_qf_fpbv", {})
    if z3_fpbv.get("status") != "passed" or int(z3_fpbv.get("unsat_theorems", 0)) != live_z3_fpbv:
        errors.append(f"z3_qf_fpbv ledger mismatch: {z3_fpbv} vs live={live_z3_fpbv}")

    z3_bv = res.get("z3_qf_bv", {})
    if z3_bv.get("status") != "passed" or int(z3_bv.get("unsat_theorems", 0)) != live_z3_bv:
        errors.append(f"z3_qf_bv ledger mismatch: {z3_bv} vs live={live_z3_bv}")

    verus = res.get("verus", {})
    if verus.get("status") != "passed" or verus.get("errors") != 0 or verus.get("assume_or_admit_or_external_body") != 0:
        errors.append(f"verus ledger status/cheats invalid: {verus}")
    if int(verus.get("verified_obligations", 0)) != live_verus:
        errors.append(
            f"ledger Verus obligations ({verus.get('verified_obligations')}) != live ({live_verus}) — refresh VERIFICATION.json"
        )

    cbmc = res.get("cbmc", {})
    if cbmc.get("status") != "passed" or cbmc.get("errors") != 0:
        errors.append(f"cbmc ledger status/errors invalid: {cbmc}")
    if int(cbmc.get("verified_proofs", 0)) != live_cbmc:
        errors.append(
            f"ledger CBMC proofs ({cbmc.get('verified_proofs')}) != live ({live_cbmc}) — refresh VERIFICATION.json"
        )
    if list(cbmc.get("proofs", [])) != live_cbmc_proofs:
        errors.append(f"ledger CBMC proof list mismatch: {cbmc.get('proofs')} vs live={live_cbmc_proofs}")

    for rel in (
        list(verus.get("modules", []))
        + list(verus.get("shared_production_cores", []))
        + list(lean.get("modules", []))
        + [p for p in (z3_fpbv.get("file"), z3_bv.get("file"), cbmc.get("harness"), cbmc.get("target_header")) if p]
    ):
        if not (root / rel).is_file():
            errors.append(f"ledger references missing file: {rel}")

    if set(verus.get("shared_production_cores", [])) != EXPECTED_SHARED_CORES:
        errors.append(f"ledger shared_production_cores mismatch: {verus.get('shared_production_cores')}")

    return errors


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        sys.stderr.write("usage: proof_audit.py <lean|verus|z3|cbmc|ledger> ...\n")
        return 2
    cmd = argv[1]
    if cmd == "lean":
        if len(argv) != 4:
            sys.stderr.write("usage: proof_audit.py lean <axiom_out_or_minus> <formal_dir>\n")
            return 2
        axiom_out = sys.stdin.read() if argv[2] == "-" else argv[2]
        formal_dir = pathlib.Path(argv[3]) if argv[3] else None
        theorems, sorry_count, unexpected, forbidden = audit_lean_output(axiom_out, formal_dir)
        if forbidden:
            sys.stderr.write(
                "[verify-proofs] FAIL: forbidden Lean declaration(s): " + ", ".join(forbidden) + "\n"
            )
            return 1
        print(f"{theorems} {sorry_count} {len(unexpected)}")
        if sorry_count or unexpected:
            if unexpected:
                sys.stderr.write(
                    "[verify-proofs] FAIL: unexpected Lean axioms: " + ", ".join(unexpected) + "\n"
                )
            return 1
        return 0
    if cmd == "verus":
        proof_paths: list[pathlib.Path] = []
        core_paths: list[pathlib.Path] = []
        mode = "proof"
        for a in argv[2:]:
            if a == "--cores":
                mode = "core"
                continue
            p = pathlib.Path(a)
            if p.is_dir():
                target = sorted(p.rglob("*.rs"))
            else:
                target = [p]
            if mode == "core":
                core_paths.extend(target)
            else:
                proof_paths.extend(target)
        hits = audit_verus_files(proof_paths, core_paths)
        for h in hits:
            sys.stderr.write(f"[verify-proofs] CHEAT HIT: {h}\n")
        print(len(hits))
        return 1 if hits else 0
    if cmd == "z3":
        if len(argv) != 5:
            sys.stderr.write("usage: proof_audit.py z3 <smt_file> <z3_bin> <expected_unsat>\n")
            return 2
        count, errors = audit_z3_file(pathlib.Path(argv[2]), argv[3], int(argv[4]))
        if errors:
            for e in errors:
                sys.stderr.write(f"[verify-proofs] Z3 AUDIT FAIL: {e}\n")
            return 1
        print(count)
        return 0
    if cmd == "cbmc":
        if len(argv) != 3:
            sys.stderr.write("usage: proof_audit.py cbmc <harness_c_file>\n")
            return 2
        hits = audit_cbmc_file(pathlib.Path(argv[2]))
        for h in hits:
            sys.stderr.write(f"[verify-proofs] CBMC AUDIT FAIL: {h}\n")
        print(len(hits))
        return 1 if hits else 0
    if cmd == "ledger":
        if len(argv) != 12:
            sys.stderr.write(
                "usage: proof_audit.py ledger <ledger> <root> <lean> <z3_fpbv> <z3_bv> <verus> <verus_ver> <z3_ver> <cbmc> <cbmc_proofs_json>\n"
            )
            return 2
        errors = check_ledger_consistency(
            ledger_path=pathlib.Path(argv[2]),
            root=pathlib.Path(argv[3]),
            live_lean=int(argv[4]),
            live_z3_fpbv=int(argv[5]),
            live_z3_bv=int(argv[6]),
            live_verus=int(argv[7]),
            live_verus_ver=argv[8],
            live_z3_ver=argv[9],
            live_cbmc=int(argv[10]),
            live_cbmc_proofs=json.loads(argv[11]),
        )
        if errors:
            for e in errors:
                sys.stderr.write(f"[verify-proofs] LEDGER DRIFT: {e}\n")
            return 1
        print(
            f"[verify-proofs] PASS: VERIFICATION.json matches live provers "
            f"(Lean={argv[4]}, Z3={argv[5]}+{argv[6]}, Verus={argv[7]}, CBMC={argv[10]}, 5 shared cores)"
        )
        return 0
    sys.stderr.write(f"unknown proof_audit subcommand: {cmd}\n")
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
