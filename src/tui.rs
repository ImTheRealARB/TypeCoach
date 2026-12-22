//! Minimal terminal UI. The web GUI is the main front end; this exists for quick
//! practice in a terminal and uses exactly the same engine (`coach` + `TypingSession`).
//!
//! Latency notes (Phase 4): the loop drains *every* queued key before drawing once, so
//! a fast burst of keys costs one redraw instead of one per key, and it only wakes on
//! input (plus a 100 ms tick during timed tests).

use crate::coach::{self, item_label, LessonOutcome, LessonRequest};
use crate::layout::{finger_hint, Scope};
use crate::model::{DrillMode, InputMode, LessonPlan, UserProfile};
use crate::session::{Input, InputEvent, RawInput, TypingSession};
use crate::storage::{self, KeylogEntry};
use crate::theme::{palette, Palette};
use chrono::Utc;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Wrap};
use ratatui::{Frame, Terminal};
use std::io::{self, Stdout};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Restores the terminal even on early return or panic.
struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
}

impl TerminalGuard {
    fn init() -> Result<Self, String> {
        enable_raw_mode().map_err(|e| format!("Failed to enable raw mode: {}", e))?;
        let mut stdout = io::stdout();
        if let Err(e) = execute!(stdout, EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(format!("Failed to enter the alternate screen: {}", e));
        }
        let terminal = Terminal::new(CrosstermBackend::new(stdout))
            .map_err(|e| format!("Failed to start the terminal UI: {}", e))?;
        Ok(Self { terminal })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(self.terminal.backend_mut(), LeaveAlternateScreen);
        let _ = self.terminal.show_cursor();
    }
}

enum Screen {
    Typing,
    Summary(Box<LessonOutcome>),
    Help,
}

struct Tui {
    dir: PathBuf,
    profile: UserProfile,
    request: LessonRequest,
    plan: LessonPlan,
    session: TypingSession,
    log: Vec<InputEvent>,
    clock: Instant,
    screen: Screen,
    status: String,
    quit: bool,
}

/// Runs the terminal UI until the user quits. The caller holds the profile lock.
pub fn run(dir: PathBuf, request: LessonRequest) -> Result<(), String> {
    let mut profile = storage::load_or_create_profile(&dir)?;
    let plan = coach::next_lesson(&mut profile, &request, Utc::now(), &mut rand::thread_rng())?;
    let session = new_session(&plan);
    let mut app = Tui {
        dir,
        profile,
        request,
        plan,
        session,
        log: Vec::new(),
        clock: Instant::now(),
        screen: Screen::Typing,
        status: String::new(),
        quit: false,
    };
    // Restore the terminal before a panic message prints.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
        default_hook(info);
    }));
    let mut guard = TerminalGuard::init()?;
    while !app.quit {
        let pal = palette(app.profile.theme);
        guard
            .terminal
            .draw(|f| draw(f, &app, &pal))
            .map_err(|e| format!("Failed to draw: {}", e))?;
        let timeout = if app.plan.time_limit_secs.is_some() { Duration::from_millis(100) } else { Duration::from_secs(3600) };
        if event::poll(timeout).map_err(|e| e.to_string())? {
            // Drain everything queued, then redraw once.
            loop {
                if let Event::Key(key) = event::read().map_err(|e| e.to_string())? {
                    // Windows sends Press, Repeat and Release; only Press is a keystroke.
                    if key.kind == KeyEventKind::Press {
                        app.on_key(key)?;
                    }
                }
                if app.quit || !event::poll(Duration::from_millis(0)).map_err(|e| e.to_string())? {
                    break;
                }
            }
        }
        app.tick()?;
    }
    Ok(())
}

fn new_session(plan: &LessonPlan) -> TypingSession {
    TypingSession::new(&plan.prompt, plan.input_mode == InputMode::Strict, plan.time_limit_secs)
}

impl Tui {
    fn now_ms(&self) -> f64 {
        self.clock.elapsed().as_secs_f64() * 1000.0
    }

    fn next(&mut self, req: LessonRequest) -> Result<(), String> {
        self.plan = coach::next_lesson(&mut self.profile, &req, Utc::now(), &mut rand::thread_rng())?;
        self.request = req;
        self.restart();
        Ok(())
    }

    fn restart(&mut self) {
        self.session = new_session(&self.plan);
        self.log.clear();
        self.screen = Screen::Typing;
    }

