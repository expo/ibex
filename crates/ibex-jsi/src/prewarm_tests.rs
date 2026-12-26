use super::*;
use crate::error::{
    IBEX_JSI_ERR_JS, IBEX_JSI_ERR_NATIVE, IBEX_JSI_NUMBER, IbexJsiError, IbexJsiValue,
    ibex_jsi_error_free,
};
use crate::{
    ibex_jsi_eval_buffer, ibex_jsi_eval_prepared, ibex_jsi_prepare_buffer,
    ibex_jsi_prepared_free, ibex_jsi_runtime_create, ibex_jsi_runtime_destroy,
};
use std::ffi::c_void;
use std::sync::atomic::AtomicUsize;

/// Serialize unit tests that touch the process-global `PREWARM_CACHE`.
static TEST_PREWARM_LOCK: Mutex<()> = Mutex::new(());

unsafe extern "C" fn drop_counter(ctx: *mut c_void) {
    unsafe { &*(ctx as *const AtomicUsize) }.fetch_add(1, Ordering::SeqCst);
}

fn wait_until_dropped(counter: &AtomicUsize, expected: usize) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while counter.load(Ordering::SeqCst) < expected {
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for external buffer drop (got {}, expected {expected})",
            counter.load(Ordering::SeqCst)
        );
        std::thread::yield_now();
    }
    assert_eq!(counter.load(Ordering::SeqCst), expected);
}

