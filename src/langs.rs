use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LangCode {
    Fi,
    Ar,
    En,
    Sv,
    De,
    Fr,
    Es,
    It,
    Tr,
    Ru,
    Pt,
    Nl,
    Pl,
    No,
    Da,
    Ko,
    Ja,
    Zh,
    Hi,
    Fa,
    He,
    Ur,
    Uk,
    El,
    Cs,
    Ro,
    Hu,
    Id,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct LangInfo {
    pub code: &'static str,
    pub iso3: &'static str,
    pub name: &'static str,
    pub rtl: bool,
}

pub const ALL_LANGS: &[LangCode] = &[
    LangCode::Fi,
    LangCode::Ar,
    LangCode::En,
    LangCode::Sv,
    LangCode::De,
    LangCode::Fr,
    LangCode::Es,
    LangCode::It,
    LangCode::Tr,
    LangCode::Ru,
    LangCode::Pt,
    LangCode::Nl,
    LangCode::Pl,
    LangCode::No,
    LangCode::Da,
    LangCode::Ko,
    LangCode::Ja,
    LangCode::Zh,
    LangCode::Hi,
    LangCode::Fa,
    LangCode::He,
    LangCode::Ur,
    LangCode::Uk,
    LangCode::El,
    LangCode::Cs,
    LangCode::Ro,
    LangCode::Hu,
    LangCode::Id,
];

impl LangCode {
    pub const fn iso1(self) -> &'static str {
        match self {
            Self::Fi => "fi",
            Self::Ar => "ar",
            Self::En => "en",
            Self::Sv => "sv",
            Self::De => "de",
            Self::Fr => "fr",
            Self::Es => "es",
            Self::It => "it",
            Self::Tr => "tr",
            Self::Ru => "ru",
            Self::Pt => "pt",
            Self::Nl => "nl",
            Self::Pl => "pl",
            Self::No => "no",
            Self::Da => "da",
            Self::Ko => "ko",
            Self::Ja => "ja",
            Self::Zh => "zh",
            Self::Hi => "hi",
            Self::Fa => "fa",
            Self::He => "he",
            Self::Ur => "ur",
            Self::Uk => "uk",
            Self::El => "el",
            Self::Cs => "cs",
            Self::Ro => "ro",
            Self::Hu => "hu",
            Self::Id => "id",
        }
    }

    pub const fn iso3(self) -> &'static str {
        match self {
            Self::Fi => "fin",
            Self::Ar => "ara",
            Self::En => "eng",
            Self::Sv => "swe",
            Self::De => "ger",
            Self::Fr => "fre",
            Self::Es => "spa",
            Self::It => "ita",
            Self::Tr => "tur",
            Self::Ru => "rus",
            Self::Pt => "por",
            Self::Nl => "dut",
            Self::Pl => "pol",
            Self::No => "nor",
            Self::Da => "dan",
            Self::Ko => "kor",
            Self::Ja => "jpn",
            Self::Zh => "chi",
            Self::Hi => "hin",
            Self::Fa => "per",
            Self::He => "heb",
            Self::Ur => "urd",
            Self::Uk => "ukr",
            Self::El => "gre",
            Self::Cs => "cze",
            Self::Ro => "rum",
            Self::Hu => "hun",
            Self::Id => "ind",
        }
    }

    pub const fn upper_tag(self) -> &'static str {
        match self {
            Self::Fi => "FIN",
            Self::Ar => "AR",
            Self::En => "ENG",
            Self::Sv => "SWE",
            Self::De => "GER",
            Self::Fr => "FRE",
            Self::Es => "SPA",
            Self::It => "ITA",
            Self::Tr => "TUR",
            Self::Ru => "RUS",
            Self::Pt => "POR",
            Self::Nl => "DUT",
            Self::Pl => "POL",
            Self::No => "NOR",
            Self::Da => "DAN",
            Self::Ko => "KOR",
            Self::Ja => "JPN",
            Self::Zh => "ZHO",
            Self::Hi => "HIN",
            Self::Fa => "PER",
            Self::He => "HEB",
            Self::Ur => "URD",
            Self::Uk => "UKR",
            Self::El => "GRE",
            Self::Cs => "CZE",
            Self::Ro => "RUM",
            Self::Hu => "HUN",
            Self::Id => "IND",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Fi => "Finnish",
            Self::Ar => "Arabic",
            Self::En => "English",
            Self::Sv => "Swedish",
            Self::De => "German",
            Self::Fr => "French",
            Self::Es => "Spanish",
            Self::It => "Italian",
            Self::Tr => "Turkish",
            Self::Ru => "Russian",
            Self::Pt => "Portuguese",
            Self::Nl => "Dutch",
            Self::Pl => "Polish",
            Self::No => "Norwegian",
            Self::Da => "Danish",
            Self::Ko => "Korean",
            Self::Ja => "Japanese",
            Self::Zh => "Chinese",
            Self::Hi => "Hindi",
            Self::Fa => "Persian",
            Self::He => "Hebrew",
            Self::Ur => "Urdu",
            Self::Uk => "Ukrainian",
            Self::El => "Greek",
            Self::Cs => "Czech",
            Self::Ro => "Romanian",
            Self::Hu => "Hungarian",
            Self::Id => "Indonesian",
        }
    }

    pub const fn subsource_name(self) -> &'static str {
        match self {
            Self::Fi => "finnish",
            Self::Ar => "arabic",
            Self::En => "english",
            Self::Sv => "swedish",
            Self::De => "german",
            Self::Fr => "french",
            Self::Es => "spanish",
            Self::It => "italian",
            Self::Tr => "turkish",
            Self::Ru => "russian",
            Self::Pt => "portuguese",
            Self::Nl => "dutch",
            Self::Pl => "polish",
            Self::No => "norwegian",
            Self::Da => "danish",
            Self::Ko => "korean",
            Self::Ja => "japanese",
            Self::Zh => "chinese",
            Self::Hi => "hindi",
            Self::Fa => "farsi_persian",
            Self::He => "hebrew",
            Self::Ur => "urdu",
            Self::Uk => "ukrainian",
            Self::El => "greek",
            Self::Cs => "czech",
            Self::Ro => "romanian",
            Self::Hu => "hungarian",
            Self::Id => "indonesian",
        }
    }

    pub const fn is_rtl(self) -> bool {
        matches!(self, Self::Ar | Self::Fa | Self::He | Self::Ur)
    }

    pub fn fallback_encoding(self) -> &'static encoding_rs::Encoding {
        match self {
            Self::Ar | Self::Fa | Self::Ur => encoding_rs::WINDOWS_1256,
            Self::He => encoding_rs::WINDOWS_1255,
            Self::Ru | Self::Uk => encoding_rs::WINDOWS_1251,
            Self::Tr => encoding_rs::WINDOWS_1254,
            Self::El => encoding_rs::WINDOWS_1253,
            Self::Pl | Self::Cs | Self::Ro | Self::Hu => encoding_rs::WINDOWS_1250,
            _ => encoding_rs::WINDOWS_1252,
        }
    }

    pub const fn file_aliases(self) -> &'static [&'static str] {
        match self {
            Self::Fi => &["fi", "fin"],
            Self::Ar => &["ar", "ara"],
            Self::En => &["en", "eng"],
            Self::Sv => &["sv", "swe"],
            Self::De => &["de", "deu", "ger"],
            Self::Fr => &["fr", "fra", "fre"],
            Self::Es => &["es", "spa"],
            Self::It => &["it", "ita"],
            Self::Tr => &["tr", "tur"],
            Self::Ru => &["ru", "rus"],
            Self::Pt => &["pt", "por", "pb", "pt-br"],
            Self::Nl => &["nl", "nld", "dut"],
            Self::Pl => &["pl", "pol"],
            Self::No => &["no", "nor", "nb"],
            Self::Da => &["da", "dan"],
            Self::Ko => &["ko", "kor"],
            Self::Ja => &["ja", "jpn"],
            Self::Zh => &["zh", "zho", "chi", "zh-cn", "zh-tw"],
            Self::Hi => &["hi", "hin"],
            Self::Fa => &["fa", "fas", "per"],
            Self::He => &["he", "heb", "iw"],
            Self::Ur => &["ur", "urd"],
            Self::Uk => &["uk", "ukr"],
            Self::El => &["el", "ell", "gre"],
            Self::Cs => &["cs", "ces", "cze"],
            Self::Ro => &["ro", "ron", "rum"],
            Self::Hu => &["hu", "hun"],
            Self::Id => &["id", "ind"],
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fi" | "fin" | "finnish" => Some(Self::Fi),
            "ar" | "ara" | "arabic" => Some(Self::Ar),
            "en" | "eng" | "english" => Some(Self::En),
            "sv" | "swe" | "swedish" => Some(Self::Sv),
            "de" | "deu" | "ger" | "german" => Some(Self::De),
            "fr" | "fra" | "fre" | "french" => Some(Self::Fr),
            "es" | "spa" | "spanish" => Some(Self::Es),
            "it" | "ita" | "italian" => Some(Self::It),
            "tr" | "tur" | "turkish" => Some(Self::Tr),
            "ru" | "rus" | "russian" => Some(Self::Ru),
            "pt" | "por" | "pb" | "pt-br" | "portuguese" => Some(Self::Pt),
            "nl" | "nld" | "dut" | "dutch" => Some(Self::Nl),
            "pl" | "pol" | "polish" => Some(Self::Pl),
            "no" | "nor" | "nb" | "norwegian" => Some(Self::No),
            "da" | "dan" | "danish" => Some(Self::Da),
            "ko" | "kor" | "korean" => Some(Self::Ko),
            "ja" | "jpn" | "japanese" => Some(Self::Ja),
            "zh" | "zho" | "chi" | "zh-cn" | "zh-tw" | "chinese" => Some(Self::Zh),
            "hi" | "hin" | "hindi" => Some(Self::Hi),
            "fa" | "fas" | "per" | "persian" | "farsi" | "farsi_persian" => Some(Self::Fa),
            "he" | "heb" | "iw" | "hebrew" => Some(Self::He),
            "ur" | "urd" | "urdu" => Some(Self::Ur),
            "uk" | "ukr" | "ukrainian" => Some(Self::Uk),
            "el" | "ell" | "gre" | "greek" => Some(Self::El),
            "cs" | "ces" | "cze" | "czech" => Some(Self::Cs),
            "ro" | "ron" | "rum" | "romanian" => Some(Self::Ro),
            "hu" | "hun" | "hungarian" => Some(Self::Hu),
            "id" | "ind" | "indonesian" => Some(Self::Id),
            _ => None,
        }
    }

    pub const fn info(self) -> LangInfo {
        LangInfo {
            code: self.iso1(),
            iso3: self.iso3(),
            name: self.display_name(),
            rtl: self.is_rtl(),
        }
    }
}

