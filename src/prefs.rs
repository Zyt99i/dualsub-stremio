use crate::langs::{LangCode, LangCombo};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MergeStyleOptions {
    #[serde(default = "default_top_color")]
    pub top_color: String,
    #[serde(default = "default_mid_color")]
    pub mid_color: String,
    #[serde(default = "default_bottom_color")]
    pub bottom_color: String,
    #[serde(default = "default_ltr_size")]
    pub ltr_font_size: u8,
    #[serde(default = "default_rtl_size")]
    pub rtl_font_size: u8,
    #[serde(default = "default_false")]
    pub stremio_styled_html: bool,
    #[serde(default = "default_true")]
    pub library_styled_html: bool,
    #[serde(default = "default_true")]
    pub affine_sync: bool,
    #[serde(default = "default_true")]
    pub strip_ads: bool,
    #[serde(default = "default_true")]
    pub compact_lines: bool,
    #[serde(default = "default_snap_ms")]
    pub snap_ms: i64,
    #[serde(default = "default_min_read_ms")]
    pub min_read_ms: i64,
    #[serde(default = "default_absorb_sliver_ms")]
    pub absorb_sliver_ms: i64,
}

fn default_top_color() -> String {
    "#FFE57F".to_string()
}
fn default_mid_color() -> String {
    "#A7D8FF".to_string()
}
fn default_bottom_color() -> String {
    "#FFFFFF".to_string()
}
const fn default_ltr_size() -> u8 {
    13
}
const fn default_rtl_size() -> u8 {
    14
}
const fn default_false() -> bool {
    false
}
const fn default_true() -> bool {
    true
}
const fn default_snap_ms() -> i64 {
    550
}
const fn default_min_read_ms() -> i64 {
    1900
}
const fn default_absorb_sliver_ms() -> i64 {
    650
}
const fn default_pairs_per_combo() -> usize {
    3
}

fn sanitize_hex_color(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() == 7
        && trimmed.starts_with('#')
        && trimmed[1..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        trimmed.to_ascii_uppercase()
    } else {
        fallback.to_string()
    }
}

impl Default for MergeStyleOptions {
    fn default() -> Self {
        Self {
            top_color: default_top_color(),
            mid_color: default_mid_color(),
            bottom_color: default_bottom_color(),
            ltr_font_size: default_ltr_size(),
            rtl_font_size: default_rtl_size(),
            stremio_styled_html: false,
            library_styled_html: true,
            affine_sync: true,
            strip_ads: true,
            compact_lines: true,
            snap_ms: default_snap_ms(),
            min_read_ms: default_min_read_ms(),
            absorb_sliver_ms: default_absorb_sliver_ms(),
        }
    }
}

impl MergeStyleOptions {
    pub fn sanitize(mut self) -> Self {
        self.top_color = sanitize_hex_color(&self.top_color, "#FFE57F");
        self.mid_color = sanitize_hex_color(&self.mid_color, "#A7D8FF");
        self.bottom_color = sanitize_hex_color(&self.bottom_color, "#FFFFFF");
        self.ltr_font_size = self.ltr_font_size.clamp(9, 28);
        self.rtl_font_size = self.rtl_font_size.clamp(9, 28);
        self.snap_ms = self.snap_ms.clamp(0, 1500);
        self.min_read_ms = self.min_read_ms.clamp(500, 4000);
        self.absorb_sliver_ms = self.absorb_sliver_ms.clamp(0, 1500);
        self
    }

