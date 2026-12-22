//! The coach: the single service both front ends (web GUI and TUI) call.
//!
//! - `next_lesson` decides what to type now and why.
//! - `complete_lesson` scores a finished lesson by *replaying its raw input log*
//!   through `TypingSession`, updates the skill model, and builds everything the
//!   result screen shows.
//!
//! The coach does no file I/O. Callers persist the returned profile changes, session
//! record and input log through `storage`, which keeps this module easy to test.

use crate::engine::priority::{self, ItemReport};
use crate::engine::skill::{bigram_key, LessonUpdate};
use crate::engine::{biomech, migrate};
use crate::layout::{is_typeable, unlock_key, Scope};
use crate::metrics::{self, ChartSeries};
use crate::model::{
    CustomPack, Domain, DrillMode, FocusItem, FocusKind, GoalMix, InputMode, LessonMetrics, LessonPlan,
    SessionRecord, UserProfile, PROFILE_VERSION,
};
use crate::session::{AlignOp, RawInput, TypingSession, WordResult, MAX_VALID_IKI_MS};
use crate::text::corpus::goal_freq;
use crate::text::generator::{self, GenRequest};
use chrono::{DateTime, Local, Utc};
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Custom texts longer than this become a saved pack served passage by passage.
const PACK_THRESHOLD: usize = 400;
const PASSAGE_CHARS: usize = 320;

/// What the front end asks for.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LessonRequest {
    #[serde(default)]
    pub mode: DrillMode,
    /// Overrides the saved scope for this lesson.
    #[serde(default)]
    pub scope: Option<Scope>,
    /// Items for a micro-drill (`DrillMode::Drill`).
    #[serde(default)]
    pub focus: Vec<String>,
    /// Pasted text for `DrillMode::Custom`.
    #[serde(default)]
    pub custom_text: Option<String>,
    /// Saved pack index for `DrillMode::Custom`.
    #[serde(default)]
    pub pack: Option<usize>,
}

/// Prepares the profile for v2 use: v1 warm start and starter keys. Idempotent.
pub fn prepare(profile: &mut UserProfile, now: DateTime<Utc>) {
    migrate::migrate_v1(profile, now);
    profile.version = PROFILE_VERSION;
    let goal = profile.goal;
    profile.skill.ensure_started(&goal, now);
}

