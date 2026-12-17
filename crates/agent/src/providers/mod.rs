//! Feed providers and action handlers, one file per feature group. See `README.md`.
//! `build.rs` generates the module list and `register_all`; this file never needs editing.

include!(concat!(env!("OUT_DIR"), "/providers_gen.rs"));
