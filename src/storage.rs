//! Files on disk, all inside one profile folder:
//! - `profile.json`: the profile (settings + skill model). Saved atomically.
//! - `sessions.jsonl`: one line per finished lesson (append-only history).
//! - `keylog.jsonl`: one line per lesson with its raw input log, so any lesson can be
//!   re-scored later with a newer engine.
//! - `profile.v1.backup.json`: a copy of the v1 profile, written once before the
//!   first v2 save. Never deleted by TypeCoach.
//! - `profile.lock`: held while a TypeCoach process (TUI or GUI) uses the profile, so
//!   two processes can never overwrite each other's progress.
//!
//! Where the folder is:
//! - `TYPECOACH_DATA_DIR` if set (tests and custom setups).
//! - else `%USERPROFILE%\.typecoach\profiles\<name>\` (name from `--profile`,
//!   `TYPECOACH_PROFILE`, or `ARB`).
//!
//! Corrupt files are never silently replaced: every load error says which file and
//! what to do.

use crate::model::{SessionRecord, UserProfile, PROFILE_VERSION};
use crate::session::RawInput;
use serde::Serialize;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

const DEFAULT_PROFILE_NAME: &str = "ARB";

/// Resolves the data directory for a named profile.
pub fn data_dir_for_profile(profile_name: Option<&str>) -> Result<PathBuf, String> {
    if let Ok(override_dir) = env::var("TYPECOACH_DATA_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    let home = dirs::home_dir()
        .ok_or_else(|| "Could not determine the home directory for TypeCoach data.".to_string())?;
    let root = home.join(".typecoach");
    let env_profile = env::var("TYPECOACH_PROFILE").ok();
    resolve_profile_dir_under(&root, profile_name.or(env_profile.as_deref()))
}

/// `<root>/profiles/<name>`, moving pre-profile files from `<root>` into `ARB` once.
fn resolve_profile_dir_under(root: &Path, profile_name: Option<&str>) -> Result<PathBuf, String> {
    let name = profile_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_PROFILE_NAME);
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err(format!(
            "Invalid profile name '{}': it must not contain path separators or '..'.",
            name
        ));
    }
    let target = root.join("profiles").join(name);
    if name == DEFAULT_PROFILE_NAME && !profile_path(&target).exists() {
        let legacy_profile = profile_path(root);
        let legacy_sessions = sessions_path(root);
        if legacy_profile.exists() || legacy_sessions.exists() {
            fs::create_dir_all(&target)
                .map_err(|e| format!("Failed to create '{}': {}", target.display(), e))?;
            for (from, to) in [
                (legacy_profile, profile_path(&target)),
                (legacy_sessions, sessions_path(&target)),
            ] {
                if from.exists() && !to.exists() {
                    fs::rename(&from, &to).map_err(|e| {
                        format!("Failed to move '{}' into '{}': {}", from.display(), to.display(), e)
                    })?;
                }
            }
        }
    }
    Ok(target)
}

pub fn profile_path(dir: &Path) -> PathBuf {
    dir.join("profile.json")
}

fn tmp_path(dir: &Path) -> PathBuf {
    dir.join("profile.json.tmp")
}

pub fn backup_path(dir: &Path) -> PathBuf {
    dir.join("profile.v1.backup.json")
}

pub fn sessions_path(dir: &Path) -> PathBuf {
    dir.join("sessions.jsonl")
}

pub fn keylog_path(dir: &Path) -> PathBuf {
    dir.join("keylog.jsonl")
}

fn lock_path(dir: &Path) -> PathBuf {
    dir.join("profile.lock")
}

/// Exclusive use of a profile folder for the life of this value (the OS releases the
/// lock automatically if the process dies).
#[derive(Debug)]
pub struct ProfileLock {
    _file: File,
}

