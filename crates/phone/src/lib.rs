//! rustbox-phone: the RustBox phone panel.
//!
//! * [`core`] is platform independent (connection manager, layout, paging,
//!   widget view models) and fully unit-tested.
//! * `ui` (feature `ui`, default) is the macroquad shell shared by the Android
//!   activity and the desktop preview binary.

pub mod core;

#[cfg(feature = "ui")]
pub mod ui;
#[cfg(feature = "ui")]
pub mod widgets;
