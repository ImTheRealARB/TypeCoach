<div align="center">

# TypeCoach

**An adaptive typing trainer that finds which keys and key-to-key motions cost you speed, then drills exactly those.**

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Platform](https://img.shields.io/badge/platform-Windows-0078D6)
![Built with](https://img.shields.io/badge/built%20with-Rust-B7410E)

[Features](#features) · [Install](#install) · [Usage](#usage) · [How it works](#how-it-works) · [FAQ](#faq)

</div>


<p align="center">
  <img src="docs/screenshots/typecoach.png" alt="TypeCoach lesson screen: adaptive text with the slowest keys highlighted on a colour-coded keyboard" width="860">
</p>

## Why

Most typing trainers drill random letters or show a heatmap and leave the rest to you. Some motions are slow for everyone (a pinky reach, a shifted symbol). Others are slow only for you. TypeCoach separates the two: it subtracts the physical difficulty of each motion, estimates what is slow for you, and ranks every key and transition by how many words per minute (WPM) fixing it would gain on the text you actually type. Lessons are built from real sentences and code lines with those weak items woven in.

## Features

- **Return on practice.** The insights screen ranks keys and transitions by "worth X WPM", with your time versus par, accuracy and evidence for each.
- **Real text.** Lessons mix natural sentences, code lines and finance text with targeted words. A lesson never contains a key you have not unlocked.
- **One curriculum.** Keys unlock in the order of your goal mix (default 50% prose, 30% code, 20% finance). Key groups (letters, punctuation, numbers, symbols) work as filters.
- **Spaced repetition.** Items you have not practised for a while come back for review, at most once a day each.
- **Self-tuning difficulty.** The share of each lesson spent on weak items rises when you are accurate and falls when you are not.
- **Result autopsy.** Errors by type (wrong key, skipped, extra, swapped, fixed), slowest transitions, a hesitation strip over the words you typed, and a 20-second micro-drill on the worst items.
- **Benchmarks.** 15, 30 and 60 second tests on common words, so scores compare over time.
- **Custom text.** Paste or load any text. Long texts become packs served passage by passage.
- **Keyboard presets.** ANSI full-size, laptop/compact, and ASUS TUF F15 (with numpad), with finger colours and a next-key cue.
- **Safe data.** Atomic saves, one process per profile, and every lesson's raw key log kept so it can be re-scored.

## Install

Prerequisite: Rust 1.89 or newer (the profile lock uses `File::try_lock`). Install it from [rustup.rs](https://rustup.rs).

```powershell
git clone https://github.com/ImTheRealARB/TypeCoach.git
cd TypeCoach
cargo install --path .
```

This puts `typecoach` on your path (in `~/.cargo/bin`). To build without installing, run `cargo build --release`. The binary is then `target/release/typecoach`.

## Usage

Start the web GUI. It opens `http://127.0.0.1:4173` (the first free port from 4173 to 4183).

```powershell
typecoach gui
```

Other commands:

```powershell
typecoach gui --mode timed30      # start in the 30-second benchmark
typecoach gui --file notes.txt    # practise your own text
typecoach stats                   # projected WPM, biggest bottlenecks, measured motion costs
typecoach export --out history.csv
typecoach reset --yes             # delete the profile, history and key logs
typecoach                         # minimal terminal UI
```

### Options

| Name | Default | What it does |
|---|---|---|
| `--mode` | `adaptive` | `adaptive`, `code`, `finance`, `sniper`, `timed15`, `timed30`, `timed60` |
| `--scope` | all keys | Restrict adaptive lessons to `letters`, `punctuation`, `numbers` or `symbols` |
| `--file <path>` | none | Practise a text file |
| `--text <string>` | none | Practise an inline text |
| `--profile <name>` | `ARB` | Profile name (also `TYPECOACH_PROFILE`) |
| `--port <n>` | 4173 to 4183 | Port for the GUI server |
| `--no-open` | off | Do not open the browser automatically |
| `--dev-assets <dir>` | built-in | Serve GUI files from a folder (`--dev-assets web`) so edits show on refresh |

### GUI shortcuts

| Keys | Where | Action |
|---|---|---|
| `Tab` (tap) | typing | Restart the same lesson |
| `Tab+Enter` (hold Tab, press Enter) | typing | New lesson |
| `Ctrl+Backspace` | typing | Delete the current word |
| `Space`, `Enter`, `Tab+Enter` | result | Next lesson |
| `D` | result | 20-second drill on this lesson's worst items |
| `R` or `Tab` | result | Retry the same text |
| `Esc` or `Ctrl+K` | anywhere | Command palette: modes, key groups, theme, keyboard preset, strict mode, sound, goal mix |
| `Ctrl+I` | anywhere | Insights |

### Where your data lives

`~/.typecoach/profiles/<name>/` (on Windows, `%USERPROFILE%\.typecoach\profiles\<name>\`). Set `TYPECOACH_DATA_DIR` to use any other folder.

| File | Contents |
|---|---|
| `profile.json` | Settings and the skill model |
| `sessions.jsonl` | One line per lesson |
| `keylog.jsonl` | Raw keys of every lesson |
| `profile.v1.backup.json` | A v1 profile, saved before the first v2 save (only if you had one) |

Nothing leaves your machine. The GUI server listens on `127.0.0.1` only.

## How it works

```mermaid
flowchart LR
    A[Skill model] --> B[Priority ranking]
    B --> C[Lesson generator]
    C --> D[Web GUI or TUI]
    D -->|raw key log| E[Typing session replay]
    E --> F[Metrics]
    F --> A
    E --> G[(sessions.jsonl and keylog.jsonl)]
```

1. **Physics priors.** Each motion has a hand-set difficulty from finger, row, shift and motion class.
2. **Skill model.** Your key timings are measured against those priors, with shrinkage so a few samples do not mislead, and accuracy tracked per item.
3. **Priority.** Each key and transition is ranked by the WPM you would gain by bringing it to par on your goal text.
4. **Lessons.** Natural text carries the targeted items. The server keeps lesson plans, and replays your raw keys to score them, so the browser is never trusted for scores.

The full design is in [docs/V2_DESIGN.md](docs/V2_DESIGN.md).

## Project structure

```
src/
  main.rs            CLI (clap)
  coach.rs           Lesson service used by both front ends
  session.rs         The one typing and scoring engine
  metrics.rs         WPM, accuracy, consistency
  layout.rs          Key metadata, keyboard presets, shortcuts
  engine/            Physics priors, skill model, priority ranking, v1 migration
  text/              Corpus and lesson text generator
  storage.rs         Profile, session and key-log files
  web.rs             Local JSON API and embedded GUI files
  tui.rs, theme.rs   Minimal terminal UI
web/                 GUI: index.html, styles.css, js/ modules
tests/sim.rs         Simulated typists vs untargeted practice
docs/                Design notes
```

## Limitations

- Built and tested on Windows only. The code opens the browser with `open` or `xdg-open` on macOS and Linux, but that is untested.
- The default profile name is `ARB`. Pass `--profile <name>` to use your own.
- Calibrating to your hands takes a few lessons. Early rankings are rough.
- The terminal UI is minimal. The web GUI is the main interface.

## FAQ

**Does it send my typing anywhere?**
No. The server binds to `127.0.0.1` and all files stay in your data folder.

**Why does it not let me use some keys at first?**
Lessons only include keys you have unlocked. A key unlocks after 30 attempts at 93% accuracy with timing close enough to par.

**Can I practise my own text?**
Yes. Use `--file` or `--text`, or paste text in the GUI.

**How do I start over?**
`typecoach reset --yes` deletes the profile, history and key logs for the active profile.

**Where is the simulation test from?**
`tests/sim.rs` runs seeded synthetic typists to check the adaptive loop beats untargeted practice.

## Contributing

Issues and pull requests are welcome. Run `cargo test` before opening a PR. For GUI work, run `typecoach gui --dev-assets web` and refresh the browser to see edits without rebuilding.

## License

MIT. See [LICENSE](LICENSE).