/// Takes the profile lock, or explains which other process holds it.
pub fn acquire_lock(dir: &Path) -> Result<ProfileLock, String> {
    fs::create_dir_all(dir).map_err(|e| format!("Failed to create '{}': {}", dir.display(), e))?;
    let path = lock_path(dir);
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|e| format!("Failed to open lock file '{}': {}", path.display(), e))?;
    match file.try_lock() {
        Ok(()) => Ok(ProfileLock { _file: file }),
        Err(fs::TryLockError::WouldBlock) => Err(format!(
            "Another TypeCoach window (TUI or GUI) is using the profile in '{}'. Close it first, \
             so the two cannot overwrite each other's progress.",
            dir.display()
        )),
        Err(fs::TryLockError::Error(e)) => {
            Err(format!("Failed to lock '{}': {}", path.display(), e))
        }
    }
}

/// A brand-new v2 profile.
pub fn new_profile() -> UserProfile {
    serde_json::from_str(&format!("{{\"version\":{}}}", PROFILE_VERSION))
        .expect("an empty profile always deserializes")
}

/// Loads `profile.json`, or creates a new profile if there has never been one.
pub fn load_or_create_profile(dir: &Path) -> Result<UserProfile, String> {
    let path = profile_path(dir);
    if !path.exists() {
        if tmp_path(dir).exists() {
            return Err(format!(
                "'{}' is missing but '{}' exists, so a save was interrupted. Rename the .tmp \
                 file to profile.json to recover your progress (TypeCoach will not guess).",
                path.display(),
                tmp_path(dir).display()
            ));
        }
        return Ok(new_profile());
    }
    let text = fs::read_to_string(&path)
        .map_err(|e| format!("Failed to read '{}': {}", path.display(), e))?;
    let profile: UserProfile = serde_json::from_str(&text).map_err(|e| {
        format!(
            "'{}' is corrupted ({}). Restore it from '{}' or a backup; TypeCoach will not \
             overwrite it.",
            path.display(),
            e,
            backup_path(dir).display()
        )
    })?;
    if profile.version > PROFILE_VERSION {
        return Err(format!(
            "'{}' was written by a newer TypeCoach (version {}). Update TypeCoach.",
            path.display(),
            profile.version
        ));
    }
    profile
        .goal
        .normalized()
        .map_err(|e| format!("'{}' has an invalid goal mix: {}", path.display(), e))?;
    Ok(profile)
}

/// Saves atomically: write a temp file, flush it to disk, then rename it over the old
/// file in one step (rename replaces the target on Windows too). A crash at any point
/// leaves either the old or the new profile, never a half-written one.
pub fn save_profile(dir: &Path, profile: &UserProfile) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("Failed to create '{}': {}", dir.display(), e))?;
    backup_v1_once(dir)?;
    let json = serde_json::to_string_pretty(profile)
        .map_err(|e| format!("Failed to serialize profile: {}", e))?;
    let tmp = tmp_path(dir);
    {
        let mut f = File::create(&tmp).map_err(|e| format!("Failed to create '{}': {}", tmp.display(), e))?;
        f.write_all(json.as_bytes())
            .and_then(|_| f.sync_all())
            .map_err(|e| format!("Failed to write '{}': {}", tmp.display(), e))?;
    }
    let path = profile_path(dir);
    fs::rename(&tmp, &path)
        .map_err(|e| format!("Failed to replace '{}' with '{}': {}", path.display(), tmp.display(), e))
}

/// Copies a v1 `profile.json` to `profile.v1.backup.json` before v2 overwrites it.
fn backup_v1_once(dir: &Path) -> Result<(), String> {
    let path = profile_path(dir);
    let backup = backup_path(dir);
    if !path.exists() || backup.exists() {
        return Ok(());
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("Failed to read '{}': {}", path.display(), e))?;
    let version = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v.get("version").and_then(|x| x.as_u64()))
        .unwrap_or(0);
    if version < 2 {
        fs::copy(&path, &backup)
            .map_err(|e| format!("Failed to back up '{}' to '{}': {}", path.display(), backup.display(), e))?;
    }
    Ok(())
}

