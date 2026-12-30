//! Localhost web GUI server: a thin JSON layer over `coach`, `engine` and `storage`.
//!
//! The browser never scores anything. It shows the text, records raw keys with their
//! timestamps, and posts that log here; the server replays it through the same Rust
//! `TypingSession` the TUI uses (owner decision 2). The server also keeps the lesson
//! plan, so the browser cannot change the text it is scored against.
//!
//! Binds to 127.0.0.1 only, so the profile is never exposed to the network.

use crate::analytics;
use crate::coach::{self, LessonRequest};
use crate::engine::priority::{self, FeatureCost, ItemReport};
use crate::layout::{key_info, physical_layout, KeyInfo, LayoutId, PhysicalLayout, Scope, Shortcut, SHORTCUTS};
use crate::model::{Domain, DrillMode, GoalMix, InputMode, LessonPlan, SessionRecord, SoundProfile, ThemeName, UserProfile};
use crate::session::RawInput;
use crate::storage::{self, KeylogEntry, ProfileLock};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::process::Command;
use tiny_http::{Header, Method, Request, Response, Server};

const PORT_START: u16 = 4173;
const PORT_END: u16 = 4183;
/// How many lessons of raw input the word analysis looks at.
const KEYLOG_LESSONS: usize = 200;

/// Assets built into the binary (so `cargo install` gives one self-contained exe).
const ASSETS: &[(&str, &str, &str)] = &[
    ("/", "text/html; charset=utf-8", include_str!("../web/index.html")),
    ("/styles.css", "text/css; charset=utf-8", include_str!("../web/styles.css")),
    ("/js/main.js", "text/javascript; charset=utf-8", include_str!("../web/js/main.js")),
    ("/js/api.js", "text/javascript; charset=utf-8", include_str!("../web/js/api.js")),
    ("/js/typing.js", "text/javascript; charset=utf-8", include_str!("../web/js/typing.js")),
    ("/js/results.js", "text/javascript; charset=utf-8", include_str!("../web/js/results.js")),
    ("/js/insights.js", "text/javascript; charset=utf-8", include_str!("../web/js/insights.js")),
    ("/js/keyboard.js", "text/javascript; charset=utf-8", include_str!("../web/js/keyboard.js")),
    ("/js/settings.js", "text/javascript; charset=utf-8", include_str!("../web/js/settings.js")),
    ("/js/charts.js", "text/javascript; charset=utf-8", include_str!("../web/js/charts.js")),
    ("/js/dom.js", "text/javascript; charset=utf-8", include_str!("../web/js/dom.js")),
    ("/js/sound.js", "text/javascript; charset=utf-8", include_str!("../web/js/sound.js")),
    ("/js/palette.js", "text/javascript; charset=utf-8", include_str!("../web/js/palette.js")),
];

pub struct GuiOptions {
    pub port: Option<u16>,
    pub open_browser: bool,
    /// Serve `web/` from this folder instead of the built-in copies (live editing).
    pub dev_assets: Option<PathBuf>,
    /// Lesson requested on the command line (first lesson only).
    pub initial: LessonRequest,
}

struct WebState {
    dir: PathBuf,
    profile: UserProfile,
    /// Every finished lesson, oldest first (kept in memory so no request re-reads them).
    sessions: Vec<SessionRecord>,
    /// Plans handed out and not yet completed, by id (only the newest few are kept).
    pending: HashMap<String, LessonPlan>,
    pending_order: Vec<String>,
    /// The last completed plan, so "retry" can reuse its exact text.
    last_completed: Option<LessonPlan>,
    initial: Option<LessonRequest>,
    dev_assets: Option<PathBuf>,
    _lock: ProfileLock,
}