/// Decides the next lesson.
pub fn next_lesson<R: Rng>(
    profile: &mut UserProfile,
    req: &LessonRequest,
    now: DateTime<Utc>,
    rng: &mut R,
) -> Result<LessonPlan, String> {
    prepare(profile, now);
    let scope = req.scope.unwrap_or(profile.scope);
    let goal = profile.goal;
    let mode = if req.mode == DrillMode::Sniper { DrillMode::Adaptive } else { req.mode };
    let mut plan = LessonPlan {
        id: format!("{}-{:04x}", now.timestamp_millis(), rng.gen::<u16>()),
        mode,
        scope,
        prompt: String::new(),
        focus: Vec::new(),
        intent: String::new(),
        time_limit_secs: mode.duration_secs(),
        new_key: None,
        input_mode: profile.input_mode,
        pack: None,
        replaced: Vec::new(),
        domain: None,
        breaks: Vec::new(),
        repeat: false,
    };

    if let Some(secs) = mode.duration_secs() {
        // Enough text for 240 WPM, so the text never runs out.
        let text = generator::benchmark(secs as usize * 20, &profile.recent_sentences, rng);
        plan.prompt = text.text;
        plan.breaks = text.breaks;
        plan.domain = Some(Domain::Prose);
        plan.intent = format!("{} seconds of ordinary sentences, not aimed at anything, so scores compare over time.", secs);
        return Ok(plan);
    }
    if mode == DrillMode::Custom {
        return custom_lesson(profile, req, plan);
    }

    profile.skill.ensure_scope_open(scope, &goal, now);
    let everything: BTreeSet<char> = (' '..='~').filter(|c| is_typeable(*c)).collect();
    let single_domain = match mode {
        DrillMode::Prose => Some(Domain::Prose),
        DrillMode::Code => Some(Domain::Code),
        DrillMode::Finance => Some(Domain::Finance),
        _ => None,
    };
    let mut allowed = match mode {
        // You asked for real code or finance text, so every key is fair game.
        DrillMode::Code | DrillMode::Finance => everything,
        _ => profile.skill.allowed_chars(),
    };
    if scope != Scope::All && mode == DrillMode::Adaptive {
        // "Letters" really means only letters. The other groups keep whole sentences (a
        // row of bare numbers is not real text) and only narrow what is targeted.
        if scope == Scope::Letters || !profile.skill.alphabet_complete() {
            allowed.retain(|c| *c == ' ' || c.is_ascii_alphabetic() || scope.contains(*c));
        }
    }

    let domain = match single_domain {
        Some(d) => d,
        None if mode == DrillMode::Drill || !profile.skill.alphabet_complete() => Domain::Prose,
        None => match scope {
            // The kind of text where that key group is most common.
            Scope::Numbers => Domain::Finance,
            Scope::Symbols => Domain::Code,
            Scope::Letters | Scope::Punctuation => Domain::Prose,
            Scope::All => next_domain(profile, &goal),
        },
    };

    // What matters depends on the text: `;` is worth practising for code, not for prose.
    // Drills keep the full goal mix, because their items come from any lesson.
    let lesson_goal = if mode == DrillMode::Drill { goal } else { GoalMix::only(domain) };
    let ranked = priority::rank(&profile.skill, &lesson_goal, now);
    let mut focus = if mode == DrillMode::Drill {
        drill_focus(&req.focus, &allowed, &ranked)?
    } else {
        choose_focus(profile, &ranked, &allowed, scope, single_domain.is_some())
    };
    let strength = match (mode, req.mode) {
        (_, DrillMode::Sniper) | (DrillMode::Drill, _) => 1.0,
        _ => profile.skill.focus_density,
    };
    let wpm = current_wpm(profile).clamp(15.0, 150.0);
    let secs = if mode == DrillMode::Drill { 20.0 } else { f64::from(profile.lesson_secs) };
    let target_chars = (wpm * 5.0 * secs / 60.0).round() as usize;
    let target_chars = if mode == DrillMode::Drill { target_chars.clamp(50, 160) } else { target_chars.clamp(90, 1000) };

    let items = focus_weights(&focus);
    let request = GenRequest {
        allowed: &allowed,
        focus: &items,
        strength,
        domain,
        target_chars,
        recent: &profile.recent_sentences,
    };
    let text = if mode == DrillMode::Drill { generator::drill(&request, rng) } else { generator::generate(&request, rng) };
    if text.text.is_empty() {
        return Err("Could not build a lesson from the unlocked keys. This is a bug; please report it.".to_string());
    }

    // Report what the text really contains, and never claim an item that is not in it.
    let usual = goal_freq(&lesson_goal);
    let len = text.text.chars().count() as f64;
    for f in &mut focus {
        let hits = generator::count_item(&text.text, &f.item);
        let mut cs = f.item.chars();
        let share = match (cs.next(), cs.next()) {
            (Some(c), None) => usual.chars.get(&c),
            _ => usual.bigrams.get(&f.item),
        };
        f.hits = hits as u32;
        f.lift = share.map_or(0.0, |s| hits / (s * len));
        // With little evidence the cost is an assumption that steers the choice above, not
        // something we measured. Report 0, so the GUI does not call a key "your slowest"
        // before you have typed it.
        if ranked.iter().any(|r| r.item == f.item && r.attempts < 10) {
            f.wpm_cost = 0.0;
        }
    }
    // You chose what to drill, so a drill keeps everything it contains (whole words have no
    // lift at all). Beginners' text is limited to a few keys, where lift means little.
    let judge_lift = mode != DrillMode::Drill && profile.skill.alphabet_complete();
    focus.retain(|f| f.hits > 0 && (!judge_lift || f.lift >= 1.1 || f.kind == FocusKind::New));

    if mode != DrillMode::Drill {
        profile.recent_sentences.extend(&text.used);
        let extra = profile.recent_sentences.len().saturating_sub(generator::RECENT_LIMIT);
        profile.recent_sentences.drain(..extra);
        profile.recent_focus.push(focus.iter().map(|f| f.item.clone()).collect());
        let extra = profile.recent_focus.len().saturating_sub(FOCUS_MEMORY);
        profile.recent_focus.drain(..extra);
    }
    plan.new_key = focus.iter().find(|f| f.kind == FocusKind::New).and_then(|f| f.item.chars().next());
    plan.intent = intent_sentence(mode, &focus);
    plan.focus = focus;
    plan.prompt = text.text;
    plan.breaks = text.breaks;
    // A drill mixes phrases from everywhere.
    plan.domain = (mode != DrillMode::Drill).then_some(domain);
    Ok(plan)
}