    fn on_key(&mut self, key: KeyEvent) -> Result<(), String> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match (&self.screen, key.code) {
            (_, KeyCode::Esc) => self.quit = true,
            (Screen::Help, _) => self.screen = Screen::Typing,
            (_, KeyCode::F(1)) => self.screen = Screen::Help,
            (_, KeyCode::F(2)) => {
                let mode = next_mode(self.request.mode);
                self.next(LessonRequest { mode, ..Default::default() })?;
            }
            (_, KeyCode::F(3)) => {
                let i = Scope::ALL.iter().position(|s| *s == self.profile.scope).unwrap_or(0);
                self.profile.scope = Scope::ALL[(i + 1) % Scope::ALL.len()];
                self.next(LessonRequest { mode: self.request.mode, ..Default::default() })?;
            }
            (_, KeyCode::F(4)) => {
                self.profile.input_mode = match self.profile.input_mode {
                    InputMode::Normal => InputMode::Strict,
                    InputMode::Strict => InputMode::Normal,
                };
                storage::save_profile(&self.dir, &self.profile)?;
                self.next(self.request.clone())?;
            }
            (_, KeyCode::Char('r')) if ctrl => self.restart(),
            (_, KeyCode::Tab) => self.next(LessonRequest { mode: self.request.mode, ..Default::default() })?,
            (Screen::Summary(out), KeyCode::Char('d')) if !out.autopsy.drill.is_empty() => {
                let focus = out.autopsy.drill.clone();
                self.next(LessonRequest { mode: DrillMode::Drill, focus, ..Default::default() })?;
            }
            (Screen::Summary(_), KeyCode::Enter) => {
                let mode = if self.request.mode == DrillMode::Drill { DrillMode::Adaptive } else { self.request.mode };
                self.next(LessonRequest { mode, ..Default::default() })?;
            }
            (Screen::Typing, code) => {
                let input = match code {
                    KeyCode::Backspace if ctrl => Some(Input::WordBackspace),
                    KeyCode::Char('w') | KeyCode::Char('h') if ctrl => Some(Input::WordBackspace),
                    KeyCode::Backspace => Some(Input::Backspace),
                    KeyCode::Char(c) if !ctrl => Some(Input::Char(c)),
                    _ => None,
                };
                if let Some(input) = input {
                    let ev = InputEvent { t_ms: self.now_ms(), input };
                    self.session.apply(&ev);
                    self.log.push(ev);
                    if self.session.is_finished() {
                        self.finish()?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Ends timed tests at the deadline.
    fn tick(&mut self) -> Result<(), String> {
        if let (Screen::Typing, Some(limit)) = (&self.screen, self.plan.time_limit_secs) {
            if let Some(first) = self.log.first() {
                if self.now_ms() - first.t_ms >= limit as f64 * 1000.0 {
                    self.finish()?;
                }
            }
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<(), String> {
        let raw: Vec<RawInput> = self.log.iter().map(RawInput::from_event).collect();
        let outcome = coach::complete_lesson(&mut self.profile, &self.plan, &raw, Utc::now())?;
        storage::save_profile(&self.dir, &self.profile)?;
        storage::append_session_record(&self.dir, &outcome.record)?;
        storage::append_keylog(
            &self.dir,
            &KeylogEntry {
                id: self.plan.id.clone(),
                prompt: self.plan.prompt.clone(),
                strict: self.plan.input_mode == InputMode::Strict,
                time_limit_secs: self.plan.time_limit_secs,
                log: raw,
            },
        )?;
        self.status = format!("Saved lesson {}", self.profile.total_lessons);
        self.screen = Screen::Summary(Box::new(outcome));
        Ok(())
    }
}

fn next_mode(m: DrillMode) -> DrillMode {
    match m {
        DrillMode::Adaptive => DrillMode::Prose,
        DrillMode::Prose => DrillMode::Code,
        DrillMode::Code => DrillMode::Finance,
        DrillMode::Finance => DrillMode::Timed30,
        DrillMode::Timed30 => DrillMode::Timed60,
        _ => DrillMode::Adaptive,
    }
}

fn draw(f: &mut Frame, app: &Tui, pal: &Palette) {
    let area = f.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(5), Constraint::Length(1)])
        .split(area);
    let title = format!(
        " TypeCoach · {} · {} · {} ",
        app.plan.mode.label(),
        app.plan.scope.label(),
        if app.plan.input_mode == InputMode::Strict { "strict" } else { "normal" }
    );
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(pal.border_dim))
        .title(Span::styled(title, Style::default().fg(pal.accent)));
    let body = match &app.screen {
        Screen::Typing => typing_lines(app, pal),
        Screen::Summary(out) => summary_lines(out, pal),
        Screen::Help => help_lines(pal),
    };
    f.render_widget(Paragraph::new(body).block(block).wrap(Wrap { trim: false }), chunks[0]);
    let footer = match app.screen {
        Screen::Typing => "Esc quit · Tab new · Ctrl+R restart · F1 help · F2 mode · F3 scope · F4 strict",
        Screen::Summary(_) => "Enter next · d micro-drill · Ctrl+R retry · Esc quit",
        Screen::Help => "any key: back",
    };
    let status = if app.status.is_empty() { footer.to_string() } else { format!("{}   {}", footer, app.status) };
    f.render_widget(Paragraph::new(Span::styled(status, Style::default().fg(pal.text_dim))), chunks[1]);
}

fn typing_lines<'a>(app: &'a Tui, pal: &Palette) -> Vec<Line<'a>> {
    let mut lines = vec![
        Line::from(Span::styled(app.plan.intent.clone(), Style::default().fg(pal.text_dim))),
        Line::from(""),
    ];
    let words = app.session.words();
    let typed = app.session.typed_words();
    let cur = app.session.word_index();
    let mut spans: Vec<Span> = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let t: &[char] = typed.get(i).map(|v| v.as_slice()).unwrap_or(&[]);
        let n = w.len().max(t.len());
        for j in 0..n {
            let (ch, style) = match (w.get(j), t.get(j)) {
                (Some(&e), Some(&g)) if e == g => (e, Style::default().fg(pal.text_main)),
                (Some(&e), Some(_)) => (e, Style::default().fg(pal.err_fg).add_modifier(Modifier::UNDERLINED)),
                (None, Some(&g)) => (g, Style::default().fg(pal.err_fg)),
                (Some(&e), None) => (e, Style::default().fg(pal.text_dim)),
                (None, None) => (' ', Style::default()),
            };
            let style = if i == cur && j == t.len() { style.bg(pal.cursor_fg).fg(pal.keycap_bg) } else { style };
            spans.push(Span::styled(ch.to_string(), style));
        }
        let space_style = if i == cur && t.len() >= w.len() {
            Style::default().bg(pal.cursor_fg)
        } else {
            Style::default()
        };
        spans.push(Span::styled(" ", space_style));
    }
    lines.push(Line::from(spans));
    lines.push(Line::from(""));
    if let Some(c) = app.session.expected_char() {
        lines.push(Line::from(Span::styled(format!("next: {}", finger_hint(c)), Style::default().fg(pal.text_dim))));
    }
    lines
}

