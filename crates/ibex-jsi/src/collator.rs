//! The collators of the platform, for `Intl.Collator` and `localeCompare`.
//!
//! With the feature `collator-data`, the engine uses the data of ICU4X, and never calls the host.
//!
//! @ref LLP 0038#7-collation — the collation data of ICU4X is large, so the host compares the strings
use crate::handles::IbexJsiRuntime;
#[cfg(feature = "intl")]
use ibex_vm::host::{CaseFirst, Collate, HostCollation, ResolvedCollatorOptions, Sensitivity};
#[cfg(feature = "intl")]
use std::cmp::Ordering;
use std::ffi::{c_char, c_void};

#[repr(C)]
pub struct IbexJsiCollatorOptions {
    pub locale: *const c_char,
    pub locale_len: usize,
    pub sensitivity: u8,
    pub case_first: u8,
    pub numeric: bool,
    pub ignore_punctuation: bool,
}

pub type IbexJsiCollatorCreateFn = unsafe extern "C" fn(
    context: *mut c_void,
    options: *const IbexJsiCollatorOptions,
) -> *mut c_void;

pub type IbexJsiCollatorCompareFn = unsafe extern "C" fn(
    collator: *mut c_void,
    left: *const u16,
    left_len: usize,
    right: *const u16,
    right_len: usize,
) -> i32;

pub type IbexJsiCollatorDestroyFn = unsafe extern "C" fn(collator: *mut c_void);

/// # Safety
/// `rt` must be a live runtime or null. The functions must follow the contract in `ibex_jsi.h`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_set_collator_fns(
    rt: *mut IbexJsiRuntime,
    context: *mut c_void,
    create: Option<IbexJsiCollatorCreateFn>,
    compare: Option<IbexJsiCollatorCompareFn>,
    destroy: Option<IbexJsiCollatorDestroyFn>,
) {
    if rt.is_null() || cfg!(feature = "collator-data") {
        return;
    }
    #[cfg(feature = "intl")]
    {
        let host = match (create, compare, destroy) {
            (Some(create), Some(compare), Some(destroy)) => Some(Host {
                context,
                create,
                compare,
                destroy,
            }),
            _ => None,
        };
        // SAFETY: the caller gives a live runtime and does not use it on another thread.
        let vm = unsafe { (*rt).vm_mut() };
        vm.set_host_collation(
            host.map(|host| HostCollation::new(move |options| host.create(options))),
        );
    }
    #[cfg(not(feature = "intl"))]
    let _ = (context, create, compare, destroy);
}

#[cfg(feature = "intl")]
#[derive(Copy, Clone)]
struct Host {
    context: *mut c_void,
    create: IbexJsiCollatorCreateFn,
    compare: IbexJsiCollatorCompareFn,
    destroy: IbexJsiCollatorDestroyFn,
}

// SAFETY: only one thread at a time uses a runtime, and only the runtime calls the functions.
#[cfg(feature = "intl")]
unsafe impl Send for Host {}
#[cfg(feature = "intl")]
unsafe impl Sync for Host {}

#[cfg(feature = "intl")]
impl Host {
    fn create(self, options: &ResolvedCollatorOptions) -> Option<Box<dyn Collate>> {
        let locale = options.language_tag();
        let options = IbexJsiCollatorOptions {
            locale: locale.as_ptr().cast(),
            locale_len: locale.len(),
            sensitivity: match options.sensitivity {
                Sensitivity::Base => 0,
                Sensitivity::Accent => 1,
                Sensitivity::Case => 2,
                Sensitivity::Variant => 3,
            },
            case_first: match options.case_first {
                CaseFirst::False => 0,
                CaseFirst::Upper => 1,
                CaseFirst::Lower => 2,
            },
            numeric: options.numeric,
            ignore_punctuation: options.ignore_punctuation,
        };
        // SAFETY: the options are alive during the call.
        let collator = unsafe { (self.create)(self.context, &options) };
        (!collator.is_null()).then(|| {
            let host = self;
            Box::new(HostCollator { host, collator }) as _
        })
    }
}

#[cfg(feature = "intl")]
struct HostCollator {
    host: Host,
    collator: *mut c_void,
}

// SAFETY: as for `Host`.
#[cfg(feature = "intl")]
unsafe impl Send for HostCollator {}

#[cfg(feature = "intl")]
impl Collate for HostCollator {
    fn compare(&self, left: &[u16], right: &[u16]) -> Ordering {
        // SAFETY: `create` returned the collator, and the strings are alive during the call.
        let order = unsafe {
            (self.host.compare)(
                self.collator,
                left.as_ptr(),
                left.len(),
                right.as_ptr(),
                right.len(),
            )
        };
        order.cmp(&0)
    }
}

#[cfg(feature = "intl")]
impl Drop for HostCollator {
    fn drop(&mut self) {
        // SAFETY: `create` returned the collator, and nothing uses it after this.
        unsafe { (self.host.destroy)(self.collator) }
    }
}

#[cfg(all(test, feature = "compiler", feature = "intl"))]
mod tests {
    use super::*;
    use crate::error::{IBEX_JSI_BOOL, IBEX_JSI_OK, IbexJsiError, IbexJsiValue};

