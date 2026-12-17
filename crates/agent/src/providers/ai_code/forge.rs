//! Feeds `github:<secret>|<notes>`, `gitea:<host>|<secret>|<notes>` and `stars:<repos>|<secret>`.
//!
//! Everything is read only. The token is the value of the named secret; it is sent in a header to
//! `api.github.com` (GitHub) or to the Gitea host the user named (no redirects are followed, and
//! plain http is only accepted for this computer or the local network). It never appears in a
//! feed, an error or a log line.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use super::util::{clean_base, iso_ms, valid_repo};
use crate::platform::{HttpClient, Provider, ProviderCtx, Registry};

/// API base URLs (overridable for tests and screenshots).
#[derive(Clone)]
pub struct Endpoints {
    pub github: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Endpoints { github: "https://api.github.com".into() }
    }
}

impl Endpoints {
    /// `RUSTBOX_GITHUB_API` replaces `https://api.github.com` (development only).
    pub fn from_env() -> Endpoints {
        let mut e = Endpoints::default();
        if let Some(v) = std::env::var("RUSTBOX_GITHUB_API").ok().and_then(|v| clean_base(&v, false)) {
            e.github = v;
        }
        e
    }
}

const MAX_PRS: usize = 8;
const MAX_NOTES: usize = 12;

fn token_for(ctx: &ProviderCtx, secret: &str, what: &str) -> Result<String> {
    ctx.secrets
        .get(secret)
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .ok_or_else(|| anyhow!("Store a {what} access token as the secret `{secret}`"))
}

/// A refused token or a limit as a readable message; anything else a short generic one.
fn explain(e: &anyhow::Error, what: &str) -> anyhow::Error {
    let s = e.to_string();
    if s.contains("401") {
        anyhow!("{what} refused the access token")
    } else if s.contains("403") || s.contains("429") {
        anyhow!("{what} refused the request (permission or rate limit)")
    } else {
        anyhow!("Could not reach {what}: {}", s.chars().take(100).collect::<String>())
    }
}

#[allow(clippy::too_many_arguments)]
fn pr_json(repo: &str, number: i64, title: &str, author: Option<&str>, draft: bool, review: Option<&str>, ci: Option<&str>, updated: i64) -> Value {
    json!({ "repo": repo, "number": number, "title": title, "author": author,
            "draft": draft, "review": review, "ci": ci, "updated": updated })
}

// ---------------------------------------------------------------- GitHub

const GRAPHQL: &str = r#"query {
  viewer {
    login
    pullRequests(states: OPEN, first: 8, orderBy: {field: UPDATED_AT, direction: DESC}) {
      nodes {
        number title isDraft reviewDecision updatedAt
        repository { nameWithOwner }
        commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
      }
    }
  }
  search(query: "is:pr is:open archived:false review-requested:@me", type: ISSUE, first: 8) {
    nodes {
      ... on PullRequest { number title isDraft updatedAt author { login } repository { nameWithOwner } }
    }
  }
}"#;