/// A validated 2- or 3-language combination (e.g., `[Fi, Ar]`, `[En, Ar]`, `[Fi, En, Ar]`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LangCombo(pub Vec<LangCode>);

impl LangCombo {
    pub fn new(langs: Vec<LangCode>) -> Option<Self> {
        if !(2..=3).contains(&langs.len()) {
            return None;
        }
        let mut seen = HashSet::new();
        for &l in &langs {
            if !seen.insert(l) {
                return None;
            }
        }
        Some(Self(langs))
    }

    pub fn parse_single(raw: &str) -> Option<Self> {
        let mut langs = Vec::new();
        for part in raw.split(['+', '-', '_']) {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            langs.push(LangCode::parse(trimmed)?);
        }
        Self::new(langs)
    }

    /// Parses comma-separated combos like `"fi+ar,en+ar,fi+en+ar"` (up to 4 unique combos).
    pub fn parse_list(raw: &str) -> Option<Vec<Self>> {
        let mut out = Vec::new();
        for part in raw.split(',') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let combo = Self::parse_single(trimmed)?;
            if !out.contains(&combo) {
                out.push(combo);
            }
            if out.len() > 4 {
                return None;
            }
        }
        if out.is_empty() { None } else { Some(out) }
    }

    pub fn slug(&self) -> String {
        self.0
            .iter()
            .map(|l| l.iso1())
            .collect::<Vec<_>>()
            .join("+")
    }

    pub fn label_tag(&self) -> String {
        let prefix = if self.0.len() == 3 { "Triple" } else { "Dual" };
        let joined = self
            .0
            .iter()
            .map(|l| l.upper_tag())
            .collect::<Vec<_>>()
            .join("+");
        format!("{prefix} {joined}")
    }

    pub fn file_tag(&self) -> String {
        let prefix = if self.0.len() == 3 { "Triple" } else { "Dual" };
        let joined = self
            .0
            .iter()
            .map(|l| l.upper_tag())
            .collect::<Vec<_>>()
            .join("-");
        format!("{prefix} {joined}")
    }

    pub fn stremio_lang_code(&self) -> &'static str {
        match self.0.as_slice() {
            [LangCode::Fi, LangCode::Ar] => "afi",
            [LangCode::En, LangCode::Ar] => "aen",
            [LangCode::Fi, LangCode::En, LangCode::Ar] => "afe",
            _ => self.0.first().map_or("und", |l| l.iso3()),
        }
    }
}

pub fn format_combo_list(combos: &[LangCombo]) -> String {
    combos
        .iter()
        .map(LangCombo::slug)
        .collect::<Vec<_>>()
        .join(",")
}

pub fn all_lang_infos() -> Vec<LangInfo> {
    ALL_LANGS.iter().map(|l| l.info()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_two_and_three_lang_combos_and_rejects_bad() {
        let combos = LangCombo::parse_list("fi+ar,en+ar,fi+en+ar").unwrap();
        assert_eq!(combos.len(), 3);
        assert_eq!(combos[0].label_tag(), "Dual FIN+AR");
        assert_eq!(combos[1].label_tag(), "Dual ENG+AR");
        assert_eq!(combos[2].label_tag(), "Triple FIN+ENG+AR");
        assert_eq!(combos[2].file_tag(), "Triple FIN-ENG-AR");

        assert!(LangCombo::parse_single("fi").is_none());
        assert!(LangCombo::parse_single("fi+fi").is_none());
        assert!(LangCombo::parse_single("fi+ar+en+de").is_none());
        assert!(LangCombo::parse_single("fi+../etc").is_none());
    }
}