/// How many lessons back the coach looks when rotating focus items.
const FOCUS_MEMORY: usize = 4;
/// Focus items per lesson. Few, because sentences can only lean towards so many at once.
const FOCUS_ITEMS: usize = 4;

/// Picks the kind of text for an adaptive lesson. Every domain earns its share of the
/// goal mix each lesson, and the one with the largest balance goes next and pays 1. So a
/// 50/30/20 mix gives exactly 5, 3 and 2 lessons out of 10, evenly spread.
fn next_domain(profile: &mut UserProfile, goal: &GoalMix) -> Domain {
    let mut best = Domain::Prose;
    for d in Domain::ALL {
        let share = goal.share(d);
        let credit = &mut profile.domain_credit[d.index()];
        // A domain taken out of the mix must not use up an old balance.
        *credit = if share > 0.0 { *credit + share } else { f64::NEG_INFINITY };
    }
    for d in Domain::ALL {
        if profile.domain_credit[d.index()] > profile.domain_credit[best.index()] {
            best = d;
        }
    }
    for c in &mut profile.domain_credit {
        // JSON has no infinity: store "not in the mix" as an empty balance.
        if !c.is_finite() {
            *c = 0.0;
        }
    }
    profile.domain_credit[best.index()] -= 1.0;
    best
}

/// Importance of each focus item when sentences are scored, proportional to its WPM cost
/// (practice time follows the payoff). A new key always gets at least a quarter so it
/// is seen often enough to be measured; a small floor keeps cheap items in play.
fn focus_weights(focus: &[FocusItem]) -> Vec<(String, f64)> {
    let others: f64 = focus.iter().filter(|f| f.kind != FocusKind::New).map(|f| f.wpm_cost.max(0.0) + 0.05).sum();
    focus
        .iter()
        .map(|f| {
            let w = match f.kind {
                FocusKind::New => (others / 3.0).max(0.1),
                FocusKind::Recent => 1.0,
                _ => f.wpm_cost.max(0.0) + 0.05,
            };
            (f.item.clone(), w)
        })
        .collect()
}

/// Rough current speed, from the skill model.
fn current_wpm(profile: &UserProfile) -> f64 {
    let p = priority::projected_wpm(&profile.skill, &profile.goal);
    if p.is_finite() && p > 0.0 {
        p
    } else {
        40.0
    }
}