fn append_line<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let line = serde_json::to_string(value).map_err(|e| format!("Failed to serialize: {}", e))?;
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("Failed to open '{}': {}", path.display(), e))?;
    writeln!(f, "{}", line).map_err(|e| format!("Failed to append to '{}': {}", path.display(), e))
}

pub fn append_session_record(dir: &Path, record: &SessionRecord) -> Result<(), String> {
    append_line(&sessions_path(dir), record)
}

/// One lesson's raw input, for re-scoring with a future engine.
#[derive(Debug, Serialize, serde::Deserialize)]
pub struct KeylogEntry {
    pub id: String,
    pub prompt: String,
    pub strict: bool,
    pub time_limit_secs: Option<u64>,
    pub log: Vec<RawInput>,
}

pub fn append_keylog(dir: &Path, entry: &KeylogEntry) -> Result<(), String> {
    append_line(&keylog_path(dir), entry)
}

/// The newest `limit` input logs, oldest first. Only those lines are parsed, because the
/// file grows by about 6 KB per lesson.
pub fn load_recent_keylog(dir: &Path, limit: usize) -> Result<Vec<KeylogEntry>, String> {
    let path = keylog_path(dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("Failed to read '{}': {}", path.display(), e))?;
    let lines: Vec<(usize, &str)> = text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(limit)..]
        .iter()
        .map(|(i, l)| {
            serde_json::from_str(l)
                .map_err(|e| format!("Line {} of '{}' is corrupted ({}). Fix or delete that line.", i + 1, path.display(), e))
        })
        .collect()
}