    #[derive(Default)]
    struct Log {
        created: Vec<String>,
        compared: usize,
        destroyed: usize,
    }

    /// A collator for all languages except Welsh. It compares the lengths of the strings.
    unsafe extern "C" fn create(
        context: *mut c_void,
        options: *const IbexJsiCollatorOptions,
    ) -> *mut c_void {
        let (log, o) = unsafe { (&mut *context.cast::<Log>(), &*options) };
        let locale = unsafe { std::slice::from_raw_parts(o.locale.cast::<u8>(), o.locale_len) };
        let locale = std::str::from_utf8(locale).unwrap();
        log.created.push(format!(
            "{locale} {} {} {} {}",
            o.sensitivity, o.case_first, o.numeric, o.ignore_punctuation
        ));
        if locale == "cy" {
            return std::ptr::null_mut();
        }
        context
    }

    unsafe extern "C" fn compare(
        collator: *mut c_void,
        left: *const u16,
        left_len: usize,
        right: *const u16,
        right_len: usize,
    ) -> i32 {
        unsafe { (*collator.cast::<Log>()).compared += 1 };
        assert!(!left.is_null() && !right.is_null());
        // Only the sign has a meaning.
        (left_len as i32 - right_len as i32) * 100
    }

    unsafe extern "C" fn destroy(collator: *mut c_void) {
        unsafe { (*collator.cast::<Log>()).destroyed += 1 };
    }

    fn check(rt: *mut IbexJsiRuntime, source: &str) {
        let (mut out, mut err) = (IbexJsiValue::UNDEFINED, IbexJsiError::EMPTY);
        let (data, len) = (source.as_ptr(), source.len());
        let status =
            unsafe { crate::ibex_jsi_eval(rt, data, len, std::ptr::null(), 0, &mut out, &mut err) };
        let passed =
            status == IBEX_JSI_OK && out.kind == IBEX_JSI_BOOL && unsafe { out.data.boolean };
        assert!(passed, "{source}");
    }

    #[cfg(feature = "collator-data")]
    #[test]
    fn the_host_does_not_compare_strings_with_the_data_of_icu4x() {
        let log: *mut Log = Box::into_raw(Box::default());
        let rt = unsafe { crate::ibex_jsi_runtime_create(0) };
        let (create, compare, destroy) = (Some(create as _), Some(compare as _), Some(destroy as _));
        unsafe { ibex_jsi_set_collator_fns(rt, log.cast(), create, compare, destroy) };
        check(rt, "['żaba', 'łoś', 'zebra', 'lody'].sort(new Intl.Collator('pl').compare).join() === 'lody,łoś,zebra,żaba'");
        unsafe {
            crate::ibex_jsi_runtime_destroy(rt);
            assert!((*log).created.is_empty());
            drop(Box::from_raw(log));
        }
    }

    #[cfg(not(feature = "collator-data"))]
    #[test]
    fn the_host_compares_strings() {
        let log: *mut Log = Box::into_raw(Box::default());
        let rt = unsafe { crate::ibex_jsi_runtime_create(0) };
        let (create, compare, destroy) = (Some(create as _), Some(compare as _), Some(destroy as _));
        unsafe { ibex_jsi_set_collator_fns(rt, log.cast(), create, compare, destroy) };

        check(rt, "'éé'.localeCompare('é') === 1 && 'é'.localeCompare('łł') === -1 && 'é'.localeCompare('') === 1");
        check(rt, "'é'.localeCompare('à', 'cy') === 1 && 'z'.localeCompare('é', 'cy') === -1");
        check(
            rt,
            "var options = { numeric: true, sensitivity: 'base', caseFirst: 'upper', ignorePunctuation: true };
            new Intl.Collator('de-AT-u-co-phonebk', options).compare('é', 'à') === 0",
        );
        check(rt, "['ééé', 'é', 'éé'].sort(new Intl.Collator('pl', { usage: 'search' }).compare).join() === 'é,éé,ééé'");
        // The engine compares ASCII text.
        let compared = unsafe { (*log).compared };
        check(rt, "'aa'.localeCompare('b') === -1");
        unsafe {
            assert_eq!((*log).compared, compared);
            assert_eq!(
                (*log).created,
                [
                    "en-US 3 0 false false",
                    "cy 3 0 false false",
                    "de-AT-u-co-phonebk 0 1 true true",
                    "pl-u-co-search 3 0 false false",
                ]
            );
            assert_eq!((*log).destroyed, 0);
            crate::ibex_jsi_runtime_destroy(rt);
            assert_eq!((*log).destroyed, 3);
        }

        // All three functions are necessary. This test does not know what the engine does then,
        // because another crate can turn on its collation data.
        let rt = unsafe { crate::ibex_jsi_runtime_create(0) };
        unsafe { ibex_jsi_set_collator_fns(rt, log.cast(), create, compare, None) };
        check(rt, "'é'.localeCompare('z') !== 0");
        unsafe {
            crate::ibex_jsi_runtime_destroy(rt);
            ibex_jsi_set_collator_fns(std::ptr::null_mut(), log.cast(), create, compare, destroy);
            assert_eq!((*log).created.len(), 4);
            drop(Box::from_raw(log));
        }
    }
}
