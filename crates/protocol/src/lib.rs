//! rustbox-protocol: shared types for the RustBox desktop agent and phone panel.
//!
//! `docs/PROTOCOL.md` is the contract; this crate implements it.

pub mod config;
pub mod consts;
pub mod info;
pub mod pair;
pub mod sse;
pub mod state;
pub mod template;

pub use config::{
    Config, Grid, LanConfig, Page, Theme, Widget, KNOWN_WIDGET_TYPES, MAX_GRID_COLS, MAX_GRID_ROWS,
};
pub use consts::*;
pub use info::Info;
pub use pair::{check_string, PairClaimRequest, PairClaimResponse, PairData, PairStart};
pub use sse::{parse_sse_event, PageEvent, RawSseEvent, SseError, SseEvent, SseParser, KEEPALIVE};
pub use state::{Cpu, Disk, Net, NetIface, Ping, Ram, State};
pub use template::{
    builtin_templates, builtin_widget_defs, OptionDef, Template, TemplateWidget, WidgetDef,
};