fn summary_lines(out: &LessonOutcome, pal: &Palette) -> Vec<Line<'static>> {
    let m = &out.metrics;
    let accent = Style::default().fg(pal.accent).add_modifier(Modifier::BOLD);
    let dim = Style::default().fg(pal.text_dim);
    let mut lines = vec![
        Line::from(vec![
            Span::styled(format!("{:.0} wpm", m.net_wpm), accent),
            Span::styled(format!("   {:.1}% acc   raw {:.0}   consistency {:.0}%", m.accuracy_pct, m.raw_wpm, m.consistency_pct), dim),
            Span::styled(if out.personal_best { "   ★ personal best" } else { "" }, Style::default().fg(pal.warn_amber)),
        ]),
        Line::from(Span::styled(
            format!("projected on your goal mix: {:.1} -> {:.1} wpm", out.projected_before, out.projected_after),
            dim,
        )),
    ];
    if let Some(k) = out.update.unlocked {
        lines.push(Line::from(Span::styled(format!("✓ unlocked {}", k), Style::default().fg(pal.ok_green))));
    } else if let Some(k) = out.next_key {
        lines.push(Line::from(Span::styled(format!("next key {}: {:.0}% ready", k, out.unlock_progress * 100.0), dim)));
    }
    lines.push(Line::from(""));
    let e = &out.autopsy.errors;
    lines.push(Line::from(Span::styled(
        format!(
            "errors: {} wrong · {} skipped · {} extra · {} swapped · {} fixed",
            e.substitutions, e.omissions, e.insertions, e.transpositions, e.corrected
        ),
        dim,
    )));
    if !out.autopsy.slowest.is_empty() {
        let s: Vec<String> = out.autopsy.slowest.iter().map(|i| format!("{} +{:.0}%", i.label, i.pct_slower)).collect();
        lines.push(Line::from(Span::styled(format!("slowest: {}", s.join(" · ")), dim)));
    }
    if !out.autopsy.missed.is_empty() {
        let s: Vec<String> = out.autopsy.missed.iter().map(|i| format!("{} ×{}", i.label, i.count)).collect();
        lines.push(Line::from(Span::styled(format!("missed: {}", s.join(" · ")), dim)));
    }
    if !out.top_costs.is_empty() {
        let s: Vec<String> = out.top_costs.iter().take(3).map(|r| format!("{} {:.1}", item_label(&r.item), r.wpm_cost)).collect();
        lines.push(Line::from(Span::styled(format!("biggest bottlenecks (wpm): {}", s.join(" · ")), dim)));
    }
    if !out.autopsy.drill.is_empty() {
        lines.push(Line::from(""));
        let items: Vec<String> = out.autopsy.drill.iter().map(|d| item_label(d)).collect();
        lines.push(Line::from(Span::styled(format!("press d for a 20-second drill on: {}", items.join(", ")), accent)));
    }
    lines
}

fn help_lines(pal: &Palette) -> Vec<Line<'static>> {
    let dim = Style::default().fg(pal.text_dim);
    [
        "Type the text. Space jumps to the next word; Backspace fixes; Ctrl+Backspace clears a word.",
        "Tab: new lesson · Ctrl+R: restart · F2: mode · F3: key group · F4: strict mode · Esc: quit",
        "The web GUI (typecoach gui) has the full analytics, keyboard presets and settings.",
    ]
    .iter()
    .map(|s| Line::from(Span::styled(s.to_string(), dim)))
    .collect()
}