/// Runs the server until the process is stopped (Ctrl+C).
pub fn run_gui_server(dir: PathBuf, lock: ProfileLock, options: GuiOptions) -> Result<(), String> {
    let mut profile = storage::load_or_create_profile(&dir)?;
    coach::prepare(&mut profile, Utc::now());
    storage::save_profile(&dir, &profile)?;
    let sessions = storage::load_all_sessions(&dir)?;
    let (server, port) = bind(options.port)?;
    let url = format!("http://127.0.0.1:{}", port);
    let mut state = WebState {
        dir,
        profile,
        sessions,
        pending: HashMap::new(),
        pending_order: Vec::new(),
        last_completed: None,
        initial: Some(options.initial),
        dev_assets: options.dev_assets,
        _lock: lock,
    };
    println!("TypeCoach GUI running at {}  (Ctrl+C to stop)", url);
    if options.open_browser {
        open_in_browser(&url);
    }
    for request in server.incoming_requests() {
        handle(request, &mut state);
    }
    Ok(())
}

/// Binds to localhost only, trying the default port range unless a port was given.
fn bind(port: Option<u16>) -> Result<(Server, u16), String> {
    let ports: Vec<u16> = match port {
        Some(p) => vec![p],
        None => (PORT_START..=PORT_END).collect(),
    };
    let mut last = String::new();
    for p in ports {
        match Server::http(format!("127.0.0.1:{}", p)) {
            Ok(s) => return Ok((s, p)),
            Err(e) => last = format!("127.0.0.1:{}: {}", p, e),
        }
    }
    Err(format!("Could not start the GUI server. Last error: {}", last))
}

fn open_in_browser(url: &str) {
    #[cfg(target_os = "windows")]
    let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = Command::new("xdg-open").arg(url).spawn();
}

// ---------------------------------------------------------------------------
// DTOs (what the browser receives).
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct PackDto {
    index: usize,
    name: String,
    position: usize,
    length: usize,
}

#[derive(Serialize)]
struct StateDto {
    profile_name: String,
    data_dir: String,
    theme: ThemeName,
    input_mode: InputMode,
    layout: LayoutId,
    sound: SoundProfile,
    show_live_stats: bool,
    show_keyboard: bool,
    scope: Scope,
    goal: GoalMix,
    lessons: u32,
    keystrokes: u64,
    practice_secs: f64,
    streak: u32,
    longest_streak: u32,
    best_wpm: std::collections::BTreeMap<String, f64>,
    projected_wpm: f64,
    /// What you really type at (median of the last lessons), and the change.
    summary: analytics::Summary,
    lesson_secs: u32,
    unlocked: Vec<char>,
    newest_key: Option<char>,
    next_key: Option<char>,
    unlock_progress: f64,
    packs: Vec<PackDto>,
}

