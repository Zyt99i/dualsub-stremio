use crate::langs::LangCode;
use crate::prefs::MergeStyleOptions;
use regex::Regex;
use std::collections::BTreeSet;
use std::sync::LazyLock;

const READ_BASE_MS: i64 = 750;
const READ_MS_PER_CHAR: i64 = 55;
const MAX_EXTRA_HOLD_MS: i64 = 1500;
const MAX_CUE_MS: i64 = 6500;
const SAME_LANG_GAP_MS: i64 = 60;
const MIN_CUE_AFTER_SNAP_MS: i64 = 700;
const LTR_COMPACT_MAX: usize = 64;
const RTL_COMPACT_MAX: usize = 58;

static TIME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:(\d{1,2}):)?(\d{2}):(\d{2})[,.](\d{1,3})\s*-->\s*(?:(\d{1,2}):)?(\d{2}):(\d{2})[,.](\d{1,3})")
        .expect("valid time regex")
});
static TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\\[^}]*\}|<[^>]+>").expect("valid tag regex"));
static BIDI_CTRL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\u{200E}\u{200F}\u{202A}-\u{202E}\u{2066}-\u{2069}]").expect("valid bidi regex")
});
static AD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)opensubtitles|osdb\.link|subtitles by|ray\.so|subdl\.com|subsource\.net|kyll.{1,4}stynyt tekstitysten etsimiseen|paina play\.\s*tekstitykset ilmestyv|ray luo ne",
    )
    .expect("valid ad regex")
});
static WS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("valid ws regex"));

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cue {
    pub start: i64,
    pub end: i64,
    pub text: String,
}

pub fn decode_bytes_for_lang(raw: &[u8], lang: LangCode) -> String {
    let stripped = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
    if let Ok(s) = std::str::from_utf8(stripped) {
        return s.to_string();
    }
    let (decoded, _, _) = lang.fallback_encoding().decode(stripped);
    decoded.into_owned()
}

fn parse_ms(h: Option<&str>, m: &str, s: &str, ms: &str) -> i64 {
    let hours: i64 = h.and_then(|v| v.parse().ok()).unwrap_or(0);
    let mins: i64 = m.parse().unwrap_or(0);
    let secs: i64 = s.parse().unwrap_or(0);
    let millis_str = match ms.len() {
        1 => format!("{ms}00"),
        2 => format!("{ms}0"),
        _ => ms[..3].to_string(),
    };
    let millis: i64 = millis_str.parse().unwrap_or(0);
    ((hours * 3600 + mins * 60 + secs) * 1000) + millis
}

pub fn fmt_ms(total_ms: i64) -> String {
    let total_ms = total_ms.max(0);
    let ms = total_ms % 1000;
    let total_s = total_ms / 1000;
    let s = total_s % 60;
    let total_m = total_s / 60;
    let m = total_m % 60;
    let h = total_m / 60;
    format!("{h:02}:{m:02}:{s:02},{ms:03}")
}

fn unescape_html_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
}

fn clean_line(line: &str) -> String {
    let no_tags = TAG_RE.replace_all(line, "");
    let unescaped = unescape_html_entities(&no_tags);
    let no_bidi = BIDI_CTRL_RE.replace_all(&unescaped, "");
    no_bidi.trim().to_string()
}

