<h1 align="center">TypeCoach</h1>

<p align="center">
  An adaptive typing trainer that measures which keys and key-to-key motions cost you speed, then picks real sentences and code rich in exactly those.
</p>

<p align="center">
  <a href="https://github.com/ImTheRealARB/TypeCoach/actions/workflows/ci.yml"><img src="https://github.com/ImTheRealARB/TypeCoach/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT License"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey" alt="Windows, macOS, Linux">
  <img src="https://img.shields.io/badge/rust-1.89%2B-B7410E?logo=rust" alt="Rust 1.89+">
</p>

<p align="center">
  <img src="docs/screenshots/typecoach.png" alt="TypeCoach lesson screen: a real passage of text, the slow keys it was chosen for, and a keyboard showing the next key" width="820">
</p>

Some motions are slow for everyone (a pinky reach, a shifted symbol). Others are slow only for you. TypeCoach subtracts the physical difficulty of each motion, estimates what is slow for *you*, and ranks every key and transition by how many words per minute fixing it would gain. Lessons are real sentences and code lines with those weak items woven in. Everything runs locally.

## Installation

**Prebuilt binaries** for Windows, macOS (Apple Silicon and Intel) and Linux are on the [releases page](https://github.com/ImTheRealARB/TypeCoach/releases/latest). Unpack the archive and put `typecoach` on your `PATH`. The current download, v0.1.0, predates the version described below; build from source for the newest one.

> [!NOTE]
> macOS blocks unsigned downloads. Clear the quarantine flag once with `xattr -d com.apple.quarantine ./typecoach`.

**From source** on any OS, with [Rust](https://rustup.rs) 1.89 or newer:

```sh
cargo install --git https://github.com/ImTheRealARB/TypeCoach --locked
```

## Usage

```sh
typecoach gui                     # web GUI on http://127.0.0.1:4173
typecoach gui --mode timed30      # 30-second benchmark
typecoach gui --file notes.txt    # practise your own text
typecoach stats                   # projected WPM and biggest bottlenecks
typecoach                         # minimal terminal UI
```

In the GUI, `Tab` restarts the lesson, `Tab+Enter` starts a new one and `Ctrl+K` lists every command. Settings hold the text mix (everyday writing, code, finance), lesson length, theme and keyboard shape. The rankings sharpen after a few lessons.

<details>
<summary><b>All options and shortcuts</b></summary>

| Option | Default | What it does |
|---|---|---|
| `--mode` | `adaptive` | `adaptive`, `prose`, `code`, `finance`, `sniper`, `timed15`, `timed30`, `timed60` |
| `--scope` | all keys | Limit adaptive lessons to `letters`, `punctuation`, `numbers` or `symbols` |
| `--file <path>` / `--text <string>` | none | Practise your own text |
| `--profile <name>` | `ARB` | Profile name (also `TYPECOACH_PROFILE`) |
| `--port <n>` | 4173 to 4183 | Port for the GUI server |
| `--no-open` | off | Do not open the browser |
| `--dev-assets <dir>` | built in | Serve GUI files from a folder, for live editing |

Other commands: `typecoach export --out history.csv` and `typecoach reset --yes`.

| Keys | Where | Action |
|---|---|---|
| `Tab` | typing | Restart the same lesson |
| `Tab+Enter` | typing, result | New lesson |
| `Ctrl+Backspace` | typing | Delete the current word |
| `D` | result | 20-second drill on the lesson's worst items |
| `R` | result | Retry the same text |
| `Enter` | end of a code line | Counts as the space |
| `Esc` | insights, settings, your text | Back to typing |
| `Ctrl+K` | anywhere | Command palette (also `Esc` while typing) |
| `Ctrl+I` | anywhere | Insights |

</details>

Profiles, history and raw key logs live in `~/.typecoach/profiles/<name>/` (set `TYPECOACH_DATA_DIR` to move them). The GUI server listens on `127.0.0.1` only. The skill model and ranking are described in [docs/V2_DESIGN.md](docs/V2_DESIGN.md).

## Contributing

Issues and pull requests are welcome. Run `cargo test` before opening a PR. For GUI work, `typecoach gui --dev-assets web` serves `web/` from disk so edits show on refresh.

## License

[MIT](LICENSE)