fn unique_tmp_path(tag: &str) -> std::path::PathBuf {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let mut p = std::env::temp_dir();
    p.push(format!(
        "ibex-jsi-{tag}-{}-{}.ibc",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    p
}

#[test]
fn prewarm_file_hits_matching_ibxb_and_misses_modified_bytes() {
    let _lock = TEST_PREWARM_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let c0 = ibex_compile::compile_source(
        "globalThis.__pw = 10;",
        &ibex_compile::CompileOptions::classic_script(),
    )
    .unwrap();
    let c1 = ibex_compile::compile_source(
        "globalThis.__pw += 32; globalThis.__pw",
        &ibex_compile::CompileOptions::classic_script(),
    )
    .unwrap();
    let bundle = ibex_bc::bundle::encode_ibxb(&[c0.as_slice(), c1.as_slice()]).unwrap();
    let path = unique_tmp_path("prewarm-hit");
    std::fs::write(&path, &bundle).unwrap();
    let path_str = path.to_str().unwrap();

    unsafe {
        ibex_jsi_clear_prewarm_cache();
        assert!(ibex_jsi_prewarm_file(
            path_str.as_ptr().cast::<c_char>(),
            path_str.len()
        ));
        // Duplicate prewarm on the same unchanged file reuses the cached job without restart.
        let job_before = PREWARM_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .expect("job cached");
        assert!(ibex_jsi_prewarm_file(
            path_str.as_ptr().cast::<c_char>(),
            path_str.len()
        ));
        let job_after = PREWARM_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .expect("job still cached");
        assert!(Arc::ptr_eq(&job_before, &job_after));

        let rt = ibex_jsi_runtime_create(0);
        assert!(!rt.is_null());
        let drops = AtomicUsize::new(0);
        let mut val = IbexJsiValue::UNDEFINED;
        let mut err = IbexJsiError::EMPTY;
        let st = ibex_jsi_eval_buffer(
            rt,
            bundle.as_ptr(),
            bundle.len(),
            Some(drop_counter),
            (&raw const drops) as *mut c_void,
            std::ptr::null(),
            0,
            &mut val,
            &mut err,
        );
        assert_eq!(st, IBEX_JSI_OK);
        assert_eq!(val.kind, IBEX_JSI_NUMBER);
        assert_eq!(val.data.number, 42.0);
        // Prewarm hit owns its own mmap and immediately drops the incoming external buffer.
        assert_eq!(drops.load(Ordering::SeqCst), 1);

        // Re-prewarm, then pass slightly modified bytes -> must miss prewarm and evaluate new bytes.
        assert!(ibex_jsi_prewarm_file(
            path_str.as_ptr().cast::<c_char>(),
            path_str.len()
        ));
        let c1_mod = ibex_compile::compile_source(
            "globalThis.__pw += 58; globalThis.__pw",
            &ibex_compile::CompileOptions::classic_script(),
        )
        .unwrap();
        let mod_bundle =
            ibex_bc::bundle::encode_ibxb(&[c0.as_slice(), c1_mod.as_slice()]).unwrap();
        let mut val2 = IbexJsiValue::UNDEFINED;
        let mut err2 = IbexJsiError::EMPTY;
        let st2 = ibex_jsi_eval_buffer(
            rt,
            mod_bundle.as_ptr(),
            mod_bundle.len(),
            None,
            std::ptr::null_mut(),
            std::ptr::null(),
            0,
            &mut val2,
            &mut err2,
        );
        assert_eq!(st2, IBEX_JSI_OK);
        assert_eq!(val2.kind, IBEX_JSI_NUMBER);
        assert_eq!(val2.data.number, 68.0);
        ibex_jsi_error_free(&mut err);
        ibex_jsi_error_free(&mut err2);
        ibex_jsi_clear_prewarm_cache();
        ibex_jsi_runtime_destroy(rt);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn prewarm_buffer_hits_eval_and_respects_external_drop_contract() {
    let _lock = TEST_PREWARM_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let c0 = ibex_compile::compile_source(
        "globalThis.__pwb = 19;",
        &ibex_compile::CompileOptions::classic_script(),
    )
    .unwrap();
    let c1 = ibex_compile::compile_source(
        "globalThis.__pwb + 23",
        &ibex_compile::CompileOptions::classic_script(),
    )
    .unwrap();
    let bundle = ibex_bc::bundle::encode_ibxb(&[c0.as_slice(), c1.as_slice()]).unwrap();
    let non_bc = b"console.log('not bytecode');";

    unsafe {
        ibex_jsi_clear_prewarm_cache();

        // 1. Invalid args and non-bytecode inputs drop external owner immediately and return false.
        let bad_drops = AtomicUsize::new(0);
        assert!(!ibex_jsi_prewarm_buffer(
            std::ptr::null(),
            0,
            Some(drop_counter),
            (&raw const bad_drops) as *mut c_void,
        ));
        assert_eq!(bad_drops.load(Ordering::SeqCst), 1);

        assert!(!ibex_jsi_prewarm_buffer(
            non_bc.as_ptr(),
            non_bc.len(),
            Some(drop_counter),
            (&raw const bad_drops) as *mut c_void,
        ));
        assert_eq!(bad_drops.load(Ordering::SeqCst), 2);

        // 2. Evicting or clearing an unconsumed external prewarm buffer drops it exactly once.
        let evict_drops = AtomicUsize::new(0);
        assert!(ibex_jsi_prewarm_buffer(
            bundle.as_ptr(),
            bundle.len(),
            Some(drop_counter),
            (&raw const evict_drops) as *mut c_void,
        ));
        ibex_jsi_clear_prewarm_cache();
        wait_until_dropped(&evict_drops, 1);

        // 3. Matching eval_buffer claims the external prewarm buffer, drops the incoming buffer
        // immediately, and keeps the prewarmed buffer alive until runtime teardown.
        let prewarm_drops = AtomicUsize::new(0);
        let eval_drops = AtomicUsize::new(0);
        assert!(ibex_jsi_prewarm_buffer(
            bundle.as_ptr(),
            bundle.len(),
            Some(drop_counter),
            (&raw const prewarm_drops) as *mut c_void,
        ));
        let rt = ibex_jsi_runtime_create(0);
        let mut val = IbexJsiValue::UNDEFINED;
        let mut err = IbexJsiError::EMPTY;
        assert_eq!(
            ibex_jsi_eval_buffer(
                rt,
                bundle.as_ptr(),
                bundle.len(),
                Some(drop_counter),
                (&raw const eval_drops) as *mut c_void,
                std::ptr::null(),
                0,
                &mut val,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(val.kind, IBEX_JSI_NUMBER);
        assert_eq!(val.data.number, 42.0);
        assert_eq!(eval_drops.load(Ordering::SeqCst), 1);
        assert_eq!(prewarm_drops.load(Ordering::SeqCst), 0);

        ibex_jsi_runtime_destroy(rt);
        wait_until_dropped(&prewarm_drops, 1);

        // 4. Passing `drop_fn = None` copies bytes cleanly so caller buffer can be dropped early.
        let owned = bundle.clone();
        assert!(ibex_jsi_prewarm_buffer(
            owned.as_ptr(),
            owned.len(),
            None,
            std::ptr::null_mut(),
        ));
        drop(owned);
        let rt2 = ibex_jsi_runtime_create(0);
        assert_eq!(
            ibex_jsi_eval_buffer(
                rt2,
                bundle.as_ptr(),
                bundle.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut val,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(val.data.number, 42.0);
        ibex_jsi_error_free(&mut err);
        ibex_jsi_runtime_destroy(rt2);
        ibex_jsi_clear_prewarm_cache();
    }
}

#[test]
fn prewarm_eviction_prepare_hit_throw_and_corrupt_files() {
    let _lock = TEST_PREWARM_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let b1 = ibex_compile::compile_source(
        "11 + 22",
        &ibex_compile::CompileOptions::classic_script(),
    )
    .unwrap();
    let b2 = ibex_compile::compile_source(
        "throw new TypeError('boom');",
        &ibex_compile::CompileOptions::classic_script(),
    )
    .unwrap();
    let p1 = unique_tmp_path("evict-1");
    let p2 = unique_tmp_path("evict-2");
    let p_corrupt = unique_tmp_path("corrupt");
    std::fs::write(&p1, &b1).unwrap();
    std::fs::write(&p2, &b2).unwrap();
    let mut corrupt = b"IBC0".to_vec();
    corrupt.extend_from_slice(&[0xff; 24]);
    std::fs::write(&p_corrupt, &corrupt).unwrap();

    unsafe {
        ibex_jsi_clear_prewarm_cache();
        let p1_s = p1.to_str().unwrap();
        let p2_s = p2.to_str().unwrap();
        let pc_s = p_corrupt.to_str().unwrap();

        // 1. Eviction via second prewarm cancels first job; clear evicts second job.
        assert!(ibex_jsi_prewarm_file(p1_s.as_ptr().cast(), p1_s.len()));
        let first = PREWARM_CACHE.lock().unwrap().clone().unwrap();
        assert!(ibex_jsi_prewarm_file(p2_s.as_ptr().cast(), p2_s.len()));
        assert!(first.cancelled.load(Ordering::Relaxed));
        assert!(try_take_matching(&b1).is_none());
        ibex_jsi_clear_prewarm_cache();
        assert!(try_take_matching(&b2).is_none());

        // 2. prepare_buffer reuses prewarm hit and immediately drops incoming buffer.
        assert!(ibex_jsi_prewarm_file(p1_s.as_ptr().cast(), p1_s.len()));
        let rt = ibex_jsi_runtime_create(0);
        let drops = AtomicUsize::new(0);
        let mut err = IbexJsiError::EMPTY;
        let prep = ibex_jsi_prepare_buffer(
            rt,
            b1.as_ptr(),
            b1.len(),
            Some(drop_counter),
            (&raw const drops) as *mut c_void,
            std::ptr::null(),
            0,
            &mut err,
        );
        assert!(!prep.is_null());
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        let mut val = IbexJsiValue::UNDEFINED;
        assert_eq!(ibex_jsi_eval_prepared(rt, prep, &mut val, &mut err), IBEX_JSI_OK);
        assert_eq!(val.kind, IBEX_JSI_NUMBER);
        assert_eq!(val.data.number, 33.0);
        ibex_jsi_prepared_free(prep);

        // 3. JS throw on prewarm hit returns IBEX_JSI_ERR_JS and drops external buffer once.
        assert!(ibex_jsi_prewarm_file(p2_s.as_ptr().cast(), p2_s.len()));
        let throw_drops = AtomicUsize::new(0);
        let mut err_throw = IbexJsiError::EMPTY;
        let st_throw = ibex_jsi_eval_buffer(
            rt,
            b2.as_ptr(),
            b2.len(),
            Some(drop_counter),
            (&raw const throw_drops) as *mut c_void,
            std::ptr::null(),
            0,
            &mut val,
            &mut err_throw,
        );
        assert_eq!(st_throw, IBEX_JSI_ERR_JS);
        assert_eq!(throw_drops.load(Ordering::SeqCst), 1);
        ibex_jsi_error_free(&mut err_throw);

        // 4. Corrupt prewarmed IBC file returns IBEX_JSI_ERR_NATIVE cleanly.
        assert!(ibex_jsi_prewarm_file(pc_s.as_ptr().cast(), pc_s.len()));
        let mut err_bad = IbexJsiError::EMPTY;
        let st_bad = ibex_jsi_eval_buffer(
            rt,
            corrupt.as_ptr(),
            corrupt.len(),
            None,
            std::ptr::null_mut(),
            std::ptr::null(),
            0,
            &mut val,
            &mut err_bad,
        );
        assert_eq!(st_bad, IBEX_JSI_ERR_NATIVE);
        ibex_jsi_error_free(&mut err_bad);

        ibex_jsi_error_free(&mut err);
        ibex_jsi_clear_prewarm_cache();
        ibex_jsi_runtime_destroy(rt);
    }
    let _ = std::fs::remove_file(&p1);
    let _ = std::fs::remove_file(&p2);
    let _ = std::fs::remove_file(&p_corrupt);
}

#[test]
fn prewarm_hit_matches_miss_on_invalid_uncalled_function_and_prepare_rejects() {
    let _lock = TEST_PREWARM_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // Build a valid IBC0 module whose entry returns 7 while an uncalled second function
    // fails Stage-2 verification (invalid register index).
    let mut mb = ibex_bc::ModuleBuilder::new();
    let entry_name = mb.intern_string("entry");
    let bad_name = mb.intern_string("bad");
    let mut entry = ibex_bc::Emitter::new();
    entry.emit_u8_i32(ibex_bc::Opcode::LoadI32, 0, 7);
    entry.emit_u8(ibex_bc::Opcode::Ret, 0);
    let mut bad = ibex_bc::Emitter::new();
    bad.emit_u8(ibex_bc::Opcode::Ret, 200);
    let entry_id = mb.add_function(ibex_bc::FuncBuild {
        name_str: entry_name,
        num_regs: 1,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 0,
        flags: 0,
        code: entry.finish(),
        handlers: vec![],
    });
    mb.add_function(ibex_bc::FuncBuild {
        name_str: bad_name,
        num_regs: 1,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 0,
        flags: 0,
        code: bad.finish(),
        handlers: vec![],
    });
    mb.set_entry(entry_id as u32);
    let ibc = mb.finish();
    let path = unique_tmp_path("bad-uncalled");
    std::fs::write(&path, &ibc).unwrap();
    let ps = path.to_str().unwrap();

    unsafe {
        ibex_jsi_clear_prewarm_cache();
        let rt = ibex_jsi_runtime_create(0);
        let mut val = IbexJsiValue::UNDEFINED;
        let mut err = IbexJsiError::EMPTY;

        // Miss: lazy eval succeeds because the invalid function is never called.
        assert_eq!(
            ibex_jsi_eval_buffer(
                rt,
                ibc.as_ptr(),
                ibc.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut val,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(val.data.number, 7.0);

        // Hit: wait for background Stage-2 to finish failing on func 1, then eval still
        // matches miss semantics identically.
        assert!(ibex_jsi_prewarm_file(ps.as_ptr().cast(), ps.len()));
        let job = PREWARM_CACHE.lock().unwrap().clone().unwrap();
        let slots = wait_stage1(&job).unwrap();
        assert!(wait_or_verify_slot(&slots[0]).is_err());
        assert_eq!(
            ibex_jsi_eval_buffer(
                rt,
                ibc.as_ptr(),
                ibc.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut val,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(val.data.number, 7.0);

        // Prepare (eager): rejects the invalid uncalled function on prewarm hit.
        assert!(ibex_jsi_prewarm_file(ps.as_ptr().cast(), ps.len()));
        let prep = ibex_jsi_prepare_buffer(
            rt,
            ibc.as_ptr(),
            ibc.len(),
            None,
            std::ptr::null_mut(),
            std::ptr::null(),
            0,
            &mut err,
        );
        assert!(prep.is_null());
        ibex_jsi_error_free(&mut err);

        // Multi-chunk IBXB: valid chunk 0 + invalid-uncalled chunk 1.
        // `prepare_buffer` rejects both without and with prewarm, while `eval_buffer`
        // succeeds on both and returns chunk 1's entry value (7).
        let good_c0 = ibex_compile::compile_source(
            "globalThis.__mc_ok = 1;",
            &ibex_compile::CompileOptions::classic_script(),
        )
        .unwrap();
        let ibxb = ibex_bc::bundle::encode_ibxb(&[good_c0.as_slice(), ibc.as_slice()]).unwrap();
        let ibxb_path = unique_tmp_path("ibxb-bad-uncalled");
        std::fs::write(&ibxb_path, &ibxb).unwrap();
        let ibxb_ps = ibxb_path.to_str().unwrap();

        // Multi-chunk prepare miss: rejects invalid chunk 1 in `verify_slots_parallel`.
        ibex_jsi_clear_prewarm_cache();
        let prep_miss = ibex_jsi_prepare_buffer(
            rt,
            ibxb.as_ptr(),
            ibxb.len(),
            None,
            std::ptr::null_mut(),
            std::ptr::null(),
            0,
            &mut err,
        );
        assert!(prep_miss.is_null());
        ibex_jsi_error_free(&mut err);

        // Multi-chunk prepare hit: rejects invalid chunk 1 in `prepare_prewarm_job`.
        assert!(ibex_jsi_prewarm_file(ibxb_ps.as_ptr().cast(), ibxb_ps.len()));
        let prep_hit = ibex_jsi_prepare_buffer(
            rt,
            ibxb.as_ptr(),
            ibxb.len(),
            None,
            std::ptr::null_mut(),
            std::ptr::null(),
            0,
            &mut err,
        );
        assert!(prep_hit.is_null());
        ibex_jsi_error_free(&mut err);

        // Multi-chunk eval miss and prewarm hit both return chunk 1's entry value (7).
        ibex_jsi_clear_prewarm_cache();
        assert_eq!(
            ibex_jsi_eval_buffer(
                rt,
                ibxb.as_ptr(),
                ibxb.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut val,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(val.data.number, 7.0);

        assert!(ibex_jsi_prewarm_file(ibxb_ps.as_ptr().cast(), ibxb_ps.len()));
        let job2 = PREWARM_CACHE.lock().unwrap().clone().unwrap();
        let slots2 = wait_stage1(&job2).unwrap();
        assert!(wait_or_verify_slot(&slots2[0]).is_ok());
        assert!(wait_or_verify_slot(&slots2[1]).is_err());
        assert_eq!(
            ibex_jsi_eval_buffer(
                rt,
                ibxb.as_ptr(),
                ibxb.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut val,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(val.data.number, 7.0);

        // Multi-chunk Stage-1 corrupt chunk 1 returns "Invalid IBC chunk 1" on miss and hit.
        let bad_stage1_ibxb =
            ibex_bc::bundle::encode_ibxb(&[good_c0.as_slice(), b"NOT_IBC".as_slice()]).unwrap();
        let bad_s1_path = unique_tmp_path("ibxb-bad-stage1");
        std::fs::write(&bad_s1_path, &bad_stage1_ibxb).unwrap();
        let bad_s1_ps = bad_s1_path.to_str().unwrap();

        ibex_jsi_clear_prewarm_cache();
        assert_eq!(
            ibex_jsi_eval_buffer(
                rt,
                bad_stage1_ibxb.as_ptr(),
                bad_stage1_ibxb.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut val,
                &mut err,
            ),
            IBEX_JSI_ERR_NATIVE
        );
        let msg_miss = std::str::from_utf8(std::slice::from_raw_parts(
            err.message.cast::<u8>(),
            err.message_len,
        ))
        .unwrap();
        assert!(msg_miss.contains("Invalid IBC chunk 1"), "unexpected error: {msg_miss}");
        ibex_jsi_error_free(&mut err);

        assert!(ibex_jsi_prewarm_file(bad_s1_ps.as_ptr().cast(), bad_s1_ps.len()));
        assert_eq!(
            ibex_jsi_eval_buffer(
                rt,
                bad_stage1_ibxb.as_ptr(),
                bad_stage1_ibxb.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut val,
                &mut err,
            ),
            IBEX_JSI_ERR_NATIVE
        );
        let msg_hit = std::str::from_utf8(std::slice::from_raw_parts(
            err.message.cast::<u8>(),
            err.message_len,
        ))
        .unwrap();
        assert!(msg_hit.contains("Invalid IBC chunk 1"), "unexpected error: {msg_hit}");
        ibex_jsi_error_free(&mut err);

        // Multi-chunk JS throw in chunk 0 on prewarm hit aborts before chunk 1 runs.
        let throw_c0 = ibex_compile::compile_source(
            "globalThis.__after_throw = 0; throw new Error('chunk0 boom');",
            &ibex_compile::CompileOptions::classic_script(),
        )
        .unwrap();
        let set_c1 = ibex_compile::compile_source(
            "globalThis.__after_throw = 1;",
            &ibex_compile::CompileOptions::classic_script(),
        )
        .unwrap();
        let throw_ibxb =
            ibex_bc::bundle::encode_ibxb(&[throw_c0.as_slice(), set_c1.as_slice()]).unwrap();
        let throw_path = unique_tmp_path("ibxb-chunk0-throw");
        std::fs::write(&throw_path, &throw_ibxb).unwrap();
        let throw_ps = throw_path.to_str().unwrap();

        assert!(ibex_jsi_prewarm_file(throw_ps.as_ptr().cast(), throw_ps.len()));
        assert_eq!(
            ibex_jsi_eval_buffer(
                rt,
                throw_ibxb.as_ptr(),
                throw_ibxb.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut val,
                &mut err,
            ),
            IBEX_JSI_ERR_JS
        );
        ibex_jsi_error_free(&mut err);
        assert_eq!((&*rt).vm_mut().get_global("__after_throw").as_f64(), Some(0.0));

        ibex_jsi_clear_prewarm_cache();
        ibex_jsi_runtime_destroy(rt);
        let _ = std::fs::remove_file(&ibxb_path);
        let _ = std::fs::remove_file(&bad_s1_path);
        let _ = std::fs::remove_file(&throw_path);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn prewarm_rejects_invalid_paths_and_non_bytecode() {
    let _lock = TEST_PREWARM_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = unique_tmp_path("nonbc");
    std::fs::write(&path, b"console.log('hi');").unwrap();
    let path_str = path.to_str().unwrap();
    unsafe {
        assert!(!ibex_jsi_prewarm_file(std::ptr::null(), 0));
        assert!(!ibex_jsi_prewarm_file(
            path_str.as_ptr().cast::<c_char>(),
            path_str.len()
        ));
        let missing = "/nonexistent/ibex/bundle.ibc";
        assert!(!ibex_jsi_prewarm_file(
            missing.as_ptr().cast::<c_char>(),
            missing.len()
        ));
        ibex_jsi_clear_prewarm_cache();
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn bg_verified_slot_upgrades_loaded_module_without_blocking() {
    let ibc = ibex_compile::compile_source(
        "function helper(x) { return x + 1; } globalThis.__bg_helper = helper; 10",
        &ibex_compile::CompileOptions::classic_script(),
    )
    .unwrap();
    let hv = HeaderVerifiedModule::verify(ModuleBytes::from(ibc)).unwrap();
    let slot = PrewarmSlot::new(hv);
    assert!(matches!(classify_slot_for_eval(&slot), EvalSlotAction::LiveBg(_)));

    let mut vm = ibex_vm::Vm::new(ibex_vm::VmConfig {
        lockdown: false,
        ..ibex_vm::VmConfig::default()
    })
    .unwrap();
    let res = vm
        .run_bg_verified_script_bytes(slot.bg.clone(), false, Value::UNDEFINED)
        .unwrap();
    assert_eq!(res.as_f64(), Some(10.0));
    assert!(!vm.modules[0].preverified);

    // Background verification finishes asynchronously and publishes completion.
    verify_slot(&slot);
    assert!(slot.bg.is_verified());

    // Calling a previously uncalled function in the loaded module upgrades it to `preverified`.
    let call_ibc = ibex_compile::compile_source(
        "globalThis.__bg_helper(41)",
        &ibex_compile::CompileOptions::classic_script(),
    )
    .unwrap();
    let call_mod = VerifiedModule::from_bytes(call_ibc).unwrap();
    assert_eq!(vm.run_verified_script(&call_mod, false).unwrap().as_f64(), Some(42.0));
    assert!(vm.modules[0].preverified);
}

fn make_pending_prewarm_job(chunks: &[&[u8]]) -> (Vec<u8>, Arc<PrewarmJob>) {
    let bytes = if chunks.len() == 1 {
        chunks[0].to_vec()
    } else {
        ibex_bc::bundle::encode_ibxb(chunks).unwrap()
    };
    let root = ModuleBytes::from(bytes.clone());
    let hvs = decode_precompiled_chunks(&root).unwrap();
    let slots: Vec<Arc<PrewarmSlot>> = hvs
        .into_iter()
        .map(|hv| Arc::new(PrewarmSlot::new(hv)))
        .collect();
    let job = Arc::new(PrewarmJob {
        identity: PrewarmIdentity::External,
        root,
        stage1: (Mutex::new(Stage1State::Ready(Ok(slots))), Condvar::new()),
        cancelled: Arc::new(AtomicBool::new(false)),
    });
    (bytes, job)
}

#[test]
fn live_bg_cancel_lifecycle_registers_cancels_on_destroy_throw_and_prunes() {
    let _lock = TEST_PREWARM_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let ok_a = ibex_compile::compile_source(
        "globalThis.__bg_a = 10; 10",
        &ibex_compile::CompileOptions::classic_script(),
    )
    .unwrap();
    let ok_b = ibex_compile::compile_source(
        "globalThis.__bg_b = 20; 20",
        &ibex_compile::CompileOptions::classic_script(),
    )
    .unwrap();
    let ok_c = ibex_compile::compile_source(
        "globalThis.__bg_c = 30; 30",
        &ibex_compile::CompileOptions::classic_script(),
    )
    .unwrap();
    let boom = ibex_compile::compile_source(
        "throw new Error('later chunk boom');",
        &ibex_compile::CompileOptions::classic_script(),
    )
    .unwrap();

    unsafe {
        ibex_jsi_clear_prewarm_cache();

        // 1. Successful eval with pending slots registers the cancel token, leaves
        // `cancelled == false` (even if `clear_prewarm_cache` is called later), and
        // `ibex_jsi_runtime_destroy` sets `cancelled == true`.
        let rt1 = ibex_jsi_runtime_create(0);
        let (bytes1, job1) = make_pending_prewarm_job(&[ok_a.as_slice()]);
        let worker_ref1 = Arc::clone(&job1);
        *PREWARM_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(job1);

        let mut val = IbexJsiValue::UNDEFINED;
        let mut err = IbexJsiError::EMPTY;
        assert_eq!(
            ibex_jsi_eval_buffer(
                rt1,
                bytes1.as_ptr(),
                bytes1.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut val,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!(val.data.number, 10.0);
        assert_eq!((&*rt1).active_prewarm_cancels.borrow().len(), 1);
        assert!(Arc::ptr_eq(
            &(&*rt1).active_prewarm_cancels.borrow()[0],
            &worker_ref1.cancelled
        ));
        assert!(!worker_ref1.cancelled.load(Ordering::Relaxed));

        // Clearing the prewarm cache does not stop a job already claimed by a runtime.
        ibex_jsi_clear_prewarm_cache();
        assert!(!worker_ref1.cancelled.load(Ordering::Relaxed));

        ibex_jsi_runtime_destroy(rt1);
        assert!(worker_ref1.cancelled.load(Ordering::Relaxed));

        // 2. Throw in a later chunk cancels the job immediately and registers nothing.
        let rt2 = ibex_jsi_runtime_create(0);
        let (throw_bytes, throw_job) =
            make_pending_prewarm_job(&[ok_a.as_slice(), boom.as_slice()]);
        let throw_cancel = Arc::clone(&throw_job.cancelled);
        *PREWARM_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(throw_job);

        assert_eq!(
            ibex_jsi_eval_buffer(
                rt2,
                throw_bytes.as_ptr(),
                throw_bytes.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut val,
                &mut err,
            ),
            IBEX_JSI_ERR_JS
        );
        ibex_jsi_error_free(&mut err);
        assert!(throw_cancel.load(Ordering::Relaxed));
        assert!((&*rt2).active_prewarm_cancels.borrow().is_empty());

        // 3. A second eval prunes tokens of already-finished jobs (strong_count == 1)
        // while retaining still-live tokens (strong_count > 1).
        let (done_bytes, done_job) = make_pending_prewarm_job(&[ok_a.as_slice()]);
        let done_weak = Arc::downgrade(&done_job.cancelled);
        *PREWARM_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(done_job);
        assert_eq!(
            ibex_jsi_eval_buffer(
                rt2,
                done_bytes.as_ptr(),
                done_bytes.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut val,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!((&*rt2).active_prewarm_cancels.borrow().len(), 1);
        assert!(done_weak.upgrade().is_some());

        let (live_bytes_b, live_job_b) = make_pending_prewarm_job(&[ok_b.as_slice()]);
        let live_worker_b = Arc::clone(&live_job_b);
        *PREWARM_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(live_job_b);
        assert_eq!(
            ibex_jsi_eval_buffer(
                rt2,
                live_bytes_b.as_ptr(),
                live_bytes_b.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut val,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert!(done_weak.upgrade().is_none());
        assert_eq!((&*rt2).active_prewarm_cancels.borrow().len(), 1);
        assert!(Arc::ptr_eq(
            &(&*rt2).active_prewarm_cancels.borrow()[0],
            &live_worker_b.cancelled
        ));

        let (live_bytes_c, live_job_c) = make_pending_prewarm_job(&[ok_c.as_slice()]);
        let live_worker_c = Arc::clone(&live_job_c);
        *PREWARM_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(live_job_c);
        assert_eq!(
            ibex_jsi_eval_buffer(
                rt2,
                live_bytes_c.as_ptr(),
                live_bytes_c.len(),
                None,
                std::ptr::null_mut(),
                std::ptr::null(),
                0,
                &mut val,
                &mut err,
            ),
            IBEX_JSI_OK
        );
        assert_eq!((&*rt2).active_prewarm_cancels.borrow().len(), 2);
        assert!(!live_worker_b.cancelled.load(Ordering::Relaxed));
        assert!(!live_worker_c.cancelled.load(Ordering::Relaxed));

        ibex_jsi_runtime_destroy(rt2);
        assert!(live_worker_b.cancelled.load(Ordering::Relaxed));
        assert!(live_worker_c.cancelled.load(Ordering::Relaxed));
        ibex_jsi_clear_prewarm_cache();
    }
}

#[test]
fn prewarm_buffer_drop_fn_runs_outside_cache_lock_on_evict_and_clear() {
    let _lock = TEST_PREWARM_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    unsafe extern "C" fn reentrant_clear_drop(ctx: *mut c_void) {
        // Calling back into `ibex_jsi_clear_prewarm_cache` from `drop_fn` would deadlock if
        // `PREWARM_CACHE` were still locked when `prev` drops.
        unsafe { ibex_jsi_clear_prewarm_cache() };
        let counter = unsafe { &*(ctx as *const AtomicUsize) };
        counter.fetch_add(1, Ordering::SeqCst);
    }

    let b1 = ibex_compile::compile_source(
        "10 + 20",
        &ibex_compile::CompileOptions::classic_script(),
    )
    .unwrap();
    let b2 = ibex_compile::compile_source(
        "30 + 40",
        &ibex_compile::CompileOptions::classic_script(),
    )
    .unwrap();

    unsafe {
        ibex_jsi_clear_prewarm_cache();

        // 1. Replacing a completed job invokes its `drop_fn` outside `PREWARM_CACHE`.
        let drops_evict = AtomicUsize::new(0);
        assert!(ibex_jsi_prewarm_buffer(
            b1.as_ptr(),
            b1.len(),
            Some(reentrant_clear_drop),
            (&raw const drops_evict) as *mut c_void,
        ));
        // Wait for the background worker to finish so `PREWARM_CACHE` holds the sole Arc.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let sole = PREWARM_CACHE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .is_some_and(|j| Arc::strong_count(j) == 1);
            if sole {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(ibex_jsi_prewarm_buffer(
            b2.as_ptr(),
            b2.len(),
            None,
            std::ptr::null_mut(),
        ));
        assert_eq!(drops_evict.load(Ordering::SeqCst), 1);
        ibex_jsi_clear_prewarm_cache();

        // 2. `ibex_jsi_clear_prewarm_cache` also invokes `drop_fn` outside `PREWARM_CACHE`.
        let drops_clear = AtomicUsize::new(0);
        assert!(ibex_jsi_prewarm_buffer(
            b1.as_ptr(),
            b1.len(),
            Some(reentrant_clear_drop),
            (&raw const drops_clear) as *mut c_void,
        ));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let sole = PREWARM_CACHE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .is_some_and(|j| Arc::strong_count(j) == 1);
            if sole {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        ibex_jsi_clear_prewarm_cache();
        assert_eq!(drops_clear.load(Ordering::SeqCst), 1);
    }
}
