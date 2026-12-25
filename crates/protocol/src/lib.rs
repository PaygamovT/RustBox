//! rustbox-protocol: shared types for the RustBox desktop agent and phone panel.
//!
//! `docs/PROTOCOL.md` is the contract; this crate implements it.

pub mod catalogue_ru;
pub mod config;
pub mod consts;
pub mod feed;
pub mod info;
pub mod locale;
pub mod pair;
pub mod place;
pub mod platform;
pub mod sse;
pub mod state;
pub mod template;
pub mod voice;

pub use config::{
    is_hex_color, Config, DisplayConfig, Grid, LanConfig, Page, Theme, Widget, CARD_STYLES, FONTS,
    MAX_GRID_COLS, MAX_GRID_ROWS,
};
pub use consts::*;
pub use feed::{
    active_feed_ids, resolve_feed_ids, served_feed_ids, split_feed_id, stack_children, FeedEvent,
    FeedInfo, GLOBAL_FEEDS,
};
pub use info::{Info, PhoneApp, UpdateInfo};
pub use pair::{check_string, PairClaimRequest, PairClaimResponse, PairData, PairStart};
pub use place::{parse_coords, parse_place, Place};
pub use platform::{ActionRequest, ActionResponse, SecretPut, SecretsList, WidgetDataEvent};
pub use sse::{parse_sse_event, PageEvent, RawSseEvent, SseError, SseEvent, SseParser, KEEPALIVE};
pub use state::{Cpu, Disk, Net, NetIface, Ping, Ram, State};
pub use template::{
    builtin_templates, builtin_widget_defs, catalogue_groups, known_widget_types, template_groups,
    widget_def, OptionDef, OptionKind, OptionWhen, Template, TemplateWidget, WidgetDef,
};