/// Parses both SRT and WebVTT text into clean, non-overlapping cues.
pub fn parse_subtitles(raw_text: &str, strip_ads: bool) -> Vec<Cue> {
    let normalized = raw_text.replace("\r\n", "\n").replace('\r', "\n");
    let mut cues: Vec<Cue> = Vec::new();

    for block in normalized.trim().split("\n\n") {
        let block = block.trim();
        if block.is_empty()
            || block.starts_with("WEBVTT")
            || block.starts_with("NOTE")
            || block.starts_with("STYLE")
            || (strip_ads && AD_RE.is_match(block))
        {
            continue;
        }
        let lines: Vec<&str> = block
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if lines.is_empty() {
            continue;
        }

        let mut time_idx = None;
        let mut caps_found = None;
        for (idx, line) in lines.iter().take(3).enumerate() {
            if let Some(caps) = TIME_RE.captures(line) {
                time_idx = Some(idx);
                caps_found = Some(caps);
                break;
            }
        }
        let (Some(t_idx), Some(caps)) = (time_idx, caps_found) else {
            continue;
        };

        let start = parse_ms(
            caps.get(1).map(|m| m.as_str()),
            &caps[2],
            &caps[3],
            &caps[4],
        );
        let end = parse_ms(
            caps.get(5).map(|m| m.as_str()),
            &caps[6],
            &caps[7],
            &caps[8],
        );
        if end <= start {
            continue;
        }

        let body_lines: Vec<String> = lines[t_idx + 1..]
            .iter()
            .map(|l| clean_line(l))
            .filter(|l| !l.is_empty() && !l.contains("-->"))
            .collect();
        if body_lines.is_empty() {
            continue;
        }
        let body = body_lines.join("\n");
        if strip_ads && AD_RE.is_match(&body) {
            continue;
        }
        cues.push(Cue {
            start,
            end,
            text: body,
        });
    }

    cues.sort_by_key(|c| (c.start, c.end));

    let mut resolved: Vec<Cue> = Vec::with_capacity(cues.len());
    for cue in cues {
        if let Some(last) = resolved.last_mut()
            && cue.start < last.end
        {
            if cue.end <= last.end {
                if !last.text.contains(&cue.text) {
                    last.text.push('\n');
                    last.text.push_str(&cue.text);
                }
                continue;
            }
            last.end = cue.start;
        }
        if cue.end > cue.start {
            resolved.push(cue);
        }
    }
    resolved
}

fn pad_reading_time(cues: &[Cue], min_read_ms: i64) -> Vec<Cue> {
    let mut out = cues.to_vec();
    let len = out.len();
    for i in 0..len {
        let plain = WS_RE.replace_all(&out[i].text, " ");
        let plain_len = plain.chars().count() as i64;
        let target = MAX_CUE_MS.min(min_read_ms.max(READ_BASE_MS + plain_len * READ_MS_PER_CHAR));
        let mut desired_end =
            (out[i].end + MAX_EXTRA_HOLD_MS).min(out[i].end.max(out[i].start + target));
        if i + 1 < len {
            let limit = out[i + 1].start - SAME_LANG_GAP_MS;
            desired_end = if limit > out[i].end {
                desired_end.min(limit)
            } else {
                out[i].end
            };
        }
        out[i].end = out[i].end.max(desired_end);
    }
    out
}

fn snap_slave_to_master(slave: &mut [Cue], master: &[Cue], snap_ms: i64) {
    if snap_ms <= 0 {
        return;
    }
    let master_pts: Vec<i64> = master
        .iter()
        .flat_map(|c| [c.start, c.end])
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if master_pts.is_empty() {
        return;
    }

    let nearest = |t: i64| -> Option<i64> {
        let idx = master_pts.partition_point(|&p| p < t);
        let mut best: Option<i64> = None;
        for cand_idx in [idx.checked_sub(1), Some(idx)].into_iter().flatten() {
            if let Some(&cand) = master_pts.get(cand_idx)
                && best.is_none_or(|b| (cand - t).abs() < (b - t).abs())
            {
                best = Some(cand);
            }
        }
        best
    };

    let len = slave.len();
    for i in 0..len {
        let s = slave[i].start;
        let e = slave[i].end;
        if let Some(best) = nearest(s)
            && (best - s).abs() <= snap_ms
            && best < e - MIN_CUE_AFTER_SNAP_MS
        {
            let prev_ok = i == 0 || best >= slave[i - 1].start + MIN_CUE_AFTER_SNAP_MS;
            if prev_ok {
                if i > 0 && slave[i - 1].end > best {
                    slave[i - 1].end = best;
                }
                slave[i].start = best;
            }
        }

        let s = slave[i].start;
        let e = slave[i].end;
        if let Some(best) = nearest(e)
            && (best - e).abs() <= snap_ms
            && best > s + MIN_CUE_AFTER_SNAP_MS
        {
            let next_ok = i + 1 == len || best <= slave[i + 1].start;
            if next_ok {
                slave[i].end = best;
            }
        }
    }
}

fn compact_lines(text: &str, max_len: usize) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() <= 1 {
        return lines.join("\n");
    }
    if lines[1..]
        .iter()
        .any(|l| l.starts_with('-') || l.starts_with('–') || l.starts_with('—'))
    {
        return lines.join("\n");
    }
    let joined = WS_RE.replace_all(&lines.join(" "), " ").trim().to_string();
    if joined.chars().count() <= max_len {
        joined
    } else {
        lines.join("\n")
    }
}

