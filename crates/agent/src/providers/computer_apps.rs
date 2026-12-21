//! Group "computer-apps" (Computer category): dictate, discord (+ bar, chat, pings), games, obs,
//! onair, rules, steam (+ activity, library). Catalogue: `crates/protocol/catalogue/computer-apps.json`.
//!
//! | feed | interval | data |
//! |---|---|---|
//! | `discord:<id secret>\|<secret secret>` | 2 s | `{state, error, muted, deafened, channel: {id,name,guild_id,users:[{id,name,muted,deaf}]}\|null, guilds: [{id,name,channels:[{id,name}]}], notifications: [{t,id,channel_id,title,body,author}]}`; `state` is `ok`, `starting`, `no_credentials`, `no_app`, `needs_approval`, `declined` or `error` |
//! | `obs:<ws url>\|<password secret>` | 2 s | `{connected, error, version, streaming, stream_ms, recording, paused, record_ms, scene, scenes, mic: {name, muted}\|null}` |
//! | `onair` | 2 s | `{mic: {supported, active, apps}, camera: {...}}` |
//! | `rulepush:<key>` | 1 s | `{key, on}` (values set by rules) |
//! | `rules:<rules text>` | 2 s | `{rules: [{name, text, active, error}], events: [{t, text}], paused_until}` |
//! | `steam:<key secret>\|<id>` | 30 s | `{friends: [{id,name,state,status,game,last_logoff}], online, total}` |
//! | `steam-activity:<key secret>\|<id>` | 30 s | `{events: [{t,id,name,kind,text}], friends}` |
//! | `steam-library` | 60 s | `{supported, games: [{appid,name,last_played,size}]}` |
//! | `games` | 1 s | `{supported, active, game, fps, frame_ms, low1, low01, hw, hist}` from `<data_dir>/games-live.json` |
//!
//! Actions (each handler re-reads the widget's options from the current config):
//! `discord.control {op: mute|deafen|leave|join, channel_id}`, `discord.open {channel_id}`,
//! `discord.clear`, `obs.control {op: record|pause|stream|mic|scene, scene}`,
//! `steam.launch {appid}`, `dictate.type {text}`, `dictate.key {key, mods}`, `rules.pause {minutes}`.
//!
//! Safety: control actions need the widget's `control` / `allowLaunch` option, ids come from the
//! last scan (channels, scenes, installed games), rules can only `push` and `notify`, typing is
//! limited to text and editing keys, credentials are secret names resolved here and never put
//! into feeds or errors, network and pipe calls have timeouts, Windows-only parts answer
//! `supported: false` / an error elsewhere.

use std::time::Duration;

use crate::platform::Registry;

#[path = "computer_apps/discord.rs"]
mod discord;
#[path = "computer_apps/games.rs"]
mod games;
#[path = "computer_apps/obs.rs"]
pub(crate) mod obs;
#[path = "computer_apps/onair.rs"]
pub(crate) mod onair;
#[path = "computer_apps/rules.rs"]
mod rules;
#[path = "computer_apps/steam.rs"]
mod steam;
#[path = "computer_apps/typing.rs"]
mod typing;
#[path = "computer_apps/vdf.rs"]
mod vdf;
#[path = "computer_apps/ws.rs"]
pub(crate) mod ws;

/// Development hooks (stub servers for screenshots and manual tests):
/// `RUSTBOX_DISCORD_IPC=host:port` (a TCP stand-in for the Discord pipe),
/// `RUSTBOX_DISCORD_TOKEN_URL` and `RUSTBOX_STEAM_API_BASE`.
fn env_or(name: &str, default: &str) -> String {
    std::env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| default.to_string())
}

fn connector() -> discord::Connector {
    match std::env::var("RUSTBOX_DISCORD_IPC") {
        Ok(addr) if !addr.is_empty() => std::sync::Arc::new(move || {
            let s = std::net::TcpStream::connect(&addr)?;
            Ok((Box::new(s.try_clone()?) as Box<dyn std::io::Read + Send>, Box::new(s) as Box<dyn std::io::Write + Send>))
        }),
        _ => discord::system_connector(),
    }
}

pub fn register(reg: &mut Registry) {
    let hub = discord::Discord::new(connector(), &env_or("RUSTBOX_DISCORD_TOKEN_URL", discord::TOKEN_URL), Duration::from_secs(2));
    reg.register_provider(Box::new(discord::DiscordFeed(hub.clone())));
    reg.register_action_handler(Box::new(discord::DiscordActions(hub)));

    reg.register_provider(Box::new(obs::ObsFeed));
    reg.register_action_handler(Box::new(obs::ObsActions));

    reg.register_provider(Box::new(onair::OnAirFeed));
    reg.register_provider(Box::new(onair::PushFeed));

    reg.register_provider(Box::new(rules::RulesFeed::new()));
    reg.register_action_handler(Box::new(rules::PauseAction));

    let api = steam::SteamApi::new(&env_or("RUSTBOX_STEAM_API_BASE", steam::API_BASE));
    reg.register_provider(Box::new(steam::FriendsFeed(api.clone())));
    reg.register_provider(Box::new(steam::ActivityFeed::new(api)));
    reg.register_provider(Box::new(steam::LibraryFeed));
    reg.register_action_handler(Box::new(steam::LaunchAction));

    reg.register_provider(Box::new(games::GamesFeed::default()));
    reg.register_action_handler(Box::new(typing::Dictate::system()));
}
