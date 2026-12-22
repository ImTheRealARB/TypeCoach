//! TypeCoach library: every engine module lives here so the binary (`main.rs`), the
//! integration tests (`tests/`) and the simulation harness can all use the same code.
//!
//! Data flow for one lesson:
//! `coach::next_lesson` -> front end records raw keys -> `coach::complete_lesson`
//! replays them through `session::TypingSession` -> `metrics` + `engine::skill` ->
//! `storage` persists the profile, the session row and the raw input log.

pub mod analytics;
pub mod coach;
pub mod engine;
pub mod layout;
pub mod metrics;
pub mod model;
pub mod session;
pub mod storage;
pub mod text;
pub mod theme;
pub mod tui;
pub mod web;
