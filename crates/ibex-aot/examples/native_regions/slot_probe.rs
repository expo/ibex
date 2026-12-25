//! @ref LLP 0037.000.002#count-the-instructions-for-an-update — offline comparison with SmallValue.
//! Copy beside the generated slots.rs and link one set of implementations.
//! Nothing in this example is loaded by the VM.
use ibex_value::{HeapPtr32 as Off, SMI_MAX, SMI_MIN, STAG_OBJECT, SmallValue as V};
use slots::*;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};

mod slots {
    include!("slots.rs");
}

fn compare(word: u32, next: Off, checked: &mut [u64; 4]) {
    let original = V(word);
    let target = original.as_ptr();
    let well_formed = original.is_canonical() && target != Some(Off::NULL);
    let options = [
        well_formed,
        original.as_smi().is_some(),
        original == V::FALSE || original == V::TRUE,
        original == V::NULL || (original.tag() == STAG_OBJECT && well_formed),
    ];
    for (j, ok) in options.into_iter().enumerate() {
        let code = j as u32;
        assert_eq!(accepts(code, word), ok);
        let arbitrary_ok = match code {
            0 => well_formed,
            1 => V::from_smi(word as i32).is_some(),
            2 => word < 2,
            3 => Off::try_new(word).is_some(),
            _ => unreachable!(),
        };
        assert_eq!(valid(code, word), arbitrary_ok);
        if arbitrary_ok {
            assert_eq!(enter(code, restore(code, word)), word);
        }
        if !ok {
            continue;
        }
        checked[j] += 1;
        let raw = enter(code, word);
        assert!(valid(code, raw));
        let expected = match code {
            0 => word,
            1 => original.as_smi().unwrap() as u32,
            2 => (original == V::TRUE) as u32,
            3 => target.unwrap_or(Off::NULL).offset(),
            _ => unreachable!(),
        };
        assert_eq!(raw, expected);
        assert_eq!(edge(code, raw), target.unwrap_or(Off::NULL).offset());
        assert_eq!(restore(code, raw), word);
        let alt = if target.is_some() {
            next.offset() | original.tag()
        } else {
            word
        };
        let moved = forward(code, raw, next.offset());
        assert!(valid(code, moved));
        assert_eq!(restore(code, moved), alt);
        assert_eq!(
            edge(code, moved),
            V(alt).as_ptr().unwrap_or(Off::NULL).offset()
        );
    }
    for code in [4, 5, 255, u32::MAX] {
        assert!(!accepts(code, word) && !valid(code, word));
    }
}

fn check_slots() {
    let mut checked = [0u64; 4];
    let mut n = 0;
    let mut run = |word, dest| {
        compare(word, Off::new(dest), &mut checked);
        n += 1;
    };
    for x in [0u32, 0x1000_0000, 0x8000_0000, 0xf000_0000, u32::MAX] {
        for i in 0..8192u32 {
            run(x.wrapping_add(i.wrapping_sub(4096)), 8);
        }
    }
    for i in 0u32..=u16::MAX.into() {
        run(i << 16, 0xfff8);
        run((i << 16) | 65535, 0xfffffff8);
    }
    for v in [SMI_MIN, SMI_MIN + 1, -1, 0, 1, SMI_MAX - 1, SMI_MAX] {
        let word = V::try_from_f64_smi(v.into()).unwrap().0;
        run(word, 8);
    }
    for v in [
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        -0.0,
        1.5,
        -1.5,
        (SMI_MAX + 1).into(),
        (SMI_MIN - 1).into(),
    ] {
        assert!(V::try_from_f64_smi(v).is_none())
    }
    let mut x = 372109u32;
    for i in 0u32..=0x003fffff {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        run(x, i * 8 + 8);
    }
    assert_eq!(n, 4_366_343);
    println!("observed {n} accepted {checked:?}");
}

unsafe extern "C" {
    fn tagged_add_one(p: *mut i32);
    fn tagged_sub_one(p: *mut i32);
    fn unpack_add_one(p: *mut i32);
    fn raw_add_one(p: *mut i32);
    fn raw_sub_one(p: *mut i32);
}

// The only valid exit results are SMI_MIN - 1 and SMI_MAX + 1.
// The driver is single-threaded. A second exit would see a pending value.
static PENDING: AtomicI32 = AtomicI32::new(0);

#[unsafe(no_mangle)]
extern "C" fn slot_exit(_p: *mut i32, result: i32) {
    assert!(result == SMI_MIN - 1 || result == SMI_MAX + 1);
    assert_eq!(PENDING.swap(result, Relaxed), 0);
}

fn check_update(op: unsafe extern "C" fn(*mut i32), delta: i32, tagged: bool) -> u64 {
    let mut count = 0;
    let encode = |x| {
        if tagged {
            V::from_smi(x).unwrap().0 as i32
        } else {
            x
        }
    };
    for old in SMI_MIN..=SMI_MAX {
        let mut slot = encode(old);
        // SAFETY: The slot is live and initialized in the selected representation.
        // Each C function modifies at most this word, retaining no pointer.
        unsafe { op(&mut slot) };
        let expected = old + delta;
        if (SMI_MIN..=SMI_MAX).contains(&expected) {
            assert_eq!(PENDING.load(Relaxed), 0);
            assert_eq!(slot, encode(expected));
        } else {
            assert_eq!(PENDING.swap(0, Relaxed), expected);
            assert_eq!(slot, encode(old));
        }
        count += 1;
    }
    count
}

fn main() {
    check_slots();
    let mut updates = 0;
    updates += check_update(tagged_add_one, 1, true);
    updates += check_update(tagged_sub_one, -1, true);
    updates += check_update(unpack_add_one, 1, true);
    updates += check_update(raw_add_one, 1, false);
    updates += check_update(raw_sub_one, -1, false);
    assert_eq!(updates, 2_684_354_560);
    println!("verified {updates} field updates");
}
