//! Whole-program compilation: types proven by looking at the complete program, and C functions
//! that rely on them instead of checking.

pub(crate) mod cfg;
mod dump;
pub(crate) mod emit;
pub(crate) mod heap;
pub(crate) mod natives;
pub(crate) mod plan;
pub(crate) mod solve;
pub(crate) mod state;
pub(crate) mod transfer;
pub(crate) mod tier;
pub(crate) mod types;
mod views;
mod copies;
mod reuse;
mod forward;