/// New key first, then one due review, then the biggest bottlenecks.
///
/// Two rules keep lessons varied. An item loses a third of its priority for each of the
/// last few lessons it appeared in, so the same four symbols cannot hold every lesson.
/// And overlapping items (`d`, `de`, `e`) are not picked together, because text rich in
/// one is already rich in the others.
fn choose_focus(
    profile: &UserProfile,
    ranked: &[ItemReport],
    allowed: &BTreeSet<char>,
    scope: Scope,
    any_key: bool,
) -> Vec<FocusItem> {
    let targetable = |c: char| c == ' ' || any_key || profile.skill.unlocked.contains(&unlock_key(c));
    // Any sentence already practises `t` or `e` dozens of times, and no choice of text can
    // change that much. Their slow *transitions* are what sentences can be chosen for.
    let too_common = |r: &ItemReport| r.is_key && r.freq > 0.03 && profile.skill.alphabet_complete();
    let fits = |r: &ItemReport| {
        !r.item.trim().is_empty()
            && !too_common(r)
            && r.item.chars().all(|c| allowed.contains(&c) && targetable(c))
            && (scope == Scope::All || r.item.chars().any(|c| scope.contains(c)))
    };
    let mut out: Vec<FocusItem> = Vec::new();
    let push = |item: &str, kind: FocusKind, cost: f64, out: &mut Vec<FocusItem>| {
        let overlaps = |a: &str| a.contains(item.trim()) || item.contains(a.trim());
        if !out.iter().any(|f| overlaps(&f.item)) {
            out.push(FocusItem { item: item.to_string(), kind, wpm_cost: cost, hits: 0, lift: 0.0 });
        }
    };
    if let Some(k) = profile.skill.newest_key() {
        let attempts = profile.skill.keys.get(&k).map_or(0, |s| s.attempts);
        if attempts < 60 && allowed.contains(&k) && (scope == Scope::All || scope.contains(k)) {
            let item = k.to_string();
            // Not in the ranking = never used by this kind of text, so nothing to target.
            if let Some(r) = ranked.iter().find(|r| r.item == item) {
                push(&item, FocusKind::New, r.wpm_cost, &mut out);
            }
        }
    }
    let rested = |r: &ItemReport| {
        let recent = profile.recent_focus.iter().filter(|f| f.contains(&r.item)).count();
        r.priority * 0.65f64.powi(recent as i32)
    };
    let mut order: Vec<(&ItemReport, f64)> = ranked.iter().filter(|r| fits(r)).map(|r| (r, rested(r))).collect();
    order.sort_by(|a, b| b.1.total_cmp(&a.1));
    if let Some((r, _)) = order.iter().find(|(r, _)| r.due) {
        push(&r.item, FocusKind::Review, r.wpm_cost, &mut out);
    }
    for (r, p) in &order {
        if out.len() >= FOCUS_ITEMS || *p <= 0.0 {
            break;
        }
        push(&r.item, FocusKind::Bottleneck, r.wpm_cost, &mut out);
    }
    out
}

fn drill_focus(items: &[String], allowed: &BTreeSet<char>, ranked: &[ItemReport]) -> Result<Vec<FocusItem>, String> {
    let mut out = Vec::new();
    for item in items {
        if !item.chars().all(|c| c == ' ' || allowed.contains(&c)) || !generator::is_drillable(item) {
            continue;
        }
        let cost = ranked.iter().find(|r| &r.item == item).map(|r| r.wpm_cost).unwrap_or(0.0);
        out.push(FocusItem { item: item.clone(), kind: FocusKind::Recent, wpm_cost: cost, hits: 0, lift: 0.0 });
    }
    if out.is_empty() {
        return Err("A drill needs at least one practisable item (a key, a two-key transition or a word from the lessons).".to_string());
    }
    Ok(out)
}

/// Human label for a focus item: `th`, `start of word: t`, `e then space`.
pub fn item_label(item: &str) -> String {
    let cs: Vec<char> = item.chars().collect();
    match cs.as_slice() {
        [' ', c] => format!("word start {}", c),
        [c, ' '] => format!("{} then space", c),
        _ => item.to_string(),
    }
}

fn intent_sentence(mode: DrillMode, focus: &[FocusItem]) -> String {
    let names = |kind: FocusKind| -> Vec<String> {
        focus.iter().filter(|f| f.kind == kind).map(|f| item_label(&f.item)).collect()
    };
    let mut parts: Vec<String> = Vec::new();
    for (label, kind) in [
        ("new key", FocusKind::New),
        ("review", FocusKind::Review),
        ("slowest", FocusKind::Bottleneck),
        ("drilling", FocusKind::Recent),
    ] {
        let n = names(kind);
        if !n.is_empty() {
            parts.push(format!("{} {}", label, n.join(", ")));
        }
    }
    if parts.is_empty() {
        return "Natural text to gather evidence on your keys.".to_string();
    }
    let what = if mode == DrillMode::Drill { "Phrases" } else { "Sentences" };
    format!("{} chosen because they are rich in: {}.", what, parts.join("; "))
}

