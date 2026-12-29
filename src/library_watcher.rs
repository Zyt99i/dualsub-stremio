use crate::langs::{LangCode, LangCombo};
use crate::merger;
use crate::prefs::{DualSubPrefs, MergeStyleOptions};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{Notify, RwLock};

const VIDEO_EXTS: &[&str] = &["mkv", "mp4", "avi", "m4v", "mov", "ts", "webm"];
const MAX_SRT_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SCAN_DEPTH: usize = 6;
const SCAN_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Default, Serialize)]
pub struct LibraryStatus {
    pub roots: Vec<String>,
    pub last_scan_unix: u64,
    pub videos_seen: usize,
    pub generated_last_scan: usize,
    pub generated_total: usize,
    pub recent_outputs: Vec<String>,
}

/// Library watching is opt-in: set `DUALSUB_LIBRARY_DIRS=/path/to/movies,/path/to/tv`.
pub fn configured_library_roots() -> Vec<PathBuf> {
    let Ok(raw) = std::env::var("DUALSUB_LIBRARY_DIRS") else {
        return Vec::new();
    };
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect()
}

fn is_video_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    VIDEO_EXTS.contains(&ext.to_ascii_lowercase().as_str())
}

fn pick_subtitle_for_lang(dir: &Path, stem: &str, lang: LangCode) -> Option<PathBuf> {
    let suffixes = ["srt", "default.srt", "hi.srt", "sdh.srt", "forced.srt"];
    for alias in lang.file_aliases() {
        for suffix in suffixes {
            let candidate = dir.join(format!("{stem}.{alias}.{suffix}"));
            if let Ok(meta) = fs::symlink_metadata(&candidate)
                && !meta.file_type().is_symlink()
                && meta.is_file()
                && meta.len() > 0
                && meta.len() <= MAX_SRT_BYTES
            {
                return Some(candidate);
            }
        }
    }
    None
}

fn file_mtime(path: &Path) -> Option<SystemTime> {
    fs::symlink_metadata(path).ok()?.modified().ok()
}

fn is_output_fresh(
    out_path: &Path,
    src_paths: &[PathBuf],
    prefs_mtime: Option<SystemTime>,
) -> bool {
    let Some(out_mt) = file_mtime(out_path) else {
        return false;
    };
    if let Some(pm) = prefs_mtime
        && pm > out_mt
    {
        return false;
    }
    src_paths
        .iter()
        .all(|sp| file_mtime(sp).is_some_and(|sm| sm <= out_mt))
}

fn write_atomic_srt(out_path: &Path, content: &str) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(out_path)
        && meta.file_type().is_symlink()
    {
        return Err("refusing to overwrite symlink".into());
    }
    let tmp_name = format!(
        ".{}.tmp",
        out_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("dualsub")
    );
    let tmp_path = out_path.with_file_name(tmp_name);
    fs::write(&tmp_path, content.as_bytes()).map_err(|e| format!("write tmp: {e}"))?;
    fs::rename(&tmp_path, out_path).map_err(|e| format!("rename: {e}"))?;
    Ok(())
}

pub fn process_video_for_combos(
    video_path: &Path,
    combos: &[LangCombo],
    style: &MergeStyleOptions,
    prefs_mtime: Option<SystemTime>,
) -> Vec<String> {
    let (Some(dir), Some(stem)) = (
        video_path.parent(),
        video_path.file_stem().and_then(|s| s.to_str()),
    ) else {
        return Vec::new();
    };
    let mut generated = Vec::new();

    for combo in combos {
        let mut src_files: Vec<(LangCode, PathBuf)> = Vec::with_capacity(combo.0.len());
        let mut all_found = true;
        for &lang in &combo.0 {
            if let Some(p) = pick_subtitle_for_lang(dir, stem, lang) {
                src_files.push((lang, p));
            } else {
                all_found = false;
                break;
            }
        }
        if !all_found {
            continue;
        }

        let out_name = format!("{stem}.{}.und.srt", combo.file_tag());
        let out_path = dir.join(&out_name);
        let paths_only: Vec<PathBuf> = src_files.iter().map(|(_, p)| p.clone()).collect();
        if is_output_fresh(&out_path, &paths_only, prefs_mtime) {
            continue;
        }

        let mut parsed_tracks: Vec<(LangCode, Vec<merger::Cue>)> =
            Vec::with_capacity(src_files.len());
        let mut parse_ok = true;
        for (lang, path) in &src_files {
            let Ok(bytes) = fs::read(path) else {
                parse_ok = false;
                break;
            };
            let text = merger::decode_bytes_for_lang(&bytes, *lang);
            let cues = merger::parse_subtitles(&text, style.strip_ads);
            if cues.is_empty() {
                parse_ok = false;
                break;
            }
            parsed_tracks.push((*lang, cues));
        }
        if !parse_ok {
            continue;
        }

        let slices: Vec<(LangCode, &[merger::Cue])> = parsed_tracks
            .iter()
            .map(|(l, v)| (*l, v.as_slice()))
            .collect();
        let merged = merger::merge_multi(&slices, style.library_styled_html, style);
        if merged.is_empty() {
            continue;
        }
        let srt = merger::render_srt(&merged);
        if write_atomic_srt(&out_path, &srt).is_ok() {
            generated.push(out_name);
        }
    }
    generated
}

