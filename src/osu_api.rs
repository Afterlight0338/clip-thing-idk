//! osu! API v2 (client credentials): a player's rank, country and picture for the cards.
//! Credentials: OSU_CLIENT_ID / OSU_CLIENT_SECRET env vars, else the env-style file in
//! Settings › General (default ~/.config/osu-api.env). Profiles are cached for a day in
//! ~/.cache/clip-thing-idk/users/; offline or without credentials everything still works.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub id: u64,
    pub username: String,
    pub country: String,
    pub global_rank: Option<u64>,
    pub country_rank: Option<u64>,
    pub pp: f64,
    pub avatar_url: String,
    /// Unix seconds when fetched.
    pub fetched: u64,
}

impl Profile {
    /// "#1,234 · JP #56" style line for the cards.
    pub fn rank_line(&self) -> String {
        let n = |v: u64| { let s = v.to_string(); let mut o = String::new(); for (i, c) in s.chars().enumerate() { if i > 0 && (s.len() - i) % 3 == 0 { o.push(','); } o.push(c); } o };
        match (self.global_rank, self.country_rank) {
            (Some(g), Some(c)) => format!("#{} · {} #{}", n(g), self.country, n(c)),
            (Some(g), None) => format!("#{}", n(g)),
            _ => self.country.clone(),
        }
    }
}

const TTL: u64 = 24 * 3600;

fn home() -> PathBuf { PathBuf::from(std::env::var("HOME").unwrap_or_default()) }
fn safe(name: &str) -> String { name.to_lowercase().chars().map(|c| if c.is_alphanumeric() || "-_".contains(c) { c } else { '_' }).collect() }
fn cache_dir() -> PathBuf { home().join(".cache/clip-thing-idk/users") }
/// Downloaded profile picture (used when the user hasn't set one).
pub fn avatar_file(player: &str) -> PathBuf { cache_dir().join(format!("{}.img", safe(player))) }
fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }

fn credentials() -> Option<(String, String)> {
    if let (Ok(id), Ok(secret)) = (std::env::var("OSU_CLIENT_ID"), std::env::var("OSU_CLIENT_SECRET")) { return Some((id, secret)); }
    let path = crate::settings::current().general.api_file.unwrap_or_else(|| home().join(".config/osu-api.env"));
    let text = std::fs::read_to_string(path).ok()?;
    let get = |k: &str| text.lines().find_map(|l| l.trim().strip_prefix(k)?.trim_start().strip_prefix('=').map(|v| v.trim().trim_matches('"').to_string()));
    Some((get("OSU_CLIENT_ID")?, get("OSU_CLIENT_SECRET")?)).filter(|(a, b)| !a.is_empty() && !b.is_empty())
}

fn agent() -> ureq::Agent { ureq::AgentBuilder::new().timeout(Duration::from_secs(8)).build() }

/// Bearer token, reused until shortly before it expires.
fn token() -> Option<String> {
    static TOKEN: Mutex<Option<(String, u64)>> = Mutex::new(None);
    let mut t = TOKEN.lock().ok()?;
    if let Some((tok, exp)) = t.as_ref() { if now() + 60 < *exp { return Some(tok.clone()); } }
    let (id, secret) = credentials()?;
    let resp: serde_json::Value = agent().post("https://osu.ppy.sh/oauth/token")
        .send_form(&[("client_id", id.as_str()), ("client_secret", secret.as_str()), ("grant_type", "client_credentials"), ("scope", "public")])
        .ok()?.into_string().ok().and_then(|s| serde_json::from_str(&s).ok())?;
    let tok = resp["access_token"].as_str()?.to_string();
    *t = Some((tok.clone(), now() + resp["expires_in"].as_u64().unwrap_or(3600)));
    Some(tok)
}

fn fetch(username: &str) -> Option<Profile> {
    let tok = token()?;
    let url = format!("https://osu.ppy.sh/api/v2/users/{}/osu?key=username", urlencode(username));
    let v: serde_json::Value = agent().get(&url).set("Authorization", &format!("Bearer {tok}")).call().ok()?.into_string().ok().and_then(|s| serde_json::from_str(&s).ok())?;
    let st = &v["statistics"];
    Some(Profile {
        id: v["id"].as_u64()?,
        username: v["username"].as_str().unwrap_or(username).to_string(),
        country: v["country_code"].as_str().unwrap_or_default().to_string(),
        global_rank: st["global_rank"].as_u64(),
        country_rank: st["country_rank"].as_u64(),
        pp: st["pp"].as_f64().unwrap_or(0.0),
        avatar_url: v["avatar_url"].as_str().unwrap_or_default().to_string(),
        fetched: now(),
    })
}

fn urlencode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Profile for `username`: fresh cache, else the API (also downloads the picture), else a stale
/// cache. None when disabled, offline without a cache, or the player doesn't exist.
pub fn profile(username: &str) -> Option<Profile> {
    if username.trim().is_empty() || !crate::settings::current().general.fetch_profiles { return None; }
    let file = cache_dir().join(format!("{}.json", safe(username)));
    let cached: Option<Profile> = std::fs::read_to_string(&file).ok().and_then(|s| serde_json::from_str(&s).ok());
    if let Some(c) = &cached { if now().saturating_sub(c.fetched) < TTL { return cached; } }
    let Some(p) = fetch(username) else { return cached };
    let _ = std::fs::create_dir_all(cache_dir());
    let _ = std::fs::write(&file, serde_json::to_string(&p).unwrap_or_default());
    if !p.avatar_url.is_empty() {
        if let Ok(r) = agent().get(&p.avatar_url).call() {
            let mut bytes = Vec::new();
            if std::io::Read::read_to_end(&mut r.into_reader(), &mut bytes).is_ok() && !bytes.is_empty() { let _ = std::fs::write(avatar_file(username), bytes); }
        }
    }
    Some(p)
}

#[cfg(test)]
mod tests {
    #[test]
    fn rank_line_and_encoding() {
        let p = super::Profile { country: "JP".into(), global_rank: Some(1234567), country_rank: Some(89), ..Default::default() };
        assert_eq!(p.rank_line(), "#1,234,567 · JP #89");
        assert_eq!(super::urlencode("Ryo Yamada"), "Ryo%20Yamada");
    }

    /// `cargo test api_live -- --ignored --nocapture` (needs credentials + network)
    #[test]
    #[ignore]
    fn api_live() {
        let p = super::fetch("peppy").expect("fetch");
        println!("{p:?}");
        assert_eq!(p.id, 2);
    }
}
