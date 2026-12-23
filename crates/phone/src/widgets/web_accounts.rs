//! Widget group "web accounts": `mail`, `inbox`, `slack`, `trello`, `ha`, `ha-voice`, `hadash`,
//! `mqtt`, `jellyfin`, `camera`, `bambu`, `klipper`, `octoprint`. Catalogue:
//! `crates/protocol/catalogue/web-accounts.json`; agent feeds and actions:
//! `crates/agent/src/providers/web_accounts.rs`. Credentials never reach the phone: the widgets only
//! show feed data and send the actions their catalogue entry declares.

#[path = "web_accounts/home.rs"]
mod home;
#[path = "web_accounts/lists.rs"]
mod lists;
#[path = "web_accounts/media.rs"]
mod media;
#[path = "web_accounts/nas.rs"]
mod nas;
#[path = "web_accounts/printers.rs"]
mod printers;
#[path = "web_accounts/util.rs"]
mod util;

use super::WidgetRegistry;

pub fn register(reg: &mut WidgetRegistry) {
    lists::register(reg);
    home::register(reg);
    media::register(reg);
    printers::register(reg);
    nas::register(reg);
}