/// Every session row, oldest first. A corrupt line is an error naming the line.
pub fn load_all_sessions(dir: &Path) -> Result<Vec<SessionRecord>, String> {
    let path = sessions_path(dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let file = File::open(&path).map_err(|e| format!("Failed to open '{}': {}", path.display(), e))?;
    let mut out = Vec::new();
    for (i, line) in BufReader::new(file).lines().enumerate() {
        let line = line.map_err(|e| format!("Failed to read '{}': {}", path.display(), e))?;
        if line.trim().is_empty() {
            continue;
        }
        let rec: SessionRecord = serde_json::from_str(&line).map_err(|e| {
            format!(
                "Line {} of '{}' is corrupted ({}). Fix or delete that line; TypeCoach will not skip it silently.",
                i + 1,
                path.display(),
                e
            )
        })?;
        out.push(rec);
    }
    Ok(out)
}

/// RFC 4180 CSV of the session history.
pub fn export_sessions_csv(sessions: &[SessionRecord], out_path: Option<&Path>) -> Result<String, String> {
    let mut csv = String::from(
        "timestamp,mode,scope,net_wpm,raw_wpm,burst_wpm,accuracy_pct,consistency_pct,duration_secs,keystrokes,errors,focus,projected_wpm\n",
    );
    for s in sessions {
        csv.push_str(&format!(
            "{},{},{},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{},{},{},{}\n",
            s.timestamp.to_rfc3339(),
            csv_escape(s.mode.label()),
            csv_escape(s.scope.label()),
            s.metrics.net_wpm,
            s.metrics.raw_wpm,
            s.metrics.burst_wpm,
            s.metrics.accuracy_pct,
            s.metrics.consistency_pct,
            s.metrics.duration_secs,
            s.metrics.total_keystrokes,
            s.metrics.error_keystrokes,
            csv_escape(&s.focus.join(" | ")),
            s.projected_wpm.map(|p| format!("{:.2}", p)).unwrap_or_default(),
        ));
    }
    if let Some(path) = out_path {
        fs::write(path, csv.as_bytes())
            .map_err(|e| format!("Failed to write CSV '{}': {}", path.display(), e))?;
    }
    Ok(csv)
}

fn csv_escape(field: &str) -> String {
    if field.contains(',') || field.contains('"') || field.contains('\n') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Deletes the profile, history and input logs (explicit `typecoach reset` only).
/// The v1 backup is kept.
pub fn reset_data(dir: &Path) -> Result<(), String> {
    for path in [profile_path(dir), sessions_path(dir), keylog_path(dir)] {
        if path.exists() {
            fs::remove_file(&path).map_err(|e| format!("Failed to remove '{}': {}", path.display(), e))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = env::temp_dir().join(format!("typecoach_test_{}_{}", tag, nanos));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn save_load_roundtrip_and_reset() {
        let dir = temp_dir("roundtrip");
        let mut p = load_or_create_profile(&dir).unwrap();
        p.total_lessons = 7;
        save_profile(&dir, &p).unwrap();
        save_profile(&dir, &p).unwrap(); // second save replaces in place
        assert_eq!(load_or_create_profile(&dir).unwrap().total_lessons, 7);
        assert!(!tmp_path(&dir).exists());
        reset_data(&dir).unwrap();
        assert_eq!(load_or_create_profile(&dir).unwrap().total_lessons, 0);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_profile_and_interrupted_save_fail_loudly() {
        let dir = temp_dir("corrupt");
        fs::write(profile_path(&dir), "{not json").unwrap();
        assert!(load_or_create_profile(&dir).unwrap_err().contains("corrupted"));
        fs::remove_file(profile_path(&dir)).unwrap();
        fs::write(tmp_path(&dir), "{}").unwrap();
        assert!(load_or_create_profile(&dir).unwrap_err().contains("interrupted"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn v1_profile_is_backed_up_before_first_v2_save() {
        let dir = temp_dir("backup");
        let v1 = r#"{"version":1,"keys":{},"bigrams":{},"total_lessons":3}"#;
        fs::write(profile_path(&dir), v1).unwrap();
        let mut p = load_or_create_profile(&dir).unwrap();
        p.version = 2;
        save_profile(&dir, &p).unwrap();
        assert_eq!(fs::read_to_string(backup_path(&dir)).unwrap(), v1);
        // A later save leaves the backup alone.
        save_profile(&dir, &p).unwrap();
        assert_eq!(fs::read_to_string(backup_path(&dir)).unwrap(), v1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn second_lock_on_same_profile_is_refused() {
        let dir = temp_dir("lock");
        let first = acquire_lock(&dir).unwrap();
        assert!(acquire_lock(&dir).unwrap_err().contains("Another TypeCoach"));
        drop(first);
        assert!(acquire_lock(&dir).is_ok());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn v1_session_rows_still_parse_and_corrupt_rows_fail() {
        let dir = temp_dir("sessions");
        let v1 = r#"{"timestamp":"2026-12-07T15:50:56Z","track":"Letters","focus_keys":["e"],"prompt":"abc","metrics":{"net_wpm":40.0,"raw_wpm":42.0,"burst_wpm":50.0,"accuracy_pct":97.0,"consistency_pct":80.0,"clean_within_pace_pct":90.0,"duration_secs":30.0,"total_keystrokes":100,"correct_keystrokes":97,"error_keystrokes":3,"per_second_raw_wpm":[40.0]},"adjustment":{"verdict":"Goldilocks","prev_difficulty":0.5,"new_difficulty":0.5,"prev_target_wpm":40.0,"new_target_wpm":40.0,"unlocked_key":null,"reason":"ok"},"track_mastery_after":50.0,"overall_mastery_after":40.0}"#;
        fs::write(sessions_path(&dir), format!("{}\n", v1)).unwrap();
        let rows = load_all_sessions(&dir).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].v, 0);
        let csv = export_sessions_csv(&rows, None).unwrap();
        assert!(csv.lines().count() == 2);
        fs::write(sessions_path(&dir), format!("{}\n{{broken\n", v1)).unwrap();
        assert!(load_all_sessions(&dir).unwrap_err().contains("Line 2"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn legacy_root_files_move_into_arb() {
        let root = temp_dir("legacy");
        fs::write(profile_path(&root), "{\"version\":1}").unwrap();
        let dir = resolve_profile_dir_under(&root, None).unwrap();
        assert_eq!(dir, root.join("profiles").join("ARB"));
        assert!(profile_path(&dir).exists() && !profile_path(&root).exists());
        let _ = fs::remove_dir_all(root);
    }
}