fn collect_videos(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_videos(&path, depth + 1, out);
        } else if meta.is_file() && is_video_file(&path) {
            out.push(path);
        }
    }
}

pub fn scan_library_once(
    roots: &[PathBuf],
    prefs: &DualSubPrefs,
    prefs_path: &Path,
) -> (usize, Vec<String>) {
    if !prefs.library_enabled || prefs.library_combos.is_empty() || roots.is_empty() {
        return (0, Vec::new());
    }
    let prefs_mtime = file_mtime(prefs_path);
    let mut videos = Vec::new();
    for root in roots {
        if let Ok(meta) = fs::symlink_metadata(root)
            && !meta.file_type().is_symlink()
            && meta.is_dir()
        {
            collect_videos(root, 0, &mut videos);
        }
    }
    let mut generated = Vec::new();
    for v in &videos {
        generated.extend(process_video_for_combos(
            v,
            &prefs.library_combos,
            &prefs.style,
            prefs_mtime,
        ));
    }
    (videos.len(), generated)
}

pub fn spawn_watcher(
    roots: Vec<PathBuf>,
    prefs: Arc<RwLock<DualSubPrefs>>,
    prefs_path: PathBuf,
    status: Arc<RwLock<LibraryStatus>>,
    trigger: Arc<Notify>,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let root_strs: Vec<String> = roots
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        {
            let mut st = status.write().await;
            st.roots = root_strs;
        }

        let mut interval = tokio::time::interval(SCAN_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            if !roots.is_empty() {
                let cur_prefs = prefs.read().await.clone();
                let roots_clone = roots.clone();
                let prefs_path_clone = prefs_path.clone();
                if let Ok((videos_seen, generated)) = tokio::task::spawn_blocking(move || {
                    scan_library_once(&roots_clone, &cur_prefs, &prefs_path_clone)
                })
                .await
                {
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs());
                    let mut st = status.write().await;
                    st.last_scan_unix = now;
                    st.videos_seen = videos_seen;
                    st.generated_last_scan = generated.len();
                    st.generated_total += generated.len();
                    if !generated.is_empty() {
                        for item in generated.into_iter().rev() {
                            st.recent_outputs.insert(0, item);
                        }
                        st.recent_outputs.truncate(20);
                    }
                }
            }

            tokio::select! {
                _ = interval.tick() => {}
                _ = trigger.notified() => {}
                res = shutdown.changed() => {
                    if res.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_dual_and_triple_srts_in_temp_library() {
        let dir = std::env::temp_dir().join(format!(
            "dualsub_pub_test_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let video = dir.join("Sample.2026.mkv");
        fs::write(&video, b"fake").unwrap();
        fs::write(
            dir.join("Sample.2026.fi.srt"),
            "1\n00:00:01,000 --> 00:00:04,000\nHei maailma\n",
        )
        .unwrap();
        fs::write(
            dir.join("Sample.2026.en.srt"),
            "1\n00:00:01,100 --> 00:00:04,100\nHello world\n",
        )
        .unwrap();
        fs::write(
            dir.join("Sample.2026.ar.srt"),
            "1\n00:00:01,200 --> 00:00:04,200\nمرحبا بالعالم\n",
        )
        .unwrap();

        let combos = LangCombo::parse_list("fi+ar,en+ar,fi+en+ar").unwrap();
        let style = MergeStyleOptions::default();
        let created = process_video_for_combos(&video, &combos, &style, None);
        assert_eq!(created.len(), 3);
        assert!(dir.join("Sample.2026.Dual FIN-AR.und.srt").is_file());
        assert!(dir.join("Sample.2026.Dual ENG-AR.und.srt").is_file());
        assert!(dir.join("Sample.2026.Triple FIN-ENG-AR.und.srt").is_file());

        let _ = fs::remove_dir_all(&dir);
    }
}