/// Shapes the GraphQL answer (`data`) into the feed.
pub fn shape_github(data: &Value) -> Value {
    let ms = |v: &Value| v.as_str().and_then(iso_ms).unwrap_or(0);
    let viewer = &data["viewer"];
    let mine: Vec<Value> = viewer["pullRequests"]["nodes"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or_default()
        .iter()
        .take(MAX_PRS)
        .map(|n| {
            let ci = n["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"].as_str();
            pr_json(
                n["repository"]["nameWithOwner"].as_str().unwrap_or(""),
                n["number"].as_i64().unwrap_or(0),
                n["title"].as_str().unwrap_or(""),
                None,
                n["isDraft"].as_bool().unwrap_or(false),
                n["reviewDecision"].as_str(),
                ci,
                ms(&n["updatedAt"]),
            )
        })
        .collect();
    let reviews: Vec<Value> = data["search"]["nodes"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or_default()
        .iter()
        .filter(|n| n["number"].is_number())
        .take(MAX_PRS)
        .map(|n| {
            pr_json(
                n["repository"]["nameWithOwner"].as_str().unwrap_or(""),
                n["number"].as_i64().unwrap_or(0),
                n["title"].as_str().unwrap_or(""),
                n["author"]["login"].as_str(),
                n["isDraft"].as_bool().unwrap_or(false),
                None,
                None,
                ms(&n["updatedAt"]),
            )
        })
        .collect();
    json!({ "user": viewer["login"], "review_requests": reviews, "my_prs": mine })
}

/// REST notifications -> rows (newest first, at most `max`).
pub fn shape_github_notes(list: &Value, max: usize) -> Vec<Value> {
    list.as_array()
        .map(|a| a.as_slice())
        .unwrap_or_default()
        .iter()
        .filter(|n| n["subject"].is_object())
        .take(max)
        .map(|n| {
            let s = &n["subject"];
            let kind = s["type"].as_str().unwrap_or("");
            let tail = s["url"].as_str().and_then(|u| u.rsplit('/').next()).and_then(|t| t.parse::<i64>().ok());
            let number = if matches!(kind, "PullRequest" | "Issue") { tail.unwrap_or(0) } else { 0 };
            json!({ "repo": n["repository"]["full_name"].as_str().unwrap_or(""),
                    "title": s["title"].as_str().unwrap_or(""), "type": kind,
                    "reason": n["reason"], "number": number,
                    "updated": n["updated_at"].as_str().and_then(iso_ms).unwrap_or(0) })
        })
        .collect()
}

struct GitHub {
    ep: Endpoints,
}

impl Provider for GitHub {
    fn name(&self) -> &'static str {
        "github"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(180)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let (secret, notes) = param.unwrap_or("").split_once('|').unwrap_or((param.unwrap_or(""), "false"));
        if secret.is_empty() {
            bail!("Set the name of the secret that holds the GitHub token");
        }
        let token = token_for(ctx, secret, "GitHub")?;
        let auth = format!("Bearer {token}");
        let headers = [
            ("Authorization", auth.as_str()),
            ("Accept", "application/vnd.github+json"),
            ("X-GitHub-Api-Version", "2022-11-28"),
        ];
        let answer = ctx
            .http
            .post_json(&format!("{}/graphql", self.ep.github), &json!({ "query": GRAPHQL }), &headers)
            .map_err(|e| explain(&e, "GitHub"))?;
        if answer["data"].is_null() {
            bail!("GitHub answered with an error ({})", answer["errors"][0]["type"].as_str().unwrap_or("unknown"));
        }
        let mut out = shape_github(&answer["data"]);
        // notifications are optional: a token without that permission only loses them
        let (mut count, mut items) = (0usize, Vec::new());
        if let Ok(list) = ctx.http.get_json(&format!("{}/notifications?per_page=50", self.ep.github), &headers) {
            count = list.as_array().map_or(0, Vec::len);
            if notes == "true" {
                items = shape_github_notes(&list, MAX_NOTES);
            }
        }
        out["notifications"] = json!(count);
        out["notes"] = json!(items);
        out["updated_at"] = json!(ctx.clock.now_ms());
        Ok(out)
    }
}

// ---------------------------------------------------------------- Gitea

fn gitea_ci(state: &str, total: i64) -> Option<&'static str> {
    if total == 0 {
        return None;
    }
    match state {
        "success" => Some("SUCCESS"),
        "failure" => Some("FAILURE"),
        "error" => Some("ERROR"),
        "pending" | "warning" => Some("PENDING"),
        _ => None,
    }
}

struct Gitea {
    http: HttpClient,
}

impl Gitea {
    fn get(&self, base: &str, token: &str, path: &str) -> Result<Value> {
        let auth = format!("token {token}");
        self.http
            .get_json(&format!("{base}/api/v1{path}"), &[("Authorization", &auth), ("Accept", "application/json")])
            .map_err(|e| explain(&e, "Gitea"))
    }