#[derive(Serialize)]
struct MetaDto {
    layouts: Vec<PhysicalLayout>,
    keys: Vec<KeyInfo>,
    shortcuts: &'static [Shortcut],
    themes: Vec<(ThemeName, &'static str)>,
    scopes: Vec<(Scope, &'static str)>,
}

#[derive(Serialize)]
struct HistoryPoint {
    t: String,
    mode: &'static str,
    net: f64,
    acc: f64,
    secs: f64,
    domain: Option<Domain>,
}

#[derive(Serialize)]
struct AnalyticsDto {
    projected_wpm: f64,
    base_ms: f64,
    correction_ms: f64,
    focus_density: f64,
    keys: Vec<ItemReport>,
    ranking: Vec<ItemReport>,
    features: Vec<FeatureCost>,
    confusions: Vec<(String, f64)>,
    unlock_order: Vec<(char, bool)>,
    history: Vec<HistoryPoint>,
    due: usize,
    summary: analytics::Summary,
    days: Vec<analytics::Day>,
    words: Vec<analytics::TroubleWord>,
}

fn state_dto(s: &WebState) -> StateDto {
    let p = &s.profile;
    let (progress, next) = p.skill.unlock_progress(&p.goal);
    StateDto {
        profile_name: p.profile_name.clone(),
        data_dir: s.dir.display().to_string(),
        theme: p.theme,
        input_mode: p.input_mode,
        layout: p.layout,
        sound: p.sound,
        show_live_stats: p.show_live_stats,
        show_keyboard: p.show_mini_keyboard,
        scope: p.scope,
        goal: p.goal,
        lessons: p.total_lessons,
        keystrokes: p.total_keystrokes,
        practice_secs: p.total_practice_secs,
        streak: p.daily_streak,
        longest_streak: p.longest_streak,
        best_wpm: p.best_wpm.clone(),
        projected_wpm: priority::projected_wpm(&p.skill, &p.goal),
        summary: analytics::summary(&s.sessions),
        lesson_secs: p.lesson_secs,
        unlocked: p.skill.unlocked.iter().copied().collect(),
        newest_key: p.skill.newest_key(),
        next_key: next,
        unlock_progress: progress,
        packs: p
            .custom_packs
            .iter()
            .enumerate()
            .map(|(i, c)| PackDto { index: i, name: c.name.clone(), position: c.position, length: c.text.chars().count() })
            .collect(),
    }
}

fn meta_dto() -> MetaDto {
    MetaDto {
        layouts: LayoutId::ALL.iter().map(|id| physical_layout(*id)).collect(),
        keys: (' '..='~').filter_map(key_info).collect(),
        shortcuts: SHORTCUTS,
        themes: ThemeName::ALL.iter().map(|t| (*t, t.label())).collect(),
        scopes: Scope::ALL.iter().map(|s| (*s, s.label())).collect(),
    }
}

fn analytics_dto(s: &WebState) -> Result<AnalyticsDto, String> {
    let p = &s.profile;
    let now = Utc::now();
    let ranked = priority::rank(&p.skill, &p.goal, now);
    let keys: Vec<ItemReport> = ranked.iter().filter(|r| r.is_key).cloned().collect();
    let ranking: Vec<ItemReport> = ranked
        .iter()
        .filter(|r| r.samples > 0 || r.attempts > 0)
        .take(25)
        .cloned()
        .collect();
    let mut confusions: Vec<(String, f64)> = p.skill.confusions.iter().map(|(k, v)| (k.clone(), *v)).collect();
    confusions.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    confusions.truncate(12);
    let order = crate::engine::skill::unlock_order(&p.goal);
    let mut words = analytics::trouble_words(
        &storage::load_recent_keylog(&s.dir, KEYLOG_LESSONS)?,
        p.skill.correction_cost(),
    )?;
    words.truncate(15);
    let history = s.sessions[s.sessions.len().saturating_sub(300)..]
        .iter()
        .map(|r| HistoryPoint {
            t: r.timestamp.to_rfc3339(),
            mode: r.mode.label(),
            net: r.metrics.net_wpm,
            acc: r.metrics.accuracy_pct,
            secs: r.metrics.duration_secs,
            domain: r.domain,
        })
        .collect();
    Ok(AnalyticsDto {
        projected_wpm: priority::projected_wpm(&p.skill, &p.goal),
        base_ms: p.skill.base().exp(),
        correction_ms: p.skill.correction_cost(),
        focus_density: p.skill.focus_density,
        due: ranked.iter().filter(|r| r.due).count(),
        keys,
        ranking,
        features: priority::feature_costs(&p.skill),
        confusions,
        unlock_order: order.iter().map(|c| (*c, p.skill.unlocked.contains(c))).collect(),
        history,
        summary: analytics::summary(&s.sessions),
        days: analytics::days(&s.sessions),
        words,
    })
}

// ---------------------------------------------------------------------------
// Requests.
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct CompleteBody {
    id: String,
    log: Vec<RawInput>,
}

#[derive(Deserialize, Default)]
struct SettingsBody {
    theme: Option<ThemeName>,
    input_mode: Option<InputMode>,
    layout: Option<LayoutId>,
    sound: Option<SoundProfile>,
    show_live_stats: Option<bool>,
    show_keyboard: Option<bool>,
    scope: Option<Scope>,
    goal: Option<GoalMix>,
    lesson_secs: Option<u32>,
}

#[derive(Deserialize)]
struct RetryBody {
    id: String,
}

#[derive(Deserialize)]
struct PackBody {
    index: usize,
}

fn handle(mut req: Request, s: &mut WebState) {
    let url = req.url().split('?').next().unwrap_or("/").to_string();
    let method = req.method().clone();
    let result: Result<Reply, (u16, String)> = match (&method, url.as_str()) {
        _ if !is_local(&req) => Err((403, "Only the TypeCoach page itself may use this server.".to_string())),
        (Method::Get, "/api/state") => Ok(json(&state_dto(s))),
        (Method::Get, "/api/meta") => Ok(json(&meta_dto())),
        (Method::Get, "/api/analytics") => analytics_dto(s).map(|a| json(&a)).map_err(|e| (500, e)),
        (Method::Get, "/api/export.csv") => storage::export_sessions_csv(&s.sessions, None)
            .map(|csv| Reply { code: 200, ctype: "text/csv; charset=utf-8", body: csv })
            .map_err(|e| (500, e)),
        (Method::Post, "/api/lesson") => body::<LessonRequest>(&mut req).and_then(|r| lesson(s, r)),
        (Method::Post, "/api/retry") => body::<RetryBody>(&mut req).and_then(|b| retry(s, b)),
        (Method::Post, "/api/complete") => body::<CompleteBody>(&mut req).and_then(|b| complete(s, b)),
        (Method::Post, "/api/settings") => body::<SettingsBody>(&mut req).and_then(|b| settings(s, b)),
        (Method::Post, "/api/pack/delete") => body::<PackBody>(&mut req).and_then(|b| {
            if b.index >= s.profile.custom_packs.len() {
                return Err((400, "No such pack.".to_string()));
            }
            s.profile.custom_packs.remove(b.index);
            save(s)?;
            Ok(json(&state_dto(s)))
        }),
        (Method::Get, path) => asset(s, path),
        _ => Err((405, "Method not allowed.".to_string())),
    };
    let reply = result.unwrap_or_else(|(code, msg)| Reply {
        code,
        ctype: "application/json",
        body: serde_json::json!({ "error": msg }).to_string(),
    });
    let header = Header::from_bytes(&b"Content-Type"[..], reply.ctype.as_bytes()).expect("static header");
    let no_cache = Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]).expect("static header");
    let response = Response::from_string(reply.body)
        .with_status_code(reply.code)
        .with_header(header)
        .with_header(no_cache);
    let _ = req.respond(response);
}

