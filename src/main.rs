//! TypeCoach command line.
//!
//! - `typecoach gui` (or `--gui`): the localhost web GUI (the main way to use TypeCoach).
//! - `typecoach`: a minimal terminal UI.
//! - `typecoach stats`: projected WPM, biggest bottlenecks, measured motion costs.
//! - `typecoach export [--out file.csv]`: session history as CSV.
//! - `typecoach reset --yes`: delete profile, history and input logs.

use chrono::Utc;
use clap::{Parser, Subcommand, ValueEnum};
use std::fs;
use std::path::PathBuf;
use std::process;
use typecoach::coach::{self, item_label, LessonRequest};
use typecoach::engine::priority;
use typecoach::layout::Scope;
use typecoach::model::DrillMode;
use typecoach::storage::{
    acquire_lock, data_dir_for_profile, export_sessions_csv, load_all_sessions,
    load_or_create_profile, reset_data,
};
use typecoach::{tui, web};

#[derive(Parser, Debug)]
#[command(name = "typecoach", version, about = "Adaptive typing trainer (web GUI + terminal UI)")]
struct Cli {
    /// Lesson mode to start in.
    #[arg(long, value_enum, global = true)]
    mode: Option<CliMode>,
    /// Restrict adaptive lessons to one key group.
    #[arg(long, value_enum, global = true)]
    scope: Option<CliScope>,
    /// Practise a text file.
    #[arg(long, global = true)]
    file: Option<PathBuf>,
    /// Practise an inline text.
    #[arg(long, global = true)]
    text: Option<String>,
    /// Profile name under `~/.typecoach/profiles/<name>/` (default `ARB`).
    #[arg(long, global = true)]
    profile: Option<String>,
    /// Launch the localhost web GUI instead of the terminal UI.
    #[arg(long)]
    gui: bool,
    /// Port for the GUI server (default: first free port in 4173-4183).
    #[arg(long, global = true)]
    port: Option<u16>,
    /// Do not open the browser automatically.
    #[arg(long, global = true)]
    no_open: bool,
    /// Serve GUI files from this folder instead of the copies built into the binary
    /// (edit `web/` and refresh without rebuilding).
    #[arg(long, global = true)]
    dev_assets: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
enum CliMode {
    Adaptive,
    Prose,
    Code,
    Finance,
    Sniper,
    Timed15,
    Timed30,
    Timed60,
}

impl From<CliMode> for DrillMode {
    fn from(v: CliMode) -> Self {
        match v {
            CliMode::Adaptive => DrillMode::Adaptive,
            CliMode::Prose => DrillMode::Prose,
            CliMode::Code => DrillMode::Code,
            CliMode::Finance => DrillMode::Finance,
            CliMode::Sniper => DrillMode::Sniper,
            CliMode::Timed15 => DrillMode::Timed15,
            CliMode::Timed30 => DrillMode::Timed30,
            CliMode::Timed60 => DrillMode::Timed60,
        }
    }
}

#[derive(Copy, Clone, Debug, ValueEnum)]
enum CliScope {
    All,
    Letters,
    Punctuation,
    Numbers,
    Symbols,
}

impl From<CliScope> for Scope {
    fn from(v: CliScope) -> Self {
        match v {
            CliScope::All => Scope::All,
            CliScope::Letters => Scope::Letters,
            CliScope::Punctuation => Scope::Punctuation,
            CliScope::Numbers => Scope::Numbers,
            CliScope::Symbols => Scope::Symbols,
        }
    }
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Launch the localhost web GUI.
    Gui,
    /// Print projected WPM, biggest bottlenecks and measured motion costs.
    Stats,
    /// Export session history as CSV (stdout or `--out <path>`).
    Export {
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Delete the profile, history and input logs (the v1 backup is kept).
    Reset {
        /// Required: confirms the deletion.
        #[arg(long)]
        yes: bool,
    },
}

fn main() {
    if let Err(err) = run() {
        eprintln!("TypeCoach error: {}", err);
        process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let cli = Cli::parse();
    let dir = data_dir_for_profile(cli.profile.as_deref())?;
    let custom_text = match &cli.file {
        Some(path) => Some(
            fs::read_to_string(path).map_err(|e| format!("Failed to read '{}': {}", path.display(), e))?,
        ),
        None => cli.text.clone(),
    };
    let request = LessonRequest {
        mode: if custom_text.is_some() {
            DrillMode::Custom
        } else {
            cli.mode.map(DrillMode::from).unwrap_or_default()
        },
        scope: cli.scope.map(Scope::from),
        custom_text,
        ..Default::default()
    };

    match cli.command {
        Some(Commands::Gui) => run_gui(&cli, dir, request),
        None if cli.gui => run_gui(&cli, dir, request),
        None => {
            let _lock = acquire_lock(&dir)?;
            tui::run(dir, request)
        }
        Some(Commands::Stats) => print_stats(&dir),
        Some(Commands::Export { out }) => {
            let sessions = load_all_sessions(&dir)?;
            let csv = export_sessions_csv(&sessions, out.as_deref())?;
            match out {
                Some(p) => println!("Exported {} sessions to {}", sessions.len(), p.display()),
                None => print!("{}", csv),
            }
            Ok(())
        }
        Some(Commands::Reset { yes }) => {
            if !yes {
                return Err("Refusing to delete data without --yes.".to_string());
            }
            let _lock = acquire_lock(&dir)?;
            reset_data(&dir)?;
            println!("Deleted profile, history and input logs in {}", dir.display());
            Ok(())
        }
    }
}

fn run_gui(cli: &Cli, dir: PathBuf, request: LessonRequest) -> Result<(), String> {
    let lock = acquire_lock(&dir)?;
    web::run_gui_server(
        dir,
        lock,
        web::GuiOptions {
            port: cli.port,
            open_browser: !cli.no_open,
            dev_assets: cli.dev_assets.clone(),
            initial: request,
        },
    )
}

fn print_stats(dir: &std::path::Path) -> Result<(), String> {
    let mut profile = load_or_create_profile(dir)?;
    let now = Utc::now();
    coach::prepare(&mut profile, now);
    let goal = profile.goal;
    let skill = &profile.skill;
    println!("TypeCoach stats ({})", dir.display());
    println!(
        "  lessons {}  keystrokes {}  streak {} (best {})",
        profile.total_lessons, profile.total_keystrokes, profile.daily_streak, profile.longest_streak
    );
    println!(
        "  projected WPM on your goal mix ({:.0}% prose, {:.0}% code, {:.0}% finance): {:.1}",
        goal.prose * 100.0,
        goal.code * 100.0,
        goal.finance * 100.0,
        priority::projected_wpm(skill, &goal)
    );
    let (p, next) = skill.unlock_progress(&goal);
    println!(
        "  unlocked {} keys; next {} ({:.0}% ready)",
        skill.unlocked.len(),
        next.map(|c| c.to_string()).unwrap_or_else(|| "none (all unlocked)".into()),
        p * 100.0
    );
    for (mode, wpm) in &profile.best_wpm {
        println!("  best {}: {:.1} WPM", mode, wpm);
    }
    println!("\nBiggest bottlenecks (WPM you would gain at par):");
    for r in priority::rank(skill, &goal, now).iter().filter(|r| r.samples > 0).take(10) {
        println!(
            "  {:<16} +{:.2} WPM   {:>4.0} ms (par {:>3.0})   acc {:>5.1}%{}",
            item_label(&r.item),
            r.wpm_cost,
            r.ms,
            r.par_ms,
            r.accuracy * 100.0,
            if r.due { "   review due" } else { "" }
        );
    }
    let costs = priority::feature_costs(skill);
    if !costs.is_empty() {
        println!("\nYour measured cost per motion (vs your average motion):");
        for c in costs {
            println!("  {:<18} {:>+6.1}%  ({:.0} samples)", c.label, c.pct_slower, c.samples);
        }
    }
    Ok(())
}