fn custom_lesson(profile: &mut UserProfile, req: &LessonRequest, mut plan: LessonPlan) -> Result<LessonPlan, String> {
    if let Some(idx) = req.pack {
        let pack = profile
            .custom_packs
            .get(idx)
            .ok_or_else(|| format!("Custom pack #{} does not exist.", idx))?;
        let (passage, next) = generator::next_passage(&pack.text, pack.position, PASSAGE_CHARS);
        let total = pack.text.chars().count().max(1);
        plan.intent = format!("{}: passage at {:.0}% of the text.", pack.name, pack.position as f64 / total as f64 * 100.0);
        plan.prompt = passage;
        plan.pack = Some((idx, next));
        return Ok(plan);
    }
    let raw = req.custom_text.as_deref().ok_or("Custom mode needs text or a saved pack.")?;
    let clean = generator::clean_custom_text(raw)?;
    plan.replaced = clean.replaced.clone();
    if clean.text.chars().count() > PACK_THRESHOLD {
        let name: String = clean.text.split(' ').take(4).collect::<Vec<_>>().join(" ");
        profile.custom_packs.push(CustomPack { name: name.clone(), text: clean.text, position: 0 });
        let idx = profile.custom_packs.len() - 1;
        let (passage, next) = generator::next_passage(&profile.custom_packs[idx].text, 0, PASSAGE_CHARS);
        plan.intent = format!("Saved \"{}\" as a pack; this is passage 1.", name);
        plan.prompt = passage;
        plan.pack = Some((idx, next));
    } else {
        plan.intent = "Your own text.".to_string();
        plan.prompt = clean.text;
    }
    Ok(plan)
}

// ---------------------------------------------------------------------------
// Completing a lesson.
// ---------------------------------------------------------------------------

/// Error counts by type (from the committed-word alignment).
#[derive(Debug, Clone, Default, Serialize)]
pub struct ErrorBreakdown {
    pub substitutions: u32,
    pub omissions: u32,
    pub insertions: u32,
    pub transpositions: u32,
    /// Typos you fixed with Backspace before moving on.
    pub corrected: u32,
}

/// A transition or key measured in this lesson alone.
#[derive(Debug, Clone, Serialize)]
pub struct LessonItem {
    pub item: String,
    pub label: String,
    pub ms: f64,
    /// Percent slower than par for you (0 = exactly par).
    pub pct_slower: f64,
    pub count: u32,
}

/// One word of the lesson with its hesitation (for the hesitation strip).
#[derive(Debug, Clone, Serialize)]
pub struct WordHeat {
    pub target: String,
    pub typed: String,
    /// Mean residual of clean keystrokes in the word (0 = par, 0.5 = ~65% slower).
    pub heat: f64,
    pub correct: bool,
}

/// What one lesson showed (the "autopsy").
#[derive(Debug, Clone, Serialize, Default)]
pub struct Autopsy {
    pub errors: ErrorBreakdown,
    pub slowest: Vec<LessonItem>,
    pub missed: Vec<LessonItem>,
    pub confusions: Vec<(String, u32)>,
    pub words: Vec<WordHeat>,
    /// Items for the one-click micro-drill.
    pub drill: Vec<String>,
}

/// Everything the result screen needs.
#[derive(Debug, Clone, Serialize)]
pub struct LessonOutcome {
    pub id: String,
    pub mode: DrillMode,
    pub metrics: LessonMetrics,
    pub chart: ChartSeries,
    pub autopsy: Autopsy,
    pub update: LessonUpdate,
    pub projected_before: f64,
    pub projected_after: f64,
    pub unlock_progress: f64,
    pub next_key: Option<char>,
    pub personal_best: bool,
    pub previous_best: Option<f64>,
    pub top_costs: Vec<ItemReport>,
    pub replay_ms: f64,
    #[serde(skip)]
    pub record: SessionRecord,
}