    pub fn fingerprint(&self) -> String {
        format!(
            "{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
            self.top_color,
            self.mid_color,
            self.bottom_color,
            self.ltr_font_size,
            self.rtl_font_size,
            u8::from(self.stremio_styled_html),
            u8::from(self.affine_sync),
            u8::from(self.strip_ads),
            u8::from(self.compact_lines),
            self.snap_ms,
            self.min_read_ms,
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DualSubPrefs {
    pub stremio_combos: Vec<LangCombo>,
    #[serde(default = "default_pairs_per_combo")]
    pub stremio_pairs_per_combo: usize,
    #[serde(default)]
    pub fallback_combo: Option<LangCombo>,
    #[serde(default = "default_true")]
    pub library_enabled: bool,
    pub library_combos: Vec<LangCombo>,
    #[serde(default)]
    pub style: MergeStyleOptions,
}

impl Default for DualSubPrefs {
    fn default() -> Self {
        let default_combos = std::env::var("DUALSUB_DEFAULT_COMBOS")
            .ok()
            .and_then(|raw| LangCombo::parse_list(&raw))
            .unwrap_or_else(|| {
                vec![
                    LangCombo(vec![LangCode::En, LangCode::Ar]),
                    LangCombo(vec![LangCode::Fi, LangCode::Ar]),
                ]
            });
        let fallback_combo = Some(LangCombo(vec![LangCode::En, LangCode::Ar]));
        Self {
            stremio_combos: default_combos.clone(),
            stremio_pairs_per_combo: 3,
            fallback_combo,
            library_enabled: true,
            library_combos: default_combos,
            style: MergeStyleOptions::default(),
        }
    }
}

impl DualSubPrefs {
    pub fn sanitize(mut self) -> Result<Self, &'static str> {
        self.stremio_combos = sanitize_combos(self.stremio_combos)?;
        self.library_combos = sanitize_combos(self.library_combos)?;
        self.stremio_pairs_per_combo = self.stremio_pairs_per_combo.clamp(1, 5);
        self.fallback_combo = match self.fallback_combo {
            Some(c) => Some(
                LangCombo::new(c.0)
                    .ok_or("Fallback combination must have 2 or 3 distinct supported languages")?,
            ),
            None => None,
        };
        self.style = self.style.sanitize();
        Ok(self)
    }
}

fn sanitize_combos(input: Vec<LangCombo>) -> Result<Vec<LangCombo>, &'static str> {
    if input.is_empty() || input.len() > 4 {
        return Err("Provide between 1 and 4 language combinations");
    }
    let mut out = Vec::with_capacity(input.len());
    for combo in input {
        let valid = LangCombo::new(combo.0)
            .ok_or("Each combination must have 2 or 3 distinct supported languages")?;
        if !out.contains(&valid) {
            out.push(valid);
        }
    }
    Ok(out)
}

pub fn default_prefs_path() -> PathBuf {
    if let Ok(p) = std::env::var("DUALSUB_PREFS_PATH")
        && !p.trim().is_empty()
    {
        return PathBuf::from(p);
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("dualsub-stremio/prefs.json");
    }
    PathBuf::from("data/prefs.json")
}

pub fn load_prefs(path: &Path) -> DualSubPrefs {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return DualSubPrefs::default();
    };
    let Ok(parsed) = serde_json::from_str::<DualSubPrefs>(&raw) else {
        return DualSubPrefs::default();
    };
    parsed.sanitize().unwrap_or_default()
}

pub fn save_prefs(path: &Path, prefs: &DualSubPrefs) -> Result<(), String> {
    let clean = prefs.clone().sanitize().map_err(|e| e.to_string())?;
    let body = serde_json::to_string_pretty(&clean).map_err(|e| e.to_string())?;

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }

    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, format!("{body}\n")).map_err(|e| format!("write tmp: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("rename: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_colors_and_clamps_timings() {
        let s = MergeStyleOptions {
            top_color: "not-a-color".into(),
            mid_color: "#abcdef".into(),
            ltr_font_size: 99,
            snap_ms: 9999,
            min_read_ms: 100,
            ..MergeStyleOptions::default()
        }
        .sanitize();
        assert_eq!(s.top_color, "#FFE57F");
        assert_eq!(s.mid_color, "#ABCDEF");
        assert_eq!(s.ltr_font_size, 28);
        assert_eq!(s.snap_ms, 1500);
        assert_eq!(s.min_read_ms, 500);
    }

    #[test]
    fn rejects_invalid_combo_sizes() {
        let bad = DualSubPrefs {
            stremio_combos: vec![LangCombo(vec![LangCode::Fi])],
            ..DualSubPrefs::default()
        };
        assert!(bad.sanitize().is_err());
    }
}
