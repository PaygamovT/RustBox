//! Group "ai-code" (category AI & code): provider quotas, local coding-agent sessions, GitHub /
//! Gitea / GitHub stars, llama-swap and the Hermes office.
//!
//! | feed | interval | data |
//! |---|---|---|
//! | `quotas:<providers csv>\|<on>` | 30 s (providers are asked at most every 3 min) | `{providers: [Card], codex_session: {..}\|null}`; `on=false` answers `{providers: []}` without any work (clock status line off) |
//! | `ai-sessions` | 3 s | `{sessions: [{agent, id, title, branch, state: working\|waiting\|idle, updated}]}` |
//! | `github:<secret>\|<notes>` | 3 min | `{user, notifications, review_requests: [Pr], my_prs: [Pr], notes: [Note]}` |
//! | `gitea:<host>\|<secret>\|<notes>` | 3 min | same shape as `github` |
//! | `stars:<repos csv>` | 10 min | `{repos: [{repo, stars, day, week, error}]}` (`day`/`week` = change, null without history) |
//! | `llama-swap:<url>` | 5 s | `{connected, error, version, loaded, gen_tps, today_requests, today_input, today_output, last_request}` |
//! | `hermes-office` | 5 s | `{online, agents: [{name, status, last_active}], boards: [{slug, name, icon}]}` |
//!
//! `Card` = `{id, name, plan, limits: [{label, percent, resets_at, window_s, severity, desc}], extra, updated_at, error}`;
//! a limit with `"about": true` has an estimated `resets_at`.
//!
//! Safety: tokens are only read, never refreshed or written, only sent to the provider's own API
//! (Claude: `api.anthropic.com`, Ollama, Z.ai) or to the forge host the user named (no redirects),
//! and never appear in feeds, errors or logs. CLI state is read from the user's home (override with
//! `RUSTBOX_AI_HOME` for tests); development-only overrides of the API bases: `RUSTBOX_GITHUB_API`,
//! `RUSTBOX_CLAUDE_USAGE_URL`, `RUSTBOX_OLLAMA_URL`, `RUSTBOX_ZAI_URL`.
//! There are no actions.

use std::path::PathBuf;

use crate::platform::Registry;

#[path = "ai_code/claude_app.rs"]
mod claude_app;
#[path = "ai_code/claude_cli.rs"]
mod claude_cli;
#[path = "ai_code/forge.rs"]
mod forge;
#[path = "ai_code/local.rs"]
mod local;
#[path = "ai_code/quotas.rs"]
mod quotas;
#[path = "ai_code/util.rs"]
mod util;

pub use forge::Endpoints as ForgeEndpoints;
pub use quotas::Endpoints as QuotaEndpoints;

/// Where the CLI state of the coding agents lives.
#[derive(Clone)]
pub struct Paths {
    pub home: PathBuf,
}

impl Paths {
    /// `RUSTBOX_AI_HOME`, else the user's home directory.
    pub fn from_env() -> Paths {
        let home = std::env::var_os("RUSTBOX_AI_HOME")
            .map(PathBuf::from)
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        Paths { home }
    }

    /// Claude Code's folder (`CLAUDE_CONFIG_DIR` or `~/.claude`).
    pub fn claude_dir(&self) -> PathBuf {
        std::env::var_os("CLAUDE_CONFIG_DIR")
            .filter(|_| std::env::var_os("RUSTBOX_AI_HOME").is_none())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.home.join(".claude"))
    }

    /// Folders where the Claude desktop app may keep its files.
    pub fn claude_app_dirs(&self) -> Vec<PathBuf> {
        if dirs::home_dir().as_ref() != Some(&self.home) {
            return vec![self.home.join("Claude")]; // tests, `RUSTBOX_AI_HOME`
        }
        let mut found: Vec<PathBuf> = dirs::config_dir().into_iter().map(|d| d.join("Claude")).collect();
        // Windows may redirect the folder of an app from a package
        #[cfg(windows)]
        if let Some(packages) = dirs::data_local_dir().map(|d| d.join("Packages")) {
            let claude = std::fs::read_dir(packages).into_iter().flatten().flatten();
            found.extend(
                claude
                    .filter(|e| e.file_name().to_string_lossy().starts_with("Claude_"))
                    .map(|e| e.path().join("LocalCache").join("Roaming").join("Claude")),
            );
        }
        found
    }

    /// Codex's folder (`CODEX_HOME` or `~/.codex`).
    pub fn codex_dir(&self) -> PathBuf {
        std::env::var_os("CODEX_HOME")
            .filter(|_| std::env::var_os("RUSTBOX_AI_HOME").is_none())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.home.join(".codex"))
    }

    /// Hermes' home (`HERMES_HOME`, else `%LOCALAPPDATA%\hermes` on Windows, else `~/.hermes`).
    pub fn hermes_dir(&self) -> PathBuf {
        if std::env::var_os("RUSTBOX_AI_HOME").is_none() {
            if let Some(p) = std::env::var_os("HERMES_HOME") {
                return PathBuf::from(p);
            }
            #[cfg(windows)]
            if let Some(p) = dirs::data_local_dir() {
                return p.join("hermes");
            }
        }
        self.home.join(".hermes")
    }
}

pub fn register(reg: &mut Registry) {
    let paths = Paths::from_env();
    quotas::register(reg, paths.clone(), QuotaEndpoints::from_env());
    forge::register(reg, ForgeEndpoints::from_env());
    local::register(reg, paths);
}