/// Scores a finished lesson by replaying its raw input log, then updates the profile.
pub fn complete_lesson(
    profile: &mut UserProfile,
    plan: &LessonPlan,
    log: &[RawInput],
    now: DateTime<Utc>,
) -> Result<LessonOutcome, String> {
    let started = std::time::Instant::now();
    prepare(profile, now);
    let events = log.iter().map(RawInput::to_event).collect::<Result<Vec<_>, _>>()?;
    let strict = plan.input_mode == InputMode::Strict;
    let mut session = TypingSession::replay(&plan.prompt, strict, plan.time_limit_secs, &events)?;
    if plan.time_limit_secs.is_some() {
        session.finish_now();
    } else if !session.is_finished() {
        return Err("The input log ends before the lesson text does; nothing was saved.".to_string());
    }
    if session.keystrokes().is_empty() {
        return Err("The lesson has no keystrokes; nothing was saved.".to_string());
    }

    let m = metrics::compute(&session);
    let chart = metrics::chart_series(&session);
    let goal = profile.goal;
    let projected_before = priority::projected_wpm(&profile.skill, &goal);
    // How far off was the model for exactly this text? Drills are too short to tell.
    if plan.mode != DrillMode::Drill {
        let typed: Vec<&str> = session.word_results().iter().map(|w| w.target.as_str()).collect();
        let predicted = priority::predicted_ms(&profile.skill, &typed.join(" "));
        // Leave out the part of each long pause that is "looking away", not typing.
        let away: f64 = session
            .keystrokes()
            .iter()
            .filter_map(|k| k.iki_ms)
            .map(|iki| (iki - MAX_VALID_IKI_MS).max(0.0))
            .sum();
        profile.skill.observe_total_time(predicted, session.elapsed_ms() - away);
    }
    let update = profile.skill.observe_lesson(&session, &goal, plan.mode.steers_controller(), now);
    let projected_after = priority::projected_wpm(&profile.skill, &goal);
    let (unlock_progress, next_key) = profile.skill.unlock_progress(&goal);
    let autopsy = autopsy(&session, profile.skill.base());

    // Totals and streak.
    profile.total_lessons += 1;
    profile.total_keystrokes += session.keystrokes().len() as u64;
    profile.total_practice_secs += m.duration_secs;
    profile.last_session_at = Some(now);
    update_streak(profile, now);
    if let Some((idx, next)) = plan.pack {
        if let Some(p) = profile.custom_packs.get_mut(idx) {
            p.position = if next >= p.text.chars().count() { 0 } else { next };
        }
    }

    // Personal best per mode. Custom text and drills are not comparable, and typing the
    // same text again is easier, so none of those count.
    let pb_key = plan.mode.label().to_string();
    let previous_best = profile.best_wpm.get(&pb_key).copied();
    let personal_best = !matches!(plan.mode, DrillMode::Custom | DrillMode::Drill)
        && !plan.repeat
        && m.accuracy_pct >= 90.0
        && previous_best.map_or(true, |b| m.net_wpm > b);
    if personal_best {
        profile.best_wpm.insert(pb_key, m.net_wpm);
    }

    let record = SessionRecord {
        timestamp: now,
        track: None,
        focus_keys: plan.focus.iter().filter_map(|f| {
            let mut cs = f.item.chars();
            match (cs.next(), cs.next()) {
                (Some(c), None) => Some(c),
                _ => None,
            }
        }).collect(),
        prompt: plan.prompt.clone(),
        metrics: m.clone(),
        adjustment: None,
        track_mastery_after: None,
        overall_mastery_after: None,
        mode: plan.mode,
        v: 2,
        id: plan.id.clone(),
        focus: plan.focus.iter().map(|f| f.item.clone()).collect(),
        scope: plan.scope,
        projected_wpm: Some(projected_after),
        unlocked: update.unlocked,
        domain: plan.domain,
    };
    let top_costs = priority::rank(&profile.skill, &goal, now)
        .into_iter()
        .filter(|r| r.samples > 0 || r.attempts > 0)
        .take(5)
        .collect();

    Ok(LessonOutcome {
        id: plan.id.clone(),
        mode: plan.mode,
        metrics: m,
        chart,
        autopsy,
        update,
        projected_before,
        projected_after,
        unlock_progress,
        next_key,
        personal_best,
        previous_best,
        top_costs,
        replay_ms: started.elapsed().as_secs_f64() * 1000.0,
        record,
    })
}

fn update_streak(profile: &mut UserProfile, now: DateTime<Utc>) {
    let today = now.with_timezone(&Local).date_naive();
    let today_s = today.format("%Y-%m-%d").to_string();
    match profile.last_practice_day.as_deref() {
        Some(d) if d == today_s => {}
        Some(d) => {
            let yesterday = (today - chrono::Duration::days(1)).format("%Y-%m-%d").to_string();
            profile.daily_streak = if d == yesterday { profile.daily_streak + 1 } else { 1 };
        }
        None => profile.daily_streak = 1,
    }
    profile.daily_streak = profile.daily_streak.max(1);
    profile.longest_streak = profile.longest_streak.max(profile.daily_streak);
    profile.last_practice_day = Some(today_s);
}