/// Listening on 127.0.0.1 keeps other computers out, but not other *websites* open in the
/// same browser: any page can send requests to localhost. Browsers attach the page's
/// address (`Origin`) and the address they think they talk to (`Host`), so both must be
/// this machine.
fn is_local(req: &Request) -> bool {
    let header = |name: &'static str| {
        req.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.as_str().to_string())
    };
    let local = |authority: &str| {
        let host = authority.rsplit_once(':').map_or(authority, |(h, _)| h);
        matches!(host, "127.0.0.1" | "localhost")
    };
    let host_ok = header("Host").is_some_and(|h| local(&h));
    let origin_ok = header("Origin").is_none_or(|o| o.strip_prefix("http://").is_some_and(local));
    host_ok && origin_ok
}

struct Reply {
    code: u16,
    ctype: &'static str,
    body: String,
}

fn json<T: Serialize>(v: &T) -> Reply {
    match serde_json::to_string(v) {
        Ok(body) => Reply { code: 200, ctype: "application/json", body },
        Err(e) => Reply {
            code: 500,
            ctype: "application/json",
            body: serde_json::json!({ "error": format!("Failed to serialize response: {}", e) }).to_string(),
        },
    }
}

fn body<T: for<'de> Deserialize<'de>>(req: &mut Request) -> Result<T, (u16, String)> {
    let mut text = String::new();
    req.as_reader()
        .take(8 * 1024 * 1024)
        .read_to_string(&mut text)
        .map_err(|e| (400, format!("Failed to read request body: {}", e)))?;
    serde_json::from_str(&text).map_err(|e| (400, format!("Invalid request: {}", e)))
}

fn save(s: &WebState) -> Result<(), (u16, String)> {
    storage::save_profile(&s.dir, &s.profile).map_err(|e| (500, e))
}

fn lesson(s: &mut WebState, mut r: LessonRequest) -> Result<Reply, (u16, String)> {
    // The command-line request applies to the first lesson only.
    if let Some(initial) = s.initial.take() {
        if r.mode == DrillMode::Adaptive && r.custom_text.is_none() && r.pack.is_none() {
            r = initial;
        }
    }
    let plan = coach::next_lesson(&mut s.profile, &r, Utc::now(), &mut rand::thread_rng()).map_err(|e| (400, e))?;
    if plan.mode == DrillMode::Custom && plan.pack.is_some() && r.custom_text.is_some() {
        save(s)?; // a new pack was created
    }
    remember(s, plan.clone());
    Ok(json(&plan))
}