    fn search(&self, base: &str, token: &str, query: &str, only_author: Option<&str>) -> Result<Vec<Value>> {
        let v = self.get(base, token, &format!("/repos/issues/search?{query}&page=1&limit={MAX_PRS}"))?;
        Ok(v.as_array()
            .map(|a| a.as_slice())
            .unwrap_or_default()
            .iter()
            .filter(|i| only_author.is_none_or(|a| i["user"]["login"].as_str() == Some(a)))
            .take(MAX_PRS)
            .map(|i| {
                pr_json(
                    i["repository"]["full_name"].as_str().unwrap_or(""),
                    i["number"].as_i64().unwrap_or(0),
                    i["title"].as_str().unwrap_or(""),
                    i["user"]["login"].as_str(),
                    i["pull_request"]["draft"].as_bool().unwrap_or(false),
                    None,
                    None,
                    i["updated_at"].as_str().and_then(iso_ms).unwrap_or(0),
                )
            })
            .collect())
    }

    fn ci(&self, base: &str, token: &str, repo: &str, number: i64) -> Option<&'static str> {
        if !valid_repo(repo) {
            return None;
        }
        let pull = self.get(base, token, &format!("/repos/{repo}/pulls/{number}")).ok()?;
        let sha = pull["head"]["sha"].as_str().filter(|s| s.chars().all(|c| c.is_ascii_hexdigit()))?;
        let st = self.get(base, token, &format!("/repos/{repo}/commits/{sha}/status")).ok()?;
        gitea_ci(st["state"].as_str().unwrap_or(""), st["total_count"].as_i64().unwrap_or(1))
    }
}

