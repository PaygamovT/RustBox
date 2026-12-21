//! Widget group "web-public": `stocks`, `crypto`, `exchange`, `feeds`, `hackernews`, `guba`,
//! `websites`, `html`, `image`, `push`. Catalogue: `crates/protocol/catalogue/web-public.json`;
//! agent feeds: `crates/agent/src/providers/web_public.rs`.

#[path = "web_public/markets.rs"]
mod markets;
#[path = "web_public/news.rs"]
mod news;
#[path = "web_public/push.rs"]
mod push;
#[path = "web_public/sites.rs"]
mod sites;
pub use sites::html_lines;
#[path = "web_public/util.rs"]
mod util;

use super::WidgetRegistry;

pub fn register(reg: &mut WidgetRegistry) {
    markets::register(reg);
    news::register(reg);
    sites::register(reg);
    push::register(reg);
}