fn remember(s: &mut WebState, plan: LessonPlan) {
    s.pending_order.push(plan.id.clone());
    s.pending.insert(plan.id.clone(), plan);
    while s.pending_order.len() > 8 {
        let old = s.pending_order.remove(0);
        s.pending.remove(&old);
    }
}

/// The same text again under a new id (a pending plan, or the one just completed).
fn retry(s: &mut WebState, b: RetryBody) -> Result<Reply, (u16, String)> {
    let source = s
        .pending
        .get(&b.id)
        .cloned()
        .or_else(|| s.last_completed.clone().filter(|p| p.id == b.id))
        .ok_or_else(|| (409, "That lesson is no longer available to retry.".to_string()))?;
    let mut plan = source;
    plan.id = format!("{}-r{}", b.id.split("-r").next().unwrap_or(&b.id), Utc::now().timestamp_millis() % 100_000);
    // Re-typing a pack passage must not advance the pack twice.
    plan.pack = None;
    plan.repeat = true;
    remember(s, plan.clone());
    Ok(json(&plan))
}

#[derive(Serialize)]
struct CompleteReply<'a> {
    outcome: &'a coach::LessonOutcome,
    /// Your recent speed and accuracy before this lesson.
    before: analytics::Summary,
    state: StateDto,
}

fn complete(s: &mut WebState, b: CompleteBody) -> Result<Reply, (u16, String)> {
    let plan = s.pending.get(&b.id).cloned().ok_or_else(|| {
        (409, "This lesson is no longer active (the server restarted or it was already saved). Start a new one.".to_string())
    })?;
    // Score on a copy so a failure leaves the profile untouched.
    let mut profile = s.profile.clone();
    let outcome = coach::complete_lesson(&mut profile, &plan, &b.log, Utc::now()).map_err(|e| (400, e))?;
    storage::save_profile(&s.dir, &profile).map_err(|e| (500, e))?;
    s.profile = profile;
    s.pending.remove(&b.id);
    s.last_completed = Some(plan.clone());
    storage::append_session_record(&s.dir, &outcome.record).map_err(|e| (500, e))?;
    // What you compare a result with is your level *before* it.
    let before = analytics::summary(&s.sessions);
    s.sessions.push(outcome.record.clone());
    storage::append_keylog(
        &s.dir,
        &KeylogEntry {
            id: plan.id.clone(),
            prompt: plan.prompt.clone(),
            strict: plan.input_mode == InputMode::Strict,
            time_limit_secs: plan.time_limit_secs,
            log: b.log,
        },
    )
    .map_err(|e| (500, e))?;
    Ok(json(&CompleteReply { outcome: &outcome, before, state: state_dto(s) }))
}

fn settings(s: &mut WebState, b: SettingsBody) -> Result<Reply, (u16, String)> {
    let p = &mut s.profile;
    if let Some(g) = b.goal {
        p.goal = g.normalized().map_err(|e| (400, e))?;
    }
    if let Some(secs) = b.lesson_secs {
        if !(15..=180).contains(&secs) {
            return Err((400, "Lesson length must be between 15 and 180 seconds.".to_string()));
        }
        p.lesson_secs = secs;
    }
    if let Some(v) = b.theme {
        p.theme = v;
    }
    if let Some(v) = b.input_mode {
        p.input_mode = v;
    }
    if let Some(v) = b.layout {
        p.layout = v;
    }
    if let Some(v) = b.sound {
        p.sound = v;
    }
    if let Some(v) = b.show_live_stats {
        p.show_live_stats = v;
    }
    if let Some(v) = b.show_keyboard {
        p.show_mini_keyboard = v;
    }
    if let Some(v) = b.scope {
        p.scope = v;
    }
    save(s)?;
    Ok(json(&state_dto(s)))
}