impl Provider for Gitea {
    fn name(&self) -> &'static str {
        "gitea"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(180)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        // host may contain ':' but never '|'
        let mut parts = param.unwrap_or("").split('|');
        let (host, secret, notes) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or("false"));
        if host.is_empty() || secret.is_empty() {
            bail!("Set the server address and the name of the secret that holds the Gitea token");
        }
        let base = clean_base(host, true)
            .ok_or_else(|| anyhow!("The Gitea address does not look right (https, or http inside the local network)"))?;
        let token = token_for(ctx, secret, "Gitea")?;
        let user = self.get(&base, &token, "/user")?;
        let login = user["login"].as_str().map(String::from);
        let reviews = self.search(&base, &token, "state=open&type=pulls&review_requested=true", None)?;
        let mut mine = match &login {
            Some(l) => self.search(&base, &token, "state=open&type=pulls&created=true", Some(l))?,
            None => Vec::new(),
        };
        // CI of my pull requests, in parallel (a sample has 10 s)
        let states: Vec<Option<&'static str>> = std::thread::scope(|s| {
            let jobs: Vec<_> = mine
                .iter()
                .map(|p| {
                    let (repo, n) = (p["repo"].as_str().unwrap_or("").to_string(), p["number"].as_i64().unwrap_or(0));
                    let (base, token) = (&base, &token);
                    s.spawn(move || self.ci(base, token, &repo, n))
                })
                .collect();
            jobs.into_iter().map(|j| j.join().unwrap_or(None)).collect()
        });
        for (p, ci) in mine.iter_mut().zip(states) {
            p["ci"] = json!(ci);
        }
        let list = self.get(&base, &token, "/notifications?status-types=unread&page=1&limit=50");
        let (count, items) = match list {
            Ok(v) => {
                let n = v.as_array().map_or(0, Vec::len);
                let items: Vec<Value> = if notes == "true" {
                    v.as_array()
                        .map(|a| a.as_slice())
                        .unwrap_or_default()
                        .iter()
                        .take(MAX_NOTES)
                        .map(|t| {
                            let s = &t["subject"];
                            let tail = s["url"].as_str().and_then(|u| u.rsplit('/').next()).and_then(|x| x.parse::<i64>().ok());
                            json!({ "repo": t["repository"]["full_name"].as_str().unwrap_or(""),
                                    "title": s["title"].as_str().unwrap_or(""),
                                    "type": s["type"].as_str().unwrap_or(""),
                                    "reason": null, "number": tail.unwrap_or(0),
                                    "updated": t["updated_at"].as_str().and_then(iso_ms).unwrap_or(0) })
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                (n, items)
            }
            Err(_) => (0, Vec::new()),
        };
        Ok(json!({ "user": login, "review_requests": reviews, "my_prs": mine,
                   "notifications": count, "notes": items, "updated_at": ctx.clock.now_ms() }))
    }
}

// ---------------------------------------------------------------- stars

const HISTORY_DAYS: i64 = 15;
const MAX_STAR_REPOS: usize = 8;

type History = BTreeMap<String, BTreeMap<String, i64>>;

fn day_of(ms: u64) -> chrono::NaiveDate {
    chrono::DateTime::from_timestamp_millis(ms as i64).map_or(chrono::NaiveDate::MIN, |d| d.date_naive())
}

fn load_history(path: &Path) -> History {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_history(path: &Path, h: &History) {
    let tmp = path.with_extension("tmp");
    if let Ok(text) = serde_json::to_string(h) {
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

/// `(change since the last earlier day, change since the oldest day of the last week)` for `stars`.
pub fn star_changes(days: &BTreeMap<String, i64>, today: chrono::NaiveDate, stars: i64) -> (Option<i64>, Option<i64>) {
    let earlier = |d: &(&String, &i64)| d.0.parse::<chrono::NaiveDate>().is_ok_and(|x| x < today);
    let day = days.iter().rfind(|d| earlier(d)).map(|(_, c)| stars - c);
    let week = days
        .iter()
        .find(|d| earlier(d) && d.0.parse::<chrono::NaiveDate>().is_ok_and(|x| (today - x).num_days() <= 7))
        .map(|(_, c)| stars - c);
    (day, week)
}

struct Stars {
    ep: Endpoints,
    file: Mutex<()>,
}

impl Provider for Stars {
    fn name(&self) -> &'static str {
        "stars"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(600)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let (list, secret) = param.unwrap_or("").split_once('|').unwrap_or((param.unwrap_or(""), ""));
        let repos: Vec<&str> = list.split(',').map(str::trim).filter(|r| !r.is_empty()).take(MAX_STAR_REPOS).collect();
        if repos.is_empty() {
            bail!("Add at least one repository (owner/name)");
        }
        // an optional token only raises the rate limit; a missing secret means anonymous
        let auth = (!secret.is_empty()).then(|| ctx.secrets.get(secret)).flatten().map(|t| format!("Bearer {}", t.trim()));
        let mut headers = vec![("Accept", "application/vnd.github+json")];
        if let Some(a) = &auth {
            headers.push(("Authorization", a.as_str()));
        }
        let today = day_of(ctx.clock.now_ms());
        let path = ctx.data_dir.join("github-stars.json");
        let _guard = self.file.lock().unwrap();
        let mut history = load_history(&path);
        let mut rows = Vec::new();
        let mut changed = false;
        for repo in repos {
            if !valid_repo(repo) {
                rows.push(json!({ "repo": repo, "stars": null, "day": null, "week": null, "error": "not owner/name" }));
                continue;
            }
            match ctx.http.get_json(&format!("{}/repos/{repo}", self.ep.github), &headers) {
                Ok(v) => {
                    let Some(stars) = v["stargazers_count"].as_i64() else {
                        rows.push(json!({ "repo": repo, "stars": null, "day": null, "week": null, "error": "no star count" }));
                        continue;
                    };
                    let days = history.entry(repo.to_string()).or_default();
                    let (day, week) = star_changes(days, today, stars);
                    days.insert(today.to_string(), stars);
                    days.retain(|d, _| d.parse::<chrono::NaiveDate>().is_ok_and(|x| (today - x).num_days() < HISTORY_DAYS));
                    changed = true;
                    rows.push(json!({ "repo": repo, "stars": stars, "day": day, "week": week, "error": null }));
                }
                Err(e) => {
                    let s = e.to_string();
                    let msg = if s.contains("404") {
                        "repository not found"
                    } else if s.contains("403") || s.contains("429") {
                        "rate limited (store a token)"
                    } else {
                        "could not reach GitHub"
                    };
                    rows.push(json!({ "repo": repo, "stars": null, "day": null, "week": null, "error": msg }));
                }
            }
        }
        if changed {
            save_history(&path, &history);
        }
        Ok(json!({ "repos": rows }))
    }
}

pub fn register(reg: &mut Registry, ep: Endpoints) {
    reg.register_provider(Box::new(GitHub { ep: ep.clone() }));
    reg.register_provider(Box::new(Gitea { http: HttpClient::without_redirects(Duration::from_secs(6)) }));
    reg.register_provider(Box::new(Stars { ep, file: Mutex::new(()) }));
}

#[cfg(test)]
mod tests {
    use super::super::quotas::tests::{ctx, serve};
    use super::*;
    use crate::platform::{MemSecretStore, SecretStore};
    use std::sync::Arc;

    fn gh_fixture(path: &str) -> (u16, String) {
        if path.starts_with("/graphql") {
            (
                200,
                json!({"data": {
                    "viewer": {"login": "me", "pullRequests": {"nodes": [
                        {"number": 7, "title": "Add thing", "isDraft": false, "reviewDecision": "APPROVED",
                         "updatedAt": "2026-05-01T10:00:00Z", "repository": {"nameWithOwner": "me/app"},
                         "commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": "SUCCESS"}}}]}},
                        {"number": 8, "title": "WIP", "isDraft": true, "reviewDecision": null,
                         "updatedAt": "2026-05-02T10:00:00Z", "repository": {"nameWithOwner": "me/app"},
                         "commits": {"nodes": []}}]}},
                    "search": {"nodes": [
                        {"number": 3, "title": "Fix bug", "isDraft": false, "updatedAt": "2026-05-03T10:00:00Z",
                         "author": {"login": "bob"}, "repository": {"nameWithOwner": "org/lib"}}, {}]}}})
                .to_string(),
            )
        } else if path.starts_with("/notifications") {
            (
                200,
                json!([{"reason": "review_requested", "updated_at": "2026-05-03T11:00:00Z",
                        "repository": {"full_name": "org/lib"},
                        "subject": {"title": "Fix bug", "type": "PullRequest", "url": "https://api.github.com/repos/org/lib/pulls/3"}},
                       {"reason": "mention", "updated_at": "2026-05-03T12:00:00Z", "repository": {"full_name": "org/lib"},
                        "subject": {"title": "Release v2", "type": "Release", "url": "https://api.github.com/repos/org/lib/releases/9"}}])
                .to_string(),
            )
        } else {
            (404, "{}".into())
        }
    }

    #[test]
    fn github_reads_prs_ci_and_notifications_with_the_stored_token() {
        let dir = tempfile::tempdir().unwrap();
        let url = serve(|path, auth| {
            if auth != "Bearer ghp_secretvalue" {
                return (401, "{}".into());
            }
            gh_fixture(path)
        });
        let g = GitHub { ep: Endpoints { github: url } };
        let secrets = Arc::new(MemSecretStore::new());
        let c = ctx(dir.path(), secrets.clone(), 5);
        let missing = g.sample(&c, Some("github_token|true")).unwrap_err().to_string();
        assert!(missing.contains("github_token"), "{missing}");
        secrets.set("github_token", Some("ghp_secretvalue".to_string())).unwrap();
        let d = g.sample(&ctx(dir.path(), secrets, 5), Some("github_token|true")).unwrap();
        assert_eq!(d["user"], "me");
        assert_eq!(d["my_prs"][0]["ci"], "SUCCESS");
        assert_eq!(d["my_prs"][0]["review"], "APPROVED");
        assert_eq!(d["my_prs"][1]["draft"], true);
        assert_eq!(d["review_requests"].as_array().unwrap().len(), 1);
        assert_eq!(d["review_requests"][0]["author"], "bob");
        assert_eq!(d["notifications"], 2);
        assert_eq!(d["notes"][0]["number"], 3);
        assert_eq!(d["notes"][1]["number"], 0);
        assert!(!d.to_string().contains("ghp_secretvalue"));
        // titles only when asked for
        let g2 = g.sample(&c, Some("github_token|false"));
        assert!(g2.is_err() || g2.unwrap()["notes"].as_array().unwrap().is_empty());
    }

    #[test]
    fn github_refused_token_is_a_readable_error_without_the_token() {
        let dir = tempfile::tempdir().unwrap();
        let url = serve(|_, _| (401, "{}".into()));
        let g = GitHub { ep: Endpoints { github: url } };
        let secrets = Arc::new(MemSecretStore::new());
        secrets.set("t", Some("ghp_abcdefghijklmnop".to_string())).unwrap();
        let e = g.sample(&ctx(dir.path(), secrets, 5), Some("t|false")).unwrap_err().to_string();
        assert_eq!(e, "GitHub refused the access token");
    }

    #[test]
    fn gitea_reads_reviews_own_prs_ci_and_unread_notifications() {
        let dir = tempfile::tempdir().unwrap();
        let url = serve(|path, auth| {
            if auth != "token gt-secret-token-value" {
                return (401, "{}".into());
            }
            let body = if path.starts_with("/api/v1/user") {
                json!({"login": "me"})
            } else if path.contains("review_requested=true") {
                json!([{"number": 5, "title": "Review me", "user": {"login": "amy"}, "updated_at": "2026-05-01T00:00:00Z",
                        "repository": {"full_name": "team/app"}, "pull_request": {"draft": false}}])
            } else if path.contains("created=true") {
                json!([{"number": 9, "title": "Mine", "user": {"login": "me"}, "updated_at": "2026-05-02T00:00:00Z",
                        "repository": {"full_name": "team/app"}, "pull_request": {"draft": true}},
                       {"number": 10, "title": "Not mine", "user": {"login": "other"}, "updated_at": "2026-05-02T00:00:00Z",
                        "repository": {"full_name": "team/app"}}])
            } else if path.starts_with("/api/v1/repos/team/app/pulls/9") {
                json!({"head": {"sha": "abc123"}})
            } else if path.starts_with("/api/v1/repos/team/app/commits/abc123/status") {
                json!({"state": "failure", "total_count": 2})
            } else if path.starts_with("/api/v1/notifications") {
                json!([{"subject": {"title": "Build broke", "type": "Pull", "url": "http://h/api/v1/repos/team/app/issues/9"},
                        "repository": {"full_name": "team/app"}, "updated_at": "2026-05-03T00:00:00Z"}])
            } else {
                return (404, "{}".into());
            };
            (200, body.to_string())
        });
        let g = Gitea { http: HttpClient::without_redirects(Duration::from_secs(5)) };
        let secrets = Arc::new(MemSecretStore::new());
        secrets.set("gitea_token", Some("gt-secret-token-value".to_string())).unwrap();
        let c = ctx(dir.path(), secrets, 5);
        let d = g.sample(&c, Some(&format!("{url}|gitea_token|true"))).unwrap();
        assert_eq!(d["user"], "me");
        assert_eq!(d["review_requests"][0]["author"], "amy");
        assert_eq!(d["my_prs"].as_array().unwrap().len(), 1, "other people's PRs are filtered");
        assert_eq!(d["my_prs"][0]["ci"], "FAILURE");
        assert_eq!(d["my_prs"][0]["draft"], true);
        assert_eq!(d["notifications"], 1);
        assert_eq!(d["notes"][0]["number"], 9);
        assert!(!d.to_string().contains("secret-token"));
    }

    #[test]
    fn gitea_rejects_a_public_http_address_and_a_missing_secret() {
        let dir = tempfile::tempdir().unwrap();
        let g = Gitea { http: HttpClient::default() };
        let secrets = Arc::new(MemSecretStore::new());
        let c = ctx(dir.path(), secrets, 5);
        let e = g.sample(&c, Some("http://git.example.com|t|false")).unwrap_err().to_string();
        assert!(e.contains("does not look right"));
        let e = g.sample(&c, Some("https://git.example.com|t|false")).unwrap_err().to_string();
        assert!(e.contains("secret `t`"));
    }

    #[test]
    fn gitea_does_not_follow_a_redirect_with_the_token() {
        let dir = tempfile::tempdir().unwrap();
        let other = serve(|_, auth| {
            assert!(auth.is_empty(), "the token must not reach another host");
            (200, "{}".into())
        });
        let target = format!("{other}/stolen");
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            for s in l.incoming() {
                let Ok(mut s) = s else { break };
                let mut b = [0u8; 4096];
                let _ = s.read(&mut b);
                let _ = s.write_all(format!("HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
            }
        });
        let g = Gitea { http: HttpClient::without_redirects(Duration::from_secs(5)) };
        let secrets = Arc::new(MemSecretStore::new());
        secrets.set("t", Some("tok-123456789012345678901".to_string())).unwrap();
        let res = g.sample(&ctx(dir.path(), secrets, 5), Some(&format!("http://{addr}|t|false")));
        assert!(res.is_err());
    }

    #[test]
    fn star_changes_use_the_last_earlier_day_and_the_oldest_of_the_week() {
        let d = |s: &str| s.parse::<chrono::NaiveDate>().unwrap();
        let mut days = BTreeMap::new();
        days.insert("2026-05-01".to_string(), 100);
        days.insert("2026-05-06".to_string(), 110);
        days.insert("2026-05-09".to_string(), 118);
        let today = d("2026-05-10");
        assert_eq!(star_changes(&days, today, 120), (Some(2), Some(10)));
        assert_eq!(star_changes(&BTreeMap::new(), today, 5), (None, None));
    }

    #[test]
    fn stars_fetch_counts_and_keep_a_history_between_samples() {
        let dir = tempfile::tempdir().unwrap();
        let counts = Arc::new(std::sync::atomic::AtomicI64::new(50));
        let c2 = counts.clone();
        let url = serve(move |path, _| match path {
            "/repos/o/r" => (200, json!({"stargazers_count": c2.load(std::sync::atomic::Ordering::SeqCst)}).to_string()),
            _ => (404, "{}".into()),
        });
        let s = Stars { ep: Endpoints { github: url }, file: Mutex::new(()) };
        let secrets = Arc::new(MemSecretStore::new());
        let day1 = 1_777_000_000_000u64;
        let d = s.sample(&ctx(dir.path(), secrets.clone(), day1), Some("o/r,o/missing,../x|")).unwrap();
        assert_eq!(d["repos"][0]["stars"], 50);
        assert!(d["repos"][0]["day"].is_null());
        assert_eq!(d["repos"][1]["error"], "repository not found");
        assert_eq!(d["repos"][2]["error"], "not owner/name");
        counts.store(57, std::sync::atomic::Ordering::SeqCst);
        let d = s.sample(&ctx(dir.path(), secrets, day1 + 86_400_000), Some("o/r|")).unwrap();
        assert_eq!(d["repos"][0]["stars"], 57);
        assert_eq!(d["repos"][0]["day"], 7);
        assert_eq!(d["repos"][0]["week"], 7);
    }
}