/// Builds the single-lesson analysis.
pub fn autopsy(session: &TypingSession, base: f64) -> Autopsy {
    let ks = session.keystrokes();
    let mut errors = ErrorBreakdown::default();
    let mut confusions: HashMap<String, u32> = HashMap::new();
    let results: Vec<&WordResult> = session.word_results();
    for w in &results {
        for op in &w.ops {
            match op {
                AlignOp::Substitute(e, t) => {
                    errors.substitutions += 1;
                    *confusions.entry(format!("{}>{}", e, t)).or_insert(0) += 1;
                }
                AlignOp::Omit(_) => errors.omissions += 1,
                AlignOp::Insert(_) => errors.insertions += 1,
                AlignOp::Transpose(..) => errors.transpositions += 1,
                AlignOp::Match(_) => {}
            }
        }
    }
    errors.corrected = ks.iter().filter(|k| k.primary_error && k.corrected).count() as u32;

    // Per-transition timing in this lesson.
    let mut trans: BTreeMap<String, (f64, f64, u32)> = BTreeMap::new(); // sum resid, sum ms, n
    let mut word_heat: BTreeMap<usize, (f64, u32)> = BTreeMap::new();
    for k in ks.iter().filter(|k| k.is_clean_timing()) {
        let (Some(c), Some(p), Some(iki)) = (k.expected, k.prev, k.iki_ms) else { continue };
        let r = iki.max(15.0).ln() - biomech::effect(Some(p), c) - base;
        let e = trans.entry(bigram_key(p, c)).or_insert((0.0, 0.0, 0));
        e.0 += r;
        e.1 += iki;
        e.2 += 1;
        let h = word_heat.entry(k.word).or_insert((0.0, 0));
        h.0 += r;
        h.1 += 1;
    }
    let mut slowest: Vec<LessonItem> = trans
        .iter()
        .filter(|(_, (_, _, n))| *n >= 2)
        .map(|(item, (r, ms, n))| LessonItem {
            item: item.clone(),
            label: item_label(item),
            ms: ms / f64::from(*n),
            pct_slower: ((r / f64::from(*n)).exp() - 1.0) * 100.0,
            count: *n,
        })
        .filter(|i| i.pct_slower > 15.0)
        .collect();
    slowest.sort_by(|a, b| b.pct_slower.partial_cmp(&a.pct_slower).unwrap_or(std::cmp::Ordering::Equal));
    slowest.truncate(5);

    // Keys missed (primary errors) in this lesson.
    let mut miss: BTreeMap<char, u32> = BTreeMap::new();
    for k in ks.iter().filter(|k| k.primary_error) {
        if let Some(c) = k.expected {
            if c != ' ' {
                *miss.entry(c).or_insert(0) += 1;
            }
        }
    }
    let mut missed: Vec<LessonItem> = miss
        .into_iter()
        .map(|(c, n)| LessonItem { item: c.to_string(), label: c.to_string(), ms: 0.0, pct_slower: 0.0, count: n })
        .collect();
    missed.sort_by(|a, b| b.count.cmp(&a.count));
    missed.truncate(5);

    let words: Vec<WordHeat> = results
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let (sum, n) = word_heat.get(&i).copied().unwrap_or((0.0, 0));
            WordHeat {
                target: w.target.clone(),
                typed: w.typed.clone(),
                heat: if n > 0 { sum / f64::from(n) } else { 0.0 },
                correct: w.is_correct(),
            }
        })
        .collect();

    let mut confusions: Vec<(String, u32)> = confusions.into_iter().collect();
    confusions.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    confusions.truncate(5);

    // Micro-drill: the worst misses first, then the slowest transitions.
    let worst = missed.iter().take(2).chain(slowest.iter().filter(|s| s.pct_slower > 25.0));
    let mut drill: Vec<String> = Vec::new();
    for s in worst.filter(|s| generator::is_drillable(&s.item)) {
        if drill.len() < 4 && !drill.contains(&s.item) {
            drill.push(s.item.clone());
        }
    }

    Autopsy { errors, slowest, missed, confusions, words, drill }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::SeedableRng;

    fn fresh_profile() -> UserProfile {
        serde_json::from_str(r#"{"version":2}"#).unwrap()
    }

    /// Types the plan's prompt perfectly at a steady pace.
    fn perfect_log(prompt: &str, ms: f64) -> Vec<RawInput> {
        prompt.chars().enumerate().map(|(i, c)| RawInput(1000.0 + i as f64 * ms, c.to_string())).collect()
    }

    #[test]
    fn adaptive_lesson_roundtrip_updates_profile() {
        let mut rng = StdRng::seed_from_u64(42);
        let mut p = fresh_profile();
        let now = Utc::now();
        let plan = next_lesson(&mut p, &LessonRequest::default(), now, &mut rng).unwrap();
        assert!(!plan.prompt.is_empty());
        let allowed = p.skill.allowed_chars();
        assert!(plan.prompt.chars().all(|c| allowed.contains(&c)), "{}", plan.prompt);
        let out = complete_lesson(&mut p, &plan, &perfect_log(&plan.prompt, 200.0), now).unwrap();
        assert!((out.metrics.accuracy_pct - 100.0).abs() < 1e-9);
        assert!(out.metrics.net_wpm > 50.0 && out.metrics.net_wpm < 70.0, "{}", out.metrics.net_wpm);
        assert_eq!(p.total_lessons, 1);
        assert_eq!(out.record.v, 2);
        assert!(p.skill.base.is_some());
    }

    #[test]
    fn incomplete_log_fails_loudly() {
        let mut rng = StdRng::seed_from_u64(1);
        let mut p = fresh_profile();
        let now = Utc::now();
        let plan = next_lesson(&mut p, &LessonRequest::default(), now, &mut rng).unwrap();
        let log = perfect_log(&plan.prompt[..3], 200.0);
        assert!(complete_lesson(&mut p, &plan, &log, now).is_err());
        assert_eq!(p.total_lessons, 0);
    }

    #[test]
    fn timed_test_scores_partial_text() {
        let mut rng = StdRng::seed_from_u64(5);
        let mut p = fresh_profile();
        let now = Utc::now();
        let req = LessonRequest { mode: DrillMode::Timed15, ..Default::default() };
        let plan = next_lesson(&mut p, &req, now, &mut rng).unwrap();
        let log = perfect_log(&plan.prompt[..60], 150.0);
        let out = complete_lesson(&mut p, &plan, &log, now).unwrap();
        assert!(out.metrics.net_wpm > 0.0);
        assert!(out.metrics.duration_secs <= 15.0 + 1e-6);
    }

    #[test]
    fn drill_targets_requested_items() {
        let mut rng = StdRng::seed_from_u64(9);
        let mut p = fresh_profile();
        let now = Utc::now();
        prepare(&mut p, now);
        let item = p.skill.unlocked.iter().next().unwrap().to_string();
        let req = LessonRequest { mode: DrillMode::Drill, focus: vec![item.clone()], ..Default::default() };
        let plan = next_lesson(&mut p, &req, now, &mut rng).unwrap();
        assert!(plan.prompt.contains(&item));
        assert_eq!(plan.focus[0].kind, FocusKind::Recent);
    }

    #[test]
    fn a_word_drill_says_which_word_it_drills() {
        let mut rng = StdRng::seed_from_u64(9);
        let mut p = fresh_profile();
        let now = Utc::now();
        prepare(&mut p, now);
        p.skill.unlocked.extend('a'..='z');
        let req = LessonRequest { mode: DrillMode::Drill, focus: vec!["quick".into()], ..Default::default() };
        let plan = next_lesson(&mut p, &req, now, &mut rng).unwrap();
        assert!(plan.focus.iter().any(|f| f.item == "quick" && f.hits > 0), "{:?}", plan.focus);
        assert!(plan.intent.contains("quick"));
    }

    #[test]
    fn long_custom_text_becomes_a_pack_and_advances() {
        let mut rng = StdRng::seed_from_u64(2);
        let mut p = fresh_profile();
        let now = Utc::now();
        let text = "This is a sentence that repeats. ".repeat(20);
        let req = LessonRequest { mode: DrillMode::Custom, custom_text: Some(text), ..Default::default() };
        let plan = next_lesson(&mut p, &req, now, &mut rng).unwrap();
        assert_eq!(p.custom_packs.len(), 1);
        complete_lesson(&mut p, &plan, &perfect_log(&plan.prompt, 120.0), now).unwrap();
        assert!(p.custom_packs[0].position > 0);
    }
}
