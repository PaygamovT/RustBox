//! Widget group "ai-code" (category AI & code): `quotas`, `codexbar`, `quotaring`, `sessions`,
//! `github`, `gitea`, `github-stars`, `llama-swap`, `hermes-office`.
//! Catalogue: `crates/protocol/catalogue/ai-code.json`; agent feeds:
//! `crates/agent/src/providers/ai_code.rs`. The widgets only read feeds (no actions).

#[path = "ai_code/card.rs"]
mod card;
#[path = "ai_code/common.rs"]
pub mod common;
#[path = "ai_code/forge.rs"]
mod forge;
#[path = "ai_code/local.rs"]
mod local;
#[path = "ai_code/quota.rs"]
mod quota;
#[path = "ai_code/sessions.rs"]
mod sessions;

use super::WidgetRegistry;

pub fn register(reg: &mut WidgetRegistry) {
    quota::register(reg);
    sessions::register(reg);
    forge::register(reg);
    local::register(reg);
}