fn format_track(
    text: &str,
    rtl: bool,
    track_idx: usize,
    total_tracks: usize,
    styled_html: bool,
    opts: &MergeStyleOptions,
) -> String {
    let max_len = if rtl {
        RTL_COMPACT_MAX
    } else {
        LTR_COMPACT_MAX
    };
    let prepared = if opts.compact_lines {
        compact_lines(text, max_len)
    } else {
        text.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (open, close) = if rtl {
        ("\u{202B}", "\u{202C}")
    } else {
        ("\u{202A}", "\u{202C}")
    };

    if !styled_html {
        return prepared
            .lines()
            .map(|ln| format!("{open}{ln}{close}"))
            .collect::<Vec<_>>()
            .join("\n");
    }

    let is_bottom = track_idx + 1 == total_tracks;
    let color = if track_idx == 0 {
        opts.top_color.as_str()
    } else if !is_bottom {
        opts.mid_color.as_str()
    } else {
        opts.bottom_color.as_str()
    };
    let color_attr = if color.eq_ignore_ascii_case("#FFFFFF") {
        String::new()
    } else {
        format!(" color=\"{color}\"")
    };
    let size = if rtl {
        opts.rtl_font_size
    } else {
        opts.ltr_font_size
    };

    prepared
        .lines()
        .map(|ln| {
            format!("<font{color_attr} size=\"{size}\"><small>{open}{ln}{close}</small></font>")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Globally aligns `slave` cue timestamps to `master` using an affine model
/// `t' = a * t + b`, correcting both constant intro/cut offsets (up to ±120s)
/// and FPS mismatches (e.g., 25fps PAL vs 23.976fps BluRay).
pub fn align_slave_affine(slave: &[Cue], master: &[Cue]) -> Vec<Cue> {
    if slave.len() < 12 || master.len() < 12 {
        return slave.to_vec();
    }

    let m_mids: Vec<i64> = master.iter().map(|c| (c.start + c.end) / 2).collect();
    let s_mids: Vec<i64> = slave.iter().map(|c| (c.start + c.end) / 2).collect();

    const CANDIDATE_SCALES: &[f64] = &[
        1.0,
        25.0 / 23.976_023_976,
        23.976_023_976 / 25.0,
        25.0 / 24.0,
        24.0 / 25.0,
        24.0 / 23.976_023_976,
        23.976_023_976 / 24.0,
    ];
    const MAX_OFFSET_MS: i64 = 120_000;
    const BIN_MS: i64 = 250;
    const NUM_BINS: usize = ((2 * MAX_OFFSET_MS) / BIN_MS) as usize + 1;

    let nearest_diff = |t: i64| -> Option<(i64, i64)> {
        let idx = m_mids.partition_point(|&m| m < t);
        let mut best: Option<(i64, i64)> = None;
        for ci in [idx.checked_sub(1), Some(idx)].into_iter().flatten() {
            if let Some(&m) = m_mids.get(ci) {
                let d = m - t;
                if best.is_none_or(|(_, bd)| d.abs() < bd.abs()) {
                    best = Some((m, d));
                }
            }
        }
        best
    };

    let score_transform = |a: f64, b: f64| -> (f64, usize) {
        let mut score = 0.0f64;
        let mut matched = 0usize;
        for &sm in &s_mids {
            let t = (a * sm as f64 + b).round() as i64;
            if let Some((_, d)) = nearest_diff(t) {
                let ad = d.abs();
                if ad <= 350 {
                    score += 1.5;
                    matched += 1;
                } else if ad <= 900 {
                    score += 1.0;
                    matched += 1;
                }
            }
        }
        (score, matched)
    };

    let (raw_score, raw_matched) = score_transform(1.0, 0.0);
    let mut best_a = 1.0f64;
    let mut best_b = 0.0f64;
    let mut best_score = raw_score * 1.03;
    let mut best_matched = raw_matched;

    let mut hist = vec![0u32; NUM_BINS];
    for &scale in CANDIDATE_SCALES {
        hist.fill(0);
        let mut m_lo = 0usize;
        for &sm in &s_mids {
            let scaled = (scale * sm as f64).round() as i64;
            while m_lo < m_mids.len() && m_mids[m_lo] < scaled - MAX_OFFSET_MS {
                m_lo += 1;
            }
            let mut m_i = m_lo;
            while m_i < m_mids.len() && m_mids[m_i] <= scaled + MAX_OFFSET_MS {
                let dt = m_mids[m_i] - scaled;
                let bin = ((dt + MAX_OFFSET_MS) / BIN_MS) as usize;
                if bin < NUM_BINS {
                    hist[bin] = hist[bin].saturating_add(1);
                }
                m_i += 1;
            }
        }

        let mut top_peaks: [(u32, usize); 3] = [(0, 0); 3];
        for bin in 1..NUM_BINS.saturating_sub(1) {
            let cnt = hist[bin - 1] + hist[bin] + hist[bin + 1];
            if cnt == 0 {
                continue;
            }
            if let Some(slot) = top_peaks.iter().position(|&(c, _)| cnt > c) {
                if top_peaks[..slot]
                    .iter()
                    .any(|&(_, pb)| pb.abs_diff(bin) < 8)
                {
                    continue;
                }
                for j in (slot + 1..top_peaks.len()).rev() {
                    top_peaks[j] = top_peaks[j - 1];
                }
                top_peaks[slot] = (cnt, bin);
            }
        }

        for &(cnt, bin) in &top_peaks {
            if cnt < 8 {
                continue;
            }
            let coarse_b = (bin as i64) * BIN_MS - MAX_OFFSET_MS;
            let mut residuals: Vec<i64> = Vec::new();
            for &sm in &s_mids {
                let pred = (scale * sm as f64).round() as i64 + coarse_b;
                if let Some((_, d)) = nearest_diff(pred)
                    && d.abs() <= 2000
                {
                    residuals.push(coarse_b + d);
                }
            }
            if residuals.len() < 10 {
                continue;
            }
            residuals.sort_unstable();
            let refined_b = residuals[residuals.len() / 2] as f64;
            let (mut sc, matched) = score_transform(scale, refined_b);
            if (scale - 1.0).abs() < 1e-6 {
                sc *= 1.02;
            }
            if sc > best_score {
                best_score = sc;
                best_a = scale;
                best_b = refined_b;
                best_matched = matched;
            }
        }
    }

    let min_required = (slave.len() / 6).max(12);
    if best_matched < min_required {
        return slave.to_vec();
    }

    let anchor_a = best_a;
    let mut cur_a = best_a;
    let mut cur_b = best_b;
    for tol in [1500i64, 700i64] {
        let mut pairs: Vec<(f64, f64)> = Vec::new();
        for &sm in &s_mids {
            let pred = (cur_a * sm as f64 + cur_b).round() as i64;
            if let Some((mm, d)) = nearest_diff(pred)
                && d.abs() <= tol
            {
                pairs.push((sm as f64, mm as f64));
            }
        }
        if pairs.len() < min_required {
            break;
        }
        let n = pairs.len() as f64;
        let mean_x = pairs.iter().map(|&(x, _)| x).sum::<f64>() / n;
        let mean_y = pairs.iter().map(|&(_, y)| y).sum::<f64>() / n;
        let mut num = 0.0f64;
        let mut den = 0.0f64;
        for &(x, y) in &pairs {
            let dx = x - mean_x;
            num += dx * (y - mean_y);
            den += dx * dx;
        }
        if den > 1e9 {
            let cand_a = num / den;
            let cand_b = mean_y - cand_a * mean_x;
            if (cand_a - anchor_a).abs() <= 0.005 * anchor_a {
                let (cand_sc, _) = score_transform(cand_a, cand_b);
                let (cur_sc, _) = score_transform(cur_a, cur_b);
                if cand_sc >= cur_sc {
                    cur_a = cand_a;
                    cur_b = cand_b;
                }
            }
        }
    }

    if (cur_a - 1.0).abs() < 0.0002 && cur_b.abs() < 120.0 {
        return slave.to_vec();
    }

    slave
        .iter()
        .map(|c| {
            let s = ((cur_a * c.start as f64 + cur_b).round() as i64).max(0);
            let mut e = ((cur_a * c.end as f64 + cur_b).round() as i64).max(0);
            if e <= s {
                e = s + 600;
            }
            Cue {
                start: s,
                end: e,
                text: c.text.clone(),
            }
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MultiSegment {
    start: i64,
    end: i64,
    texts: Vec<String>,
}

/// Merges 2 or 3 language subtitle tracks with optional affine FPS/offset sync,
/// reading-time padding, boundary snapping, anti-flicker sliver absorption,
/// and customizable colors/sizes/HTML styling.
pub fn merge_multi(
    tracks: &[(LangCode, &[Cue])],
    styled_html: bool,
    opts: &MergeStyleOptions,
) -> Vec<Cue> {
    let n = tracks.len();
    if !(2..=3).contains(&n) {
        return Vec::new();
    }
    let master_raw = tracks[0].1;
    let mut padded: Vec<Vec<Cue>> = Vec::with_capacity(n);
    padded.push(pad_reading_time(master_raw, opts.min_read_ms));
    for (_, raw) in &tracks[1..] {
        let aligned = if opts.affine_sync {
            align_slave_affine(raw, master_raw)
        } else {
            raw.to_vec()
        };
        padded.push(pad_reading_time(&aligned, opts.min_read_ms));
    }

    for i in 1..n {
        let master_snapshot = padded[0].clone();
        snap_slave_to_master(&mut padded[i], &master_snapshot, opts.snap_ms);
    }
    let first_slave_snapshot = padded[1].clone();
    snap_slave_to_master(&mut padded[0], &first_slave_snapshot, opts.snap_ms);

    let points: Vec<i64> = padded
        .iter()
        .flat_map(|v| v.iter())
        .flat_map(|c| [c.start, c.end])
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if points.len() < 2 {
        return Vec::new();
    }

    let mut segs: Vec<MultiSegment> = Vec::new();
    for pair in points.windows(2) {
        let (t0, t1) = (pair[0], pair[1]);
        if t1 - t0 < 80 {
            continue;
        }
        let mid = t0 + (t1 - t0) / 2;
        let texts: Vec<String> = padded
            .iter()
            .map(|track| {
                track
                    .iter()
                    .filter(|c| c.start <= mid && mid < c.end)
                    .map(|c| c.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .collect();
        if texts.iter().all(String::is_empty) {
            continue;
        }
        segs.push(MultiSegment {
            start: t0,
            end: t1,
            texts,
        });
    }

    let is_subset_drop = |short: &[String], neighbor: &[String]| -> bool {
        let mut saw_drop = false;
        let mut saw_keep = false;
        for (s, nb) in short.iter().zip(neighbor.iter()) {
            if s.is_empty() && !nb.is_empty() {
                saw_drop = true;
            } else if s == nb {
                if !s.is_empty() {
                    saw_keep = true;
                }
            } else {
                return false;
            }
        }
        saw_drop && saw_keep
    };

    let is_staggered_swap = |short: &[String], prev: &[String], next: &[String]| -> bool {
        short
            .iter()
            .enumerate()
            .all(|(k, s)| s == &prev[k] || s == &next[k])
            && short != prev
            && short != next
    };

    let mut changed = true;
    while changed {
        changed = false;
        let mut out: Vec<MultiSegment> = Vec::with_capacity(segs.len());
        let mut i = 0;
        while i < segs.len() {
            let seg = segs[i].clone();
            let dur = seg.end - seg.start;
            if opts.absorb_sliver_ms > 0 && dur < opts.absorb_sliver_ms {
                let has_prev = out.last().is_some_and(|p| seg.start - p.end <= 120);
                let has_next = i + 1 < segs.len() && segs[i + 1].start - seg.end <= 120;

                if has_prev {
                    let prev = out.last_mut().expect("checked");
                    if is_subset_drop(&seg.texts, &prev.texts) {
                        prev.end = seg.end;
                        changed = true;
                        i += 1;
                        continue;
                    }
                }
                if has_next {
                    let nxt = &mut segs[i + 1];
                    if is_subset_drop(&seg.texts, &nxt.texts) {
                        nxt.start = seg.start;
                        changed = true;
                        i += 1;
                        continue;
                    }
                }
                if has_prev && has_next {
                    let prev_ref = out.last().expect("checked");
                    if is_staggered_swap(&seg.texts, &prev_ref.texts, &segs[i + 1].texts) {
                        let prev_dur = prev_ref.end - prev_ref.start;
                        let nxt_dur = segs[i + 1].end - segs[i + 1].start;
                        if prev_dur <= nxt_dur {
                            out.last_mut().expect("checked").end = seg.end;
                        } else {
                            segs[i + 1].start = seg.start;
                        }
                        changed = true;
                        i += 1;
                        continue;
                    }
                }
            }
            out.push(seg);
            i += 1;
        }

        let mut coal: Vec<MultiSegment> = Vec::with_capacity(out.len());
        for seg in out {
            if let Some(last) = coal.last_mut()
                && last.texts == seg.texts
                && seg.start - last.end <= 150
            {
                last.end = seg.end;
            } else {
                coal.push(seg);
            }
        }
        segs = coal;
    }

    segs.into_iter()
        .filter_map(|seg| {
            let mut parts = Vec::with_capacity(n);
            for (idx, txt) in seg.texts.iter().enumerate() {
                if txt.is_empty() {
                    continue;
                }
                let rtl = tracks[idx].0.is_rtl();
                parts.push(format_track(txt, rtl, idx, n, styled_html, opts));
            }
            if parts.is_empty() {
                None
            } else {
                Some(Cue {
                    start: seg.start,
                    end: seg.end,
                    text: parts.join("\n"),
                })
            }
        })
        .collect()
}

pub fn render_srt(cues: &[Cue]) -> String {
    let mut out = String::with_capacity(cues.len() * 96);
    for (idx, cue) in cues.iter().enumerate() {
        out.push_str(&(idx + 1).to_string());
        out.push('\n');
        out.push_str(&fmt_ms(cue.start));
        out.push_str(" --> ");
        out.push_str(&fmt_ms(cue.end));
        out.push('\n');
        out.push_str(&cue.text);
        out.push_str("\n\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vtt_and_strips_ads() {
        let vtt = "WEBVTT\n\nheader\n00:00:01.000 --> 00:00:06.000\n&gt;&gt;OpenSubtitles v3+&lt;&lt;\n\n00:00:50.400 --> 00:00:52.000\n<i>مرحبا بالعالم</i>\n";
        let cues = parse_subtitles(vtt, true);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "مرحبا بالعالم");
    }

    #[test]
    fn merges_three_languages_with_custom_colors() {
        let opts = MergeStyleOptions {
            top_color: "#FFD54F".into(),
            mid_color: "#80CBC4".into(),
            bottom_color: "#FFFFFF".into(),
            ..MergeStyleOptions::default()
        };
        let fi = parse_subtitles("1\n00:00:10,000 --> 00:00:13,000\nHei maailma\n", true);
        let en = parse_subtitles("1\n00:00:10,150 --> 00:00:13,100\nHello world\n", true);
        let ar = parse_subtitles("1\n00:00:10,250 --> 00:00:13,200\nمرحبا بالعالم\n", true);

        let styled = merge_multi(
            &[
                (LangCode::Fi, fi.as_slice()),
                (LangCode::En, en.as_slice()),
                (LangCode::Ar, ar.as_slice()),
            ],
            true,
            &opts,
        );
        assert_eq!(styled.len(), 1);
        assert!(styled[0].text.contains("#FFD54F"));
        assert!(styled[0].text.contains("#80CBC4"));
        assert!(styled[0].text.contains("مرحبا بالعالم"));
    }

    #[test]
    fn aligns_25fps_slave_to_23976fps_master() {
        let ratio = 23.976_023_976 / 25.0;
        let mut master = Vec::new();
        let mut slave = Vec::new();
        for i in 0..80 {
            let t_m = 30_000 + i * 90_000;
            let t_s = ((t_m - 3_200) as f64 * ratio).round() as i64;
            master.push(Cue {
                start: t_m,
                end: t_m + 2_500,
                text: format!("Top {i}"),
            });
            slave.push(Cue {
                start: t_s,
                end: t_s + 2_400,
                text: format!("Bot {i}"),
            });
        }
        let aligned = align_slave_affine(&slave, &master);
        assert!((aligned[0].start - master[0].start).abs() < 100);
        assert!((aligned[79].start - master[79].start).abs() < 100);
    }
}
