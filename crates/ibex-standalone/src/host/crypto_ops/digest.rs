//! AWS-LC compression behind RustCrypto's streaming digest traits.
//!
//! @ref LLP 0019.003#32-binary-data — the pinned `sha1` crate has no Arm
//! implementation. AWS-LC is linked already and selects one at run time.
use std::mem::MaybeUninit;

use aws_lc_sys::{
    SHA_CTX, SHA1_Final, SHA1_Init, SHA1_Update, SHA256_CTX, SHA256_Final, SHA256_Init, SHA256_Update,
};
use sha2::digest::{
    FixedOutput, FixedOutputReset, HashMarker, Output, OutputSizeUser, Reset, Update,
    core_api::BlockSizeUser,
    consts::{U20, U32, U64},
};

macro_rules! digest {
    ($name:ident, $ctx:ty, $size:ty, $init:path, $update:path, $finish:path) => {
        #[derive(Clone)]
        pub(super) struct $name($ctx);

        impl Default for $name {
            fn default() -> Self {
                let mut ctx = MaybeUninit::<$ctx>::zeroed();
                // SAFETY: every field is an integer, so zero is a valid value,
                // and the initializer writes only this plain context.
                unsafe {
                    $init(ctx.as_mut_ptr());
                    Self(ctx.assume_init())
                }
            }
        }

        impl HashMarker for $name {}

        impl OutputSizeUser for $name {
            type OutputSize = $size;
        }

        impl BlockSizeUser for $name {
            type BlockSize = U64;
        }

        impl Update for $name {
            fn update(&mut self, data: &[u8]) {
                // SAFETY: the slice is readable for its length, and the
                // context keeps a copy of any partial block, never a pointer.
                unsafe { $update(&mut self.0, data.as_ptr().cast(), data.len()) };
            }
        }

        impl FixedOutput for $name {
            fn finalize_into(mut self, out: &mut Output<Self>) {
                // SAFETY: the output type has exactly the digest's length.
                unsafe { $finish(out.as_mut_ptr(), &mut self.0) };
            }
        }

        impl Reset for $name {
            fn reset(&mut self) {
                *self = Self::default();
            }
        }

        impl FixedOutputReset for $name {
            fn finalize_into_reset(&mut self, out: &mut Output<Self>) {
                std::mem::take(self).finalize_into(out);
            }
        }
    };
}

digest!(Sha1, SHA_CTX, U20, SHA1_Init, SHA1_Update, SHA1_Final);
digest!(Sha256, SHA256_CTX, U32, SHA256_Init, SHA256_Update, SHA256_Final);