fn asset(s: &WebState, path: &str) -> Result<Reply, (u16, String)> {
    let path = if path == "/index.html" { "/" } else { path };
    let Some((_, ctype, body)) = ASSETS.iter().find(|(p, _, _)| *p == path) else {
        return Err((404, format!("Not found: {}", path)));
    };
    let body = match &s.dev_assets {
        Some(dir) => {
            let rel = if path == "/" { "index.html" } else { path.trim_start_matches('/') };
            let file = dir.join(rel);
            std::fs::read_to_string(&file).map_err(|e| (500, format!("dev asset '{}': {}", file.display(), e)))?
        }
        None => body.to_string(),
    };
    // Put your theme into the page itself. If the script set it after asking for the state,
    // every start would flash the default theme first.
    let body = if path == "/" {
        // Serialized as the variant name ("NordFrost"), which is what styles.css matches.
        let theme = serde_json::to_value(s.profile.theme).map_err(|e| (500, format!("theme: {}", e)))?;
        let theme = theme.as_str().ok_or_else(|| (500, "theme is not a name".to_string()))?;
        body.replacen("data-theme=\"SerikaDark\"", &format!("data-theme=\"{}\"", theme), 1)
    } else {
        body
    };
    Ok(Reply { code: 200, ctype, body })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpStream;

    fn call(port: u16, method: &str, path: &str, body: &str) -> (u16, String) {
        call_from(port, method, path, body, "http://localhost")
    }

    fn call_from(port: u16, method: &str, path: &str, body: &str, origin: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            stream,
            "{} {} HTTP/1.1\r\nHost: localhost\r\nOrigin: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            method,
            path,
            origin,
            body.len(),
            body
        )
        .unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        let code: u16 = resp[9..12].parse().unwrap();
        let body = resp.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
        (code, body)
    }

    #[test]
    fn gui_api_lesson_roundtrip() {
        let dir = std::env::temp_dir().join(format!("typecoach_web_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let lock = storage::acquire_lock(&dir).unwrap();
        let server = Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        let mut state = WebState {
            dir: dir.clone(),
            profile: UserProfile { theme: ThemeName::NordFrost, ..storage::new_profile() },
            sessions: Vec::new(),
            pending: HashMap::new(),
            pending_order: Vec::new(),
            last_completed: None,
            initial: None,
            dev_assets: None,
            _lock: lock,
        };
        let worker = std::thread::spawn(move || {
            for _ in 0..9 {
                let req = server.recv().unwrap();
                handle(req, &mut state);
            }
        });
        // The page arrives with the saved theme already in it (set below to one that is not the default).
        let (code, page) = call(port, "GET", "/", "");
        assert!(code == 200 && page.contains("data-theme=\"NordFrost\""), "{code}");
        assert_eq!(call(port, "GET", "/js/main.js", "").0, 200);
        assert_eq!(call(port, "GET", "/api/meta", "").0, 200);
        let (code, plan) = call(port, "POST", "/api/lesson", "{\"mode\":\"Adaptive\"}");
        assert_eq!(code, 200, "{plan}");
        let plan: serde_json::Value = serde_json::from_str(&plan).unwrap();
        let prompt = plan["prompt"].as_str().unwrap();
        let log: Vec<(f64, String)> = prompt.chars().enumerate().map(|(i, c)| (i as f64 * 180.0, c.to_string())).collect();
        let body = serde_json::json!({ "id": plan["id"], "log": log }).to_string();
        let (code, out) = call(port, "POST", "/api/complete", &body);
        assert_eq!(code, 200, "{out}");
        assert!(out.contains("\"net_wpm\""));
        // Completing the same lesson twice is refused.
        assert_eq!(call(port, "POST", "/api/complete", &body).0, 409);
        assert_eq!(call(port, "GET", "/api/analytics", "").0, 200);
        // Another website in the same browser is refused.
        assert_eq!(call_from(port, "POST", "/api/settings", "{}", "https://evil.example").0, 403);
        let (code, state) = call(port, "POST", "/api/settings", "{\"lesson_secs\":90}");
        assert!(code == 200 && state.contains("\"lesson_secs\":90"), "{state}");
        worker.join().unwrap();
        assert_eq!(storage::load_all_sessions(&dir).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
