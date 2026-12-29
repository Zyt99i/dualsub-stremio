pub mod langs;
pub mod library_watcher;
pub mod merger;
pub mod prefs;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{ConnectInfo, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use langs::{LangCode, LangCombo};
use library_watcher::LibraryStatus;
use prefs::DualSubPrefs;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Read},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Notify, RwLock};
use tower_http::cors::{Any, CorsLayer};

const CONFIGURE_HTML: &str = include_str!("configure.html");
const V3P_HOST: &str = "https://opensubtitles.stremio.homes";
const STREM_V3_BASE: &str = "https://opensubtitles-v3.strem.io";
const OSCOM_BASE: &str = "https://api.opensubtitles.com/api/v1";
const SUBDL_API_BASE: &str = "https://api.subdl.com/api/v1";
const SUBDL_DL_BASE: &str = "https://dl.subdl.com";
const SUBSOURCE_API_BASE: &str = "https://api.subsource.net/api/v1";
const CACHE_TTL: Duration = Duration::from_secs(3600);
const CACHE_MAX_ENTRIES: usize = 256;
const V3P_SEARCH_TIMEOUT: Duration = Duration::from_secs(2);
const SEARCH_TIMEOUT: Duration = Duration::from_secs(4);
const V3P_BACKOFF: Duration = Duration::from_secs(600);
const MAX_PAIRS: usize = 5;
const MAX_ZIP_BYTES: usize = 8 * 1024 * 1024;
const MAX_SUB_ENTRY_BYTES: u64 = 4 * 1024 * 1024;
const MAX_PREFS_BODY_BYTES: usize = 8 * 1024;

type MergeTrackKey = (LangCode, SubSource, String);
type CacheKey = (Vec<MergeTrackKey>, String);
type SrtCache = Arc<RwLock<HashMap<CacheKey, (Instant, String)>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SubSource {
    V3p,
    Strem,
    Oscom,
    Subdl,
    Subsource,
}

impl SubSource {
    fn as_str(self) -> &'static str {
        match self {
            Self::V3p => "v3p",
            Self::Strem => "strem",
            Self::Oscom => "oscom",
            Self::Subdl => "subdl",
            Self::Subsource => "subsrc",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "v3p" => Some(Self::V3p),
            "strem" => Some(Self::Strem),
            "oscom" => Some(Self::Oscom),
            "subdl" => Some(Self::Subdl),
            "subsrc" => Some(Self::Subsource),
            _ => None,
        }
    }
}

#[derive(Clone)]
struct OscomCreds {
    api_key: String,
    username: String,
    password: String,
}

#[derive(Default)]
struct OscomTokenState {
    token: Option<(Instant, String)>,
}

#[derive(Clone)]
struct AccessConfig {
    allow_remote: bool,
    extra_hosts: Vec<String>,
}

#[derive(Clone)]
pub(crate) struct AppState {
    client: reqwest::Client,
    public_base: Option<String>,
    addon_id: String,
    addon_name: String,
    cache_dir: PathBuf,
    cache: SrtCache,
    oscom: Option<OscomCreds>,
    oscom_token: Arc<RwLock<OscomTokenState>>,
    v3p_failed_at: Arc<RwLock<Option<Instant>>>,
    subdl_api_key: Option<String>,
    subsource_api_key: Option<String>,
    prefs: Arc<RwLock<DualSubPrefs>>,
    prefs_path: PathBuf,
    library_status: Arc<RwLock<LibraryStatus>>,
    library_trigger: Arc<Notify>,
    access: AccessConfig,
}

#[derive(Debug, Clone)]
struct CandidateSub {
    source: SubSource,
    id: String,
    title: String,
    score: i32,
}

#[derive(Debug, Default)]
struct LangBuckets {
    by_lang: HashMap<LangCode, Vec<CandidateSub>>,
}

impl LangBuckets {
    fn push(&mut self, lang: LangCode, cand: CandidateSub) {
        self.by_lang.entry(lang).or_default().push(cand);
    }

    fn get(&self, lang: LangCode) -> &[CandidateSub] {
        self.by_lang.get(&lang).map_or(&[], Vec::as_slice)
    }

    fn is_empty_for(&self, lang: LangCode) -> bool {
        self.get(lang).is_empty()
    }

    fn extend(&mut self, other: Self) {
        for (lang, list) in other.by_lang {
            self.by_lang.entry(lang).or_default().extend(list);
        }
    }
}

#[derive(Debug, Deserialize)]
struct StremioSubResponse {
    #[serde(default)]
    subtitles: Vec<StremioSub>,
}

#[derive(Debug, Deserialize)]
struct StremioSub {
    #[serde(default)]
    lang: String,
    #[serde(default)]
    sub_id: Option<u64>,
    #[serde(default)]
    url: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default, rename = "subtitleFileName")]
    subtitle_file_name: Option<String>,
    #[serde(default)]
    from_trusted: bool,
    #[serde(default)]
    ai_translated: bool,
    #[serde(default)]
    moviehash: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OscomSearchResponse {
    #[serde(default)]
    data: Vec<OscomItem>,
}

#[derive(Debug, Deserialize)]
struct OscomItem {
    attributes: OscomAttrs,
}

#[derive(Debug, Deserialize)]
struct OscomAttrs {
    #[serde(default)]
    language: String,
    #[serde(default)]
    release: Option<String>,
    #[serde(default)]
    from_trusted: Option<bool>,
    #[serde(default)]
    ai_translated: Option<bool>,
    #[serde(default)]
    download_count: Option<i64>,
    #[serde(default)]
    files: Vec<OscomFile>,
}

#[derive(Debug, Deserialize)]
struct OscomFile {
    file_id: u64,
    #[serde(default)]
    file_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OscomLoginResponse {
    token: String,
}

#[derive(Debug, Deserialize)]
struct OscomDownloadResponse {
    link: String,
}

#[derive(Debug, Deserialize)]
struct SubdlSearchResponse {
    #[serde(default)]
    subtitles: Vec<SubdlItem>,
}

#[derive(Debug, Deserialize)]
struct SubdlItem {
    #[serde(default)]
    url: String,
    #[serde(default)]
    release_name: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    hi: bool,
    #[serde(default)]
    full_season: bool,
}

#[derive(Debug, Deserialize)]
struct SubsourceMovieSearchResponse {
    #[serde(default)]
    data: Vec<SubsourceMovie>,
}

#[derive(Debug, Deserialize)]
struct SubsourceMovie {
    #[serde(rename = "movieId")]
    movie_id: Option<u64>,
    id: Option<u64>,
    #[serde(default, rename = "imdbId")]
    imdb_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SubsourceSubsResponse {
    #[serde(default)]
    data: Vec<SubsourceSub>,
}

#[derive(Debug, Deserialize)]
struct SubsourceSub {
    #[serde(rename = "subtitleId")]
    subtitle_id: Option<u64>,
    id: Option<u64>,
    #[serde(default)]
    language: String,
    #[serde(default, rename = "releaseInfo")]
    release_info: Vec<String>,
    #[serde(default, rename = "hearingImpaired")]
    hearing_impaired: bool,
    #[serde(default)]
    downloads: i64,
}

#[derive(Debug, Serialize)]
struct BehaviorHints {
    configurable: bool,
    #[serde(rename = "configurationRequired")]
    configuration_required: bool,
}

#[derive(Debug, Serialize)]
struct Manifest {
    id: String,
    version: &'static str,
    name: String,
    description: String,
    resources: &'static [&'static str],
    types: &'static [&'static str],
    #[serde(rename = "idPrefixes")]
    id_prefixes: &'static [&'static str],
    catalogs: &'static [serde_json::Value],
    #[serde(rename = "behaviorHints")]
    behavior_hints: BehaviorHints,
}

#[derive(Debug, Serialize)]
struct SubtitleEntry {
    id: String,
    url: String,
    lang: &'static str,
    label: String,
}

#[derive(Debug, Serialize)]
struct SubtitlesResponse {
    subtitles: Vec<SubtitleEntry>,
}

fn resolve_public_base(state: &AppState, headers: &HeaderMap) -> String {
    if let Some(ref configured) = state.public_base {
        return configured.clone();
    }
    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .filter(|p| matches!(*p, "http" | "https"))
        .unwrap_or("http");
    if let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok())
        && is_allowed_host(host, &state.access)
    {
        return format!("{proto}://{host}");
    }
    "http://127.0.0.1:8891".to_string()
}

async fn health() -> &'static str {
    "ok"
}

async fn configure_page() -> impl IntoResponse {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'; frame-ancestors 'none'",
        ),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    (headers, Html(CONFIGURE_HTML))
}

async fn manifest(State(state): State<AppState>) -> Json<Manifest> {
    let prefs = state.prefs.read().await;
    let desc_tags = prefs
        .stremio_combos
        .iter()
        .map(LangCombo::label_tag)
        .collect::<Vec<_>>()
        .join(" + ");
    Json(Manifest {
        id: state.addon_id.clone(),
        version: env!("CARGO_PKG_VERSION"),
        name: state.addon_name.clone(),
        description: format!(
            "Self-hosted anti-flicker multi-language subtitles ({desc_tags}, customizable 2-3 languages)"
        ),
        resources: &["subtitles"],
        types: &["movie", "series"],
        id_prefixes: &["tt"],
        catalogs: &[],
        behavior_hints: BehaviorHints {
            configurable: true,
            configuration_required: false,
        },
    })
}

async fn custom_manifest(
    State(state): State<AppState>,
    Path(langs_raw): Path<String>,
) -> impl IntoResponse {
    let Some(combos) = LangCombo::parse_list(&langs_raw) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid language combos (use e.g. en+ar,fi+ar or fi+en+ar)" })),
        )
            .into_response();
    };
    let slug = langs::format_combo_list(&combos);
    let desc_tags = combos
        .iter()
        .map(LangCombo::label_tag)
        .collect::<Vec<_>>()
        .join(" + ");
    let id_slug: String = slug
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '.' })
        .collect();
    Json(Manifest {
        id: format!("{}.{id_slug}", state.addon_id),
        version: env!("CARGO_PKG_VERSION"),
        name: format!("{} ({desc_tags})", state.addon_name),
        description: format!("Self-hosted anti-flicker multi-language subtitles ({desc_tags})"),
        resources: &["subtitles"],
        types: &["movie", "series"],
        id_prefixes: &["tt"],
        catalogs: &[],
        behavior_hints: BehaviorHints {
            configurable: true,
            configuration_required: false,
        },
    })
    .into_response()
}

fn sanitize_id_part(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '-'))
        .collect()
}

fn is_safe_sub_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id.bytes().all(|b| b.is_ascii_digit() || b == b'-')
        && !id.starts_with('-')
        && !id.ends_with('-')
}

fn validate_media_type(media_type: &str) -> Option<&'static str> {
    match media_type {
        "movie" => Some("movie"),
        "series" => Some("series"),
        _ => None,
    }
}

fn parse_strem_file_id(url: &str) -> Option<String> {
    let tail = url.rsplit('/').next()?;
    let id = tail.parse::<u64>().ok()?;
    Some(id.to_string())
}

fn parse_subdl_id(raw_url: &str) -> Option<String> {
    let without_query = raw_url.split('?').next()?;
    let tail = without_query.rsplit('/').next()?;
    let stem = tail.strip_suffix(".zip").unwrap_or(tail);
    if is_safe_sub_id(stem) {
        Some(stem.to_string())
    } else {
        None
    }
}

fn parse_imdb_parts(clean_id: &str) -> Option<(String, u64, Option<u32>, Option<u32>)> {
    let mut parts = clean_id.split(':');
    let imdb_full = parts.next()?.to_string();
    let imdb_str = imdb_full.strip_prefix("tt")?;
    let imdb_num = imdb_str.parse::<u64>().ok()?;
    let season = parts.next().and_then(|s| s.parse::<u32>().ok());
    let episode = parts.next().and_then(|e| e.parse::<u32>().ok());
    Some((imdb_full, imdb_num, season, episode))
}

fn extract_subtitle_bytes(raw: Vec<u8>) -> Option<Vec<u8>> {
    if raw.len() < 4 || &raw[..4] != b"PK\x03\x04" {
        return Some(raw);
    }
    if raw.len() > MAX_ZIP_BYTES {
        return None;
    }
    let cursor = Cursor::new(raw);
    let mut archive = zip::ZipArchive::new(cursor).ok()?;
    let mut best: Option<(u8, u64, usize)> = None;

    for i in 0..archive.len() {
        let Ok(file) = archive.by_index(i) else {
            continue;
        };
        if file.is_dir() {
            continue;
        }
        let Ok(name) = file.name() else {
            continue;
        };
        if name.contains("__MACOSX") || name.starts_with('.') {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        let prio = if lower.ends_with(".srt") {
            2
        } else if lower.ends_with(".vtt") {
            1
        } else {
            continue;
        };
        let sz = file.size();
        if sz == 0 || sz > MAX_SUB_ENTRY_BYTES {
            continue;
        }
        let better = match best {
            None => true,
            Some((bp, bsz, _)) => (prio, sz) > (bp, bsz),
        };
        if better {
            best = Some((prio, sz, i));
        }
    }

    let (_, _, best_idx) = best?;
    let file = archive.by_index(best_idx).ok()?;
    let mut out = Vec::new();
    let mut limited = file.take(MAX_SUB_ENTRY_BYTES + 1);
    limited.read_to_end(&mut out).ok()?;
    if out.is_empty() || out.len() as u64 > MAX_SUB_ENTRY_BYTES {
        return None;
    }
    Some(out)
}

async fn fetch_v3p_candidates(
    state: &AppState,
    mtype: &str,
    clean_id: &str,
    safe_extra: Option<&str>,
    wanted: &HashSet<LangCode>,
) -> LangBuckets {
    if let Some(failed_at) = *state.v3p_failed_at.read().await
        && failed_at.elapsed() < V3P_BACKOFF
    {
        return LangBuckets::default();
    }
    let mut langs_sorted: Vec<&'static str> = wanted.iter().map(|l| l.iso1()).collect();
    langs_sorted.sort_unstable();
    let lang_seg = langs_sorted.join("%7C");
    let base =
        format!("{V3P_HOST}/{lang_seg}/ai-translated%3Dtrue%7Cfrom%3Dall%7Cauto-adjustment%3Dtrue");
    let url = match safe_extra {
        Some(ex) if !ex.is_empty() => format!("{base}/subtitles/{mtype}/{clean_id}/{ex}.json"),
        _ => format!("{base}/subtitles/{mtype}/{clean_id}.json"),
    };
    let Ok(resp) = state
        .client
        .get(&url)
        .timeout(V3P_SEARCH_TIMEOUT)
        .send()
        .await
    else {
        *state.v3p_failed_at.write().await = Some(Instant::now());
        return LangBuckets::default();
    };
    if !resp.status().is_success() {
        *state.v3p_failed_at.write().await = Some(Instant::now());
        return LangBuckets::default();
    }
    let Ok(parsed) = resp.json::<StremioSubResponse>().await else {
        *state.v3p_failed_at.write().await = Some(Instant::now());
        return LangBuckets::default();
    };
    *state.v3p_failed_at.write().await = None;
    let mut out = LangBuckets::default();
    for s in parsed.subtitles {
        let Some(sub_id) = s.sub_id else { continue };
        let Some(lang) = LangCode::parse(&s.lang) else {
            continue;
        };
        if !wanted.contains(&lang) {
            continue;
        }
        let mut score = 20;
        if s.moviehash.as_deref().is_some_and(|h| !h.is_empty()) {
            score += 30;
        }
        if s.from_trusted {
            score += 15;
        }
        if !s.ai_translated {
            score += 10;
        }
        out.push(
            lang,
            CandidateSub {
                source: SubSource::V3p,
                id: sub_id.to_string(),
                title: s.title.unwrap_or_default(),
                score,
            },
        );
    }
    out
}

async fn fetch_strem_v3_candidates(
    client: &reqwest::Client,
    mtype: &str,
    clean_id: &str,
    safe_extra: Option<&str>,
    wanted: &HashSet<LangCode>,
) -> LangBuckets {
    let url = match safe_extra {
        Some(ex) if !ex.is_empty() => {
            format!("{STREM_V3_BASE}/subtitles/{mtype}/{clean_id}/{ex}.json")
        }
        _ => format!("{STREM_V3_BASE}/subtitles/{mtype}/{clean_id}.json"),
    };
    let Ok(resp) = client.get(&url).timeout(SEARCH_TIMEOUT).send().await else {
        return LangBuckets::default();
    };
    if !resp.status().is_success() {
        return LangBuckets::default();
    }
    let Ok(parsed) = resp.json::<StremioSubResponse>().await else {
        return LangBuckets::default();
    };
    let mut out = LangBuckets::default();
    for s in parsed.subtitles {
        if !s.url.starts_with("https://subs5.strem.io/") {
            continue;
        }
        let Some(lang) = LangCode::parse(&s.lang) else {
            continue;
        };
        if !wanted.contains(&lang) {
            continue;
        }
        let Some(file_id) = parse_strem_file_id(&s.url) else {
            continue;
        };
        out.push(
            lang,
            CandidateSub {
                source: SubSource::Strem,
                id: file_id,
                title: s.subtitle_file_name.or(s.title).unwrap_or_default(),
                score: 120,
            },
        );
    }
    out
}

async fn fetch_oscom_candidates(
    state: &AppState,
    mtype: &str,
    clean_id: &str,
    wanted: &HashSet<LangCode>,
) -> LangBuckets {
    let Some(creds) = &state.oscom else {
        return LangBuckets::default();
    };
    let Some((_, imdb_num, season, episode)) = parse_imdb_parts(clean_id) else {
        return LangBuckets::default();
    };
    let mut langs_csv: Vec<&'static str> = wanted.iter().map(|l| l.iso1()).collect();
    langs_csv.sort_unstable();
    let langs_q = langs_csv.join(",");
    let url = if mtype == "series"
        && let (Some(s), Some(e)) = (season, episode)
    {
        format!(
            "{OSCOM_BASE}/subtitles?parent_imdb_id={imdb_num}&season_number={s}&episode_number={e}&languages={langs_q}"
        )
    } else {
        format!("{OSCOM_BASE}/subtitles?imdb_id={imdb_num}&languages={langs_q}")
    };

    let Ok(resp) = state
        .client
        .get(&url)
        .header("Api-Key", &creds.api_key)
        .timeout(SEARCH_TIMEOUT)
        .send()
        .await
    else {
        return LangBuckets::default();
    };
    if !resp.status().is_success() {
        return LangBuckets::default();
    }
    let Ok(parsed) = resp.json::<OscomSearchResponse>().await else {
        return LangBuckets::default();
    };
    let mut out = LangBuckets::default();
    for item in parsed.data {
        let Some(file) = item.attributes.files.first() else {
            continue;
        };
        let Some(lang) = LangCode::parse(&item.attributes.language) else {
            continue;
        };
        if !wanted.contains(&lang) {
            continue;
        }
        let mut score = 20;
        if item.attributes.from_trusted.unwrap_or(false) {
            score += 30;
        }
        if !item.attributes.ai_translated.unwrap_or(false) {
            score += 20;
        }
        if item.attributes.download_count.unwrap_or(0) > 10 {
            score += 10;
        }
        let title = item
            .attributes
            .release
            .or_else(|| file.file_name.clone())
            .unwrap_or_default();
        out.push(
            lang,
            CandidateSub {
                source: SubSource::Oscom,
                id: file.file_id.to_string(),
                title,
                score,
            },
        );
    }
    out
}

async fn fetch_subdl_candidates(
    state: &AppState,
    mtype: &str,
    clean_id: &str,
    wanted: &HashSet<LangCode>,
) -> LangBuckets {
    let Some(api_key) = &state.subdl_api_key else {
        return LangBuckets::default();
    };
    let Some((imdb_full, _, season, episode)) = parse_imdb_parts(clean_id) else {
        return LangBuckets::default();
    };
    let mut langs_up: Vec<String> = wanted
        .iter()
        .map(|l| l.iso1().to_ascii_uppercase())
        .collect();
    langs_up.sort_unstable();
    let mut params: Vec<(&str, String)> = vec![
        ("api_key", api_key.clone()),
        ("imdb_id", imdb_full),
        ("languages", langs_up.join(",")),
    ];
    if mtype == "series" {
        params.push(("type", "tv".to_string()));
        if let Some(s) = season {
            params.push(("season_number", s.to_string()));
        }
        if let Some(e) = episode {
            params.push(("episode_number", e.to_string()));
        }
    } else {
        params.push(("type", "movie".to_string()));
    }

    let Ok(resp) = state
        .client
        .get(format!("{SUBDL_API_BASE}/subtitles"))
        .query(&params)
        .timeout(SEARCH_TIMEOUT)
        .send()
        .await
    else {
        return LangBuckets::default();
    };
    if !resp.status().is_success() {
        return LangBuckets::default();
    }
    let Ok(parsed) = resp.json::<SubdlSearchResponse>().await else {
        return LangBuckets::default();
    };

    let mut out = LangBuckets::default();
    for item in parsed.subtitles {
        if mtype == "series" && item.full_season {
            continue;
        }
        let Some(sub_id) = parse_subdl_id(&item.url) else {
            continue;
        };
        let code = item
            .language
            .as_deref()
            .or(item.lang.as_deref())
            .unwrap_or("");
        let Some(lang) = LangCode::parse(code) else {
            continue;
        };
        if !wanted.contains(&lang) {
            continue;
        }
        let mut score = 35;
        if !item.hi {
            score += 10;
        }
        let title = item.release_name.or(item.name).unwrap_or_default();
        out.push(
            lang,
            CandidateSub {
                source: SubSource::Subdl,
                id: sub_id,
                title,
                score,
            },
        );
    }
    out
}

async fn fetch_subsource_candidates(
    state: &AppState,
    mtype: &str,
    clean_id: &str,
    wanted: &HashSet<LangCode>,
) -> LangBuckets {
    let Some(api_key) = &state.subsource_api_key else {
        return LangBuckets::default();
    };
    let Some((imdb_full, _, season, episode)) = parse_imdb_parts(clean_id) else {
        return LangBuckets::default();
    };

    let Ok(search_resp) = state
        .client
        .get(format!("{SUBSOURCE_API_BASE}/movies/search"))
        .query(&[("searchType", "imdb"), ("imdb", imdb_full.as_str())])
        .header("X-API-Key", api_key)
        .timeout(SEARCH_TIMEOUT)
        .send()
        .await
    else {
        return LangBuckets::default();
    };
    if !search_resp.status().is_success() {
        return LangBuckets::default();
    }
    let Ok(search_parsed) = search_resp.json::<SubsourceMovieSearchResponse>().await else {
        return LangBuckets::default();
    };

    let Some(movie) = search_parsed
        .data
        .iter()
        .find(|m| m.imdb_id.as_deref() == Some(imdb_full.as_str()))
        .or_else(|| search_parsed.data.first())
    else {
        return LangBuckets::default();
    };
    let Some(movie_id) = movie.movie_id.or(movie.id) else {
        return LangBuckets::default();
    };

    let mut subsrc_langs: Vec<&'static str> = wanted.iter().map(|l| l.subsource_name()).collect();
    subsrc_langs.sort_unstable();
    let Ok(subs_resp) = state
        .client
        .get(format!("{SUBSOURCE_API_BASE}/subtitles"))
        .query(&[
            ("movieId", movie_id.to_string()),
            ("language", subsrc_langs.join(",")),
        ])
        .header("X-API-Key", api_key)
        .timeout(SEARCH_TIMEOUT)
        .send()
        .await
    else {
        return LangBuckets::default();
    };
    if !subs_resp.status().is_success() {
        return LangBuckets::default();
    }
    let Ok(subs_parsed) = subs_resp.json::<SubsourceSubsResponse>().await else {
        return LangBuckets::default();
    };

    let ep_tag = if mtype == "series"
        && let (Some(s), Some(e)) = (season, episode)
    {
        Some(format!("s{s:02}e{e:02}"))
    } else {
        None
    };

    let mut out = LangBuckets::default();
    for item in subs_parsed.data {
        let Some(sub_id) = item.subtitle_id.or(item.id) else {
            continue;
        };
        let Some(lang) = LangCode::parse(&item.language) else {
            continue;
        };
        if !wanted.contains(&lang) {
            continue;
        }
        if let Some(tag) = &ep_tag {
            let matches_ep = item
                .release_info
                .iter()
                .any(|r| r.to_ascii_lowercase().contains(tag));
            if !matches_ep {
                continue;
            }
        }
        let mut score = 35;
        if !item.hearing_impaired {
            score += 10;
        }
        if item.downloads > 20 {
            score += 10;
        }
        let title = item.release_info.into_iter().next().unwrap_or_default();
        out.push(
            lang,
            CandidateSub {
                source: SubSource::Subsource,
                id: sub_id.to_string(),
                title,
                score,
            },
        );
    }
    out
}

async fn get_oscom_jwt(state: &AppState) -> Option<String> {
    let creds = state.oscom.as_ref()?;
    {
        let guard = state.oscom_token.read().await;
        if let Some((ts, tok)) = &guard.token
            && ts.elapsed() < Duration::from_secs(20 * 3600)
        {
            return Some(tok.clone());
        }
    }
    let body = serde_json::json!({
        "username": creds.username,
        "password": creds.password,
    });
    let resp = state
        .client
        .post(format!("{OSCOM_BASE}/login"))
        .header("Api-Key", &creds.api_key)
        .header("Accept", "application/json")
        .json(&body)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let login: OscomLoginResponse = resp.json().await.ok()?;
    let mut guard = state.oscom_token.write().await;
    guard.token = Some((Instant::now(), login.token.clone()));
    Some(login.token)
}

fn is_valid_subtitle_bytes_for_lang(bytes: &[u8], lang: LangCode) -> bool {
    if bytes.is_empty() {
        return false;
    }
    let text = merger::decode_bytes_for_lang(bytes, lang);
    if text.to_ascii_lowercase().contains("error getting sub") {
        return false;
    }
    !merger::parse_subtitles(&text, true).is_empty()
}

async fn fetch_single_sub_bytes(
    state: &AppState,
    src: SubSource,
    id: &str,
    lang: LangCode,
) -> Option<Vec<u8>> {
    if !is_safe_sub_id(id) {
        return None;
    }
    let lang_code = lang.iso1();
    let disk_path = state
        .cache_dir
        .join(format!("{}_{}_{}.sub", src.as_str(), lang_code, id));
    if let Ok(bytes) = tokio::fs::read(&disk_path).await {
        if is_valid_subtitle_bytes_for_lang(&bytes, lang) {
            return Some(bytes);
        }
        let _ = tokio::fs::remove_file(&disk_path).await;
    }

    let raw_bytes = match src {
        SubSource::V3p => {
            let url = format!(
                "https://opensubtitles.stremio.homes/sub.vtt/?lang_code={lang_code}&sub_id={id}"
            );
            fetch_with_retry(&state.client, &url, None).await?
        }
        SubSource::Strem => {
            let url = format!(
                "https://subs5.strem.io/en/download/subencoding-stremio-utf8/src-api/file/{id}"
            );
            fetch_with_retry(&state.client, &url, None).await?
        }
        SubSource::Oscom => {
            let creds = state.oscom.as_ref()?;
            let file_id = id.parse::<u64>().ok()?;
            let jwt = get_oscom_jwt(state).await?;
            let dl_resp = state
                .client
                .post(format!("{OSCOM_BASE}/download"))
                .header("Api-Key", &creds.api_key)
                .header("Authorization", format!("Bearer {jwt}"))
                .header("Accept", "application/json")
                .json(&serde_json::json!({ "file_id": file_id }))
                .timeout(Duration::from_secs(12))
                .send()
                .await
                .ok()?;
            if !dl_resp.status().is_success() {
                return None;
            }
            let dl: OscomDownloadResponse = dl_resp.json().await.ok()?;
            fetch_with_retry(&state.client, &dl.link, None).await?
        }
        SubSource::Subdl => {
            let api_key = state.subdl_api_key.as_deref()?;
            let url = format!("{SUBDL_DL_BASE}/subtitle/{id}.zip?api_key={api_key}");
            fetch_with_retry(&state.client, &url, None).await?
        }
        SubSource::Subsource => {
            let api_key = state.subsource_api_key.as_deref()?;
            let url = format!("{SUBSOURCE_API_BASE}/subtitles/{id}/download");
            fetch_with_retry(&state.client, &url, Some(("X-API-Key", api_key))).await?
        }
    };

    let bytes = extract_subtitle_bytes(raw_bytes)?;
    if !is_valid_subtitle_bytes_for_lang(&bytes, lang) {
        return None;
    }

    let _ = tokio::fs::create_dir_all(&state.cache_dir).await;
    let tmp_path = state
        .cache_dir
        .join(format!(".{}_{}_{}.tmp", src.as_str(), lang_code, id));
    if tokio::fs::write(&tmp_path, &bytes).await.is_ok() {
        let _ = tokio::fs::rename(&tmp_path, &disk_path).await;
    }
    Some(bytes)
}

async fn fetch_with_retry(
    client: &reqwest::Client,
    url: &str,
    extra_header: Option<(&str, &str)>,
) -> Option<Vec<u8>> {
    for attempt in 0..2 {
        let mut req = client.get(url).timeout(Duration::from_secs(12));
        if let Some((k, v)) = extra_header {
            req = req.header(k, v);
        }
        if let Ok(resp) = req.send().await
            && resp.status().is_success()
            && let Ok(b) = resp.bytes().await
            && !b.is_empty()
        {
            return Some(b.to_vec());
        }
        if attempt == 0 {
            tokio::time::sleep(Duration::from_millis(350)).await;
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VideoSourceTier {
    BluRay,
    Web,
    Rip,
}

fn detect_source_tier(s: &str) -> Option<VideoSourceTier> {
    let lower = s.to_ascii_lowercase();
    if lower.contains("remux")
        || lower.contains("bluray")
        || lower.contains("blu-ray")
        || lower.contains("bdrip")
        || lower.contains("brrip")
        || lower.contains("bdmux")
    {
        Some(VideoSourceTier::BluRay)
    } else if lower.contains("web-dl")
        || lower.contains("webdl")
        || lower.contains("webrip")
        || lower.contains("web.")
        || lower.contains(".web.")
        || lower.contains("hmax")
        || lower.contains("nf.")
        || lower.contains("amzn")
        || lower.contains("dsnp")
    {
        Some(VideoSourceTier::Web)
    } else if lower.contains("hdrip") || lower.contains("dvdrip") || lower.contains("hdtv") {
        Some(VideoSourceTier::Rip)
    } else {
        None
    }
}

fn extract_video_filename_hint(extra: Option<&str>) -> Option<String> {
    let raw = extra?;
    for part in raw.split('&') {
        if let Some(val) = part.strip_prefix("filename=") {
            let mut out = String::with_capacity(val.len());
            let bytes = val.as_bytes();
            let mut i = 0;
            while i < bytes.len() {
                if bytes[i] == b'%'
                    && i + 2 < bytes.len()
                    && let Ok(hex_s) = std::str::from_utf8(&bytes[i + 1..i + 3])
                    && let Ok(byte) = u8::from_str_radix(hex_s, 16)
                {
                    if byte.is_ascii() {
                        out.push(byte as char);
                    }
                    i += 3;
                    continue;
                }
                out.push(bytes[i] as char);
                i += 1;
            }
            if !out.is_empty() {
                return Some(out);
            }
        }
    }
    None
}

fn extract_release_group(filename: &str) -> Option<String> {
    let stem = filename
        .strip_suffix(".mkv")
        .or_else(|| filename.strip_suffix(".mp4"))
        .or_else(|| filename.strip_suffix(".avi"))
        .unwrap_or(filename);
    let tail = stem.rsplit('-').next()?;
    let clean: String = tail
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    if clean.len() >= 2 && clean.len() <= 20 && !clean.chars().all(|c| c.is_ascii_digit()) {
        Some(clean)
    } else {
        None
    }
}

fn apply_video_release_scoring(list: &mut [CandidateSub], filename_hint: Option<&str>) {
    let video_tier = filename_hint.and_then(detect_source_tier);
    let video_group = filename_hint.and_then(extract_release_group);
    let high_def_video = matches!(
        video_tier,
        Some(VideoSourceTier::BluRay | VideoSourceTier::Web)
    );

    for cand in list.iter_mut() {
        let lower = cand.title.to_ascii_lowercase();
        if let Some(vtier) = video_tier {
            match detect_source_tier(&lower) {
                Some(ctier) if ctier == vtier => cand.score += 60,
                Some(VideoSourceTier::BluRay) if vtier == VideoSourceTier::Web => cand.score += 15,
                Some(VideoSourceTier::Web) if vtier == VideoSourceTier::BluRay => cand.score += 15,
                Some(VideoSourceTier::Rip) if high_def_video => cand.score -= 30,
                _ => {}
            }
        }
        if let Some(ref grp) = video_group
            && lower.contains(grp.as_str())
        {
            cand.score += 80;
        }
        if high_def_video
            && (lower.contains("pal")
                || lower.contains("25fps")
                || lower.contains("microdvd")
                || lower.contains("hdcam")
                || lower.contains("camrip"))
        {
            cand.score -= 60;
        }
    }
}

fn build_combo_entries(
    public_base: &str,
    combo: &LangCombo,
    buckets: &LangBuckets,
    limit: usize,
    is_fallback: bool,
) -> Vec<SubtitleEntry> {
    let lists: Vec<&[CandidateSub]> = combo.0.iter().map(|&l| buckets.get(l)).collect();
    let count = lists
        .iter()
        .map(|v| v.len())
        .min()
        .unwrap_or(0)
        .min(limit.clamp(1, MAX_PAIRS));
    if count == 0 {
        return Vec::new();
    }

    let tag = if is_fallback {
        format!("{} (fallback)", combo.label_tag())
    } else {
        combo.label_tag()
    };
    let id_prefix = format!(
        "{}-{}",
        if combo.0.len() == 3 { "triple" } else { "dual" },
        combo
            .0
            .iter()
            .map(|l| l.iso1())
            .collect::<Vec<_>>()
            .join("-")
    );

    let mut entries = Vec::with_capacity(count);
    for idx in 0..count {
        let picked: Vec<(LangCode, &CandidateSub)> = combo
            .0
            .iter()
            .zip(lists.iter())
            .map(|(&l, list)| (l, &list[idx]))
            .collect();
        let short_title: String = picked[0].1.title.chars().take(36).collect();
        let label = if short_title.is_empty() {
            format!("{tag} #{}", idx + 1)
        } else {
            format!("{tag} #{} · {}", idx + 1, short_title)
        };
        let ids_part = picked
            .iter()
            .map(|(_, c)| c.id.as_str())
            .collect::<Vec<_>>()
            .join("-");
        let spec = picked
            .iter()
            .map(|(l, c)| format!("{}:{}:{}", l.iso1(), c.source.as_str(), c.id))
            .collect::<Vec<_>>()
            .join("+");
        entries.push(SubtitleEntry {
            id: format!("{id_prefix}-{}-{ids_part}", idx + 1),
            url: format!("{public_base}/merge-multi/{spec}.srt"),
            lang: combo.stremio_lang_code(),
            label,
        });
    }
    entries
}

async fn subtitles_simple(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((media_type, id_json)): Path<(String, String)>,
) -> impl IntoResponse {
    let prefs = state.prefs.read().await.clone();
    let public_base = resolve_public_base(&state, &headers);
    fetch_subtitles_for_combos(
        state,
        public_base,
        prefs.stremio_combos,
        prefs.fallback_combo,
        prefs.stremio_pairs_per_combo,
        media_type,
        id_json,
        None,
    )
    .await
}

async fn subtitles_extra(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((media_type, id, extra_json)): Path<(String, String, String)>,
) -> impl IntoResponse {
    let prefs = state.prefs.read().await.clone();
    let public_base = resolve_public_base(&state, &headers);
    fetch_subtitles_for_combos(
        state,
        public_base,
        prefs.stremio_combos,
        prefs.fallback_combo,
        prefs.stremio_pairs_per_combo,
        media_type,
        id,
        Some(extra_json),
    )
    .await
}

async fn custom_subtitles_simple(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((langs_raw, media_type, id_json)): Path<(String, String, String)>,
) -> impl IntoResponse {
    let Some(combos) = LangCombo::parse_list(&langs_raw) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(SubtitlesResponse { subtitles: vec![] }),
        );
    };
    let fallback = state.prefs.read().await.fallback_combo.clone();
    let public_base = resolve_public_base(&state, &headers);
    let limit = if combos.len() == 1 { MAX_PAIRS } else { 3 };
    fetch_subtitles_for_combos(
        state,
        public_base,
        combos,
        fallback,
        limit,
        media_type,
        id_json,
        None,
    )
    .await
}

async fn custom_subtitles_extra(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((langs_raw, media_type, id, extra_json)): Path<(String, String, String, String)>,
) -> impl IntoResponse {
    let Some(combos) = LangCombo::parse_list(&langs_raw) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(SubtitlesResponse { subtitles: vec![] }),
        );
    };
    let fallback = state.prefs.read().await.fallback_combo.clone();
    let public_base = resolve_public_base(&state, &headers);
    let limit = if combos.len() == 1 { MAX_PAIRS } else { 3 };
    fetch_subtitles_for_combos(
        state,
        public_base,
        combos,
        fallback,
        limit,
        media_type,
        id,
        Some(extra_json),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn fetch_subtitles_for_combos(
    state: AppState,
    public_base: String,
    combos: Vec<LangCombo>,
    fallback_combo: Option<LangCombo>,
    pairs_per_combo: usize,
    media_type: String,
    id_part: String,
    extra_part: Option<String>,
) -> (StatusCode, Json<SubtitlesResponse>) {
    let Some(mtype) = validate_media_type(&media_type) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(SubtitlesResponse { subtitles: vec![] }),
        );
    };

    let clean_id = sanitize_id_part(id_part.strip_suffix(".json").unwrap_or(&id_part));
    if !clean_id.starts_with("tt") || clean_id.len() > 32 {
        return (
            StatusCode::OK,
            Json(SubtitlesResponse { subtitles: vec![] }),
        );
    }

    let safe_extra: Option<String> = extra_part.map(|extra| {
        extra
            .strip_suffix(".json")
            .unwrap_or(&extra)
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '=' | '&' | '.' | '_' | '-' | '%'))
            .take(256)
            .collect()
    });

    let mut wanted: HashSet<LangCode> = combos.iter().flat_map(|c| c.0.iter().copied()).collect();
    if let Some(ref fb) = fallback_combo {
        wanted.extend(fb.0.iter().copied());
    }

    let (mut buckets, strem_buckets) = tokio::join!(
        fetch_v3p_candidates(&state, mtype, &clean_id, safe_extra.as_deref(), &wanted),
        fetch_strem_v3_candidates(
            &state.client,
            mtype,
            &clean_id,
            safe_extra.as_deref(),
            &wanted
        )
    );
    buckets.extend(strem_buckets);

    let missing: HashSet<LangCode> = wanted
        .iter()
        .copied()
        .filter(|&l| buckets.is_empty_for(l))
        .collect();
    if !missing.is_empty() {
        let (os_b, subdl_b, subsrc_b) = tokio::join!(
            fetch_oscom_candidates(&state, mtype, &clean_id, &missing),
            fetch_subdl_candidates(&state, mtype, &clean_id, &missing),
            fetch_subsource_candidates(&state, mtype, &clean_id, &missing),
        );
        for extra in [os_b, subdl_b, subsrc_b] {
            for (lang, list) in extra.by_lang {
                if missing.contains(&lang) {
                    buckets.by_lang.entry(lang).or_default().extend(list);
                }
            }
        }
    }

    let filename_hint = extract_video_filename_hint(safe_extra.as_deref());
    for list in buckets.by_lang.values_mut() {
        apply_video_release_scoring(list, filename_hint.as_deref());
        list.sort_by_key(|s| -s.score);
    }

    let mut entries = Vec::new();
    let per_combo = pairs_per_combo.clamp(1, MAX_PAIRS);
    for combo in &combos {
        entries.extend(build_combo_entries(
            &public_base,
            combo,
            &buckets,
            per_combo,
            false,
        ));
    }

    if entries.is_empty()
        && let Some(ref fb) = fallback_combo
    {
        entries.extend(build_combo_entries(
            &public_base,
            fb,
            &buckets,
            per_combo,
            true,
        ));
    }

    (
        StatusCode::OK,
        Json(SubtitlesResponse { subtitles: entries }),
    )
}

fn parse_merge_multi_spec(raw: &str) -> Option<Vec<MergeTrackKey>> {
    let body = raw.strip_suffix(".srt")?;
    let mut tracks = Vec::new();
    for part in body.split('+') {
        let mut iter = part.split(':');
        let lang_s = iter.next()?;
        let src_s = iter.next()?;
        let id_s = iter.next()?;
        if iter.next().is_some() {
            return None;
        }
        let lang = LangCode::parse(lang_s)?;
        let src = SubSource::parse(src_s)?;
        if !is_safe_sub_id(id_s) {
            return None;
        }
        tracks.push((lang, src, id_s.to_string()));
    }
    if !(2..=3).contains(&tracks.len()) {
        return None;
    }
    let uniq: HashSet<LangCode> = tracks.iter().map(|(l, _, _)| *l).collect();
    if uniq.len() != tracks.len() {
        return None;
    }
    Some(tracks)
}

#[derive(Debug, Deserialize, Default)]
struct MergeQuery {
    styled: Option<String>,
}

fn parse_styled_override(raw: Option<&str>, default_val: bool) -> bool {
    match raw.map(str::trim) {
        Some("1" | "true" | "TRUE" | "yes") => true,
        Some("0" | "false" | "FALSE" | "no") => false,
        _ => default_val,
    }
}

async fn merge_srt_multi(
    State(state): State<AppState>,
    Path(spec): Path<String>,
    Query(q): Query<MergeQuery>,
) -> impl IntoResponse {
    let Some(tracks) = parse_merge_multi_spec(&spec) else {
        return (StatusCode::BAD_REQUEST, HeaderMap::new(), String::new());
    };
    do_merge(state, tracks, q.styled.as_deref()).await
}

async fn do_merge(
    state: AppState,
    tracks: Vec<MergeTrackKey>,
    styled_override: Option<&str>,
) -> (StatusCode, HeaderMap, String) {
    if !(2..=3).contains(&tracks.len()) {
        return (StatusCode::BAD_REQUEST, HeaderMap::new(), String::new());
    }
    let style = state.prefs.read().await.style.clone();
    let styled_html = parse_styled_override(styled_override, style.stremio_styled_html);
    let cache_key: CacheKey = (
        tracks.clone(),
        format!("{}:s{}", style.fingerprint(), u8::from(styled_html)),
    );
    {
        let cache = state.cache.read().await;
        if let Some((ts, cached)) = cache.get(&cache_key)
            && ts.elapsed() < CACHE_TTL
        {
            return srt_response(cached.clone());
        }
    }

    let mut fetched: Vec<(LangCode, Vec<u8>)> = Vec::with_capacity(tracks.len());
    if tracks.len() == 2 {
        let (a, b) = tokio::join!(
            fetch_single_sub_bytes(&state, tracks[0].1, &tracks[0].2, tracks[0].0),
            fetch_single_sub_bytes(&state, tracks[1].1, &tracks[1].2, tracks[1].0),
        );
        let (Some(ba), Some(bb)) = (a, b) else {
            return (StatusCode::BAD_GATEWAY, HeaderMap::new(), String::new());
        };
        fetched.push((tracks[0].0, ba));
        fetched.push((tracks[1].0, bb));
    } else {
        let (a, b, c) = tokio::join!(
            fetch_single_sub_bytes(&state, tracks[0].1, &tracks[0].2, tracks[0].0),
            fetch_single_sub_bytes(&state, tracks[1].1, &tracks[1].2, tracks[1].0),
            fetch_single_sub_bytes(&state, tracks[2].1, &tracks[2].2, tracks[2].0),
        );
        let (Some(ba), Some(bb), Some(bc)) = (a, b, c) else {
            return (StatusCode::BAD_GATEWAY, HeaderMap::new(), String::new());
        };
        fetched.push((tracks[0].0, ba));
        fetched.push((tracks[1].0, bb));
        fetched.push((tracks[2].0, bc));
    }

    let mut parsed_tracks: Vec<(LangCode, Vec<merger::Cue>)> = Vec::with_capacity(fetched.len());
    for (lang, bytes) in fetched {
        let text = merger::decode_bytes_for_lang(&bytes, lang);
        let cues = merger::parse_subtitles(&text, style.strip_ads);
        if cues.is_empty() {
            return (StatusCode::BAD_GATEWAY, HeaderMap::new(), String::new());
        }
        parsed_tracks.push((lang, cues));
    }

    let slices: Vec<(LangCode, &[merger::Cue])> = parsed_tracks
        .iter()
        .map(|(l, v)| (*l, v.as_slice()))
        .collect();
    let merged = merger::merge_multi(&slices, styled_html, &style);
    if merged.is_empty() {
        return (StatusCode::NOT_FOUND, HeaderMap::new(), String::new());
    }
    let srt = merger::render_srt(&merged);

    {
        let mut cache = state.cache.write().await;
        if cache.len() >= CACHE_MAX_ENTRIES {
            cache.retain(|_, (ts, _)| ts.elapsed() < CACHE_TTL);
            if cache.len() >= CACHE_MAX_ENTRIES
                && let Some(oldest_key) = cache
                    .iter()
                    .min_by_key(|(_, (ts, _))| *ts)
                    .map(|(k, _)| k.clone())
            {
                cache.remove(&oldest_key);
            }
        }
        cache.insert(cache_key, (Instant::now(), srt.clone()));
    }

    srt_response(srt)
}

fn srt_response(body: String) -> (StatusCode, HeaderMap, String) {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/x-subrip; charset=utf-8"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=3600"),
    );
    (StatusCode::OK, headers, body)
}

#[derive(Serialize)]
struct PrefsPayload {
    prefs: DualSubPrefs,
    library: LibraryStatus,
    languages: Vec<langs::LangInfo>,
    public_base: String,
}

fn strip_host_port(host: &str) -> String {
    let trimmed = host.trim();
    if trimmed.starts_with('[')
        && let Some(end) = trimmed.find(']')
    {
        return trimmed[1..end].to_ascii_lowercase();
    }
    trimmed
        .split_once(':')
        .map(|(h, _)| h)
        .unwrap_or(trimmed)
        .to_ascii_lowercase()
}

fn is_private_or_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_private_v4(v4),
        IpAddr::V6(v6) => {
            if v6.is_loopback() {
                return true;
            }
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_private_v4(v4);
            }
            (v6.segments()[0] & 0xfe00) == 0xfc00
        }
    }
}

fn is_private_v4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_loopback()
        || o[0] == 10
        || (o[0] == 172 && (16..=31).contains(&o[1]))
        || (o[0] == 192 && o[1] == 168)
        || (o[0] == 100 && (o[1] & 0xC0) == 64)
}

fn is_allowed_host(host: &str, access: &AccessConfig) -> bool {
    let host_only = strip_host_port(host);
    if host_only.is_empty() || host_only.len() > 255 {
        return false;
    }
    if host_only == "localhost"
        || host_only.ends_with(".local")
        || host_only.ends_with(".lan")
        || host_only.ends_with(".ts.net")
    {
        return true;
    }
    if let Ok(ip) = host_only.parse::<IpAddr>()
        && is_private_or_local_ip(ip)
    {
        return true;
    }
    access.extra_hosts.iter().any(|h| h == &host_only)
}

fn check_mutation_origin(
    headers: &HeaderMap,
    access: &AccessConfig,
) -> Result<(), (StatusCode, &'static str)> {
    let host_ok = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|h| is_allowed_host(h, access));
    if !host_ok {
        return Err((StatusCode::FORBIDDEN, "Host not allowed"));
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        let stripped = origin
            .strip_prefix("http://")
            .or_else(|| origin.strip_prefix("https://"))
            .unwrap_or("");
        let origin_host = stripped.split('/').next().unwrap_or("");
        if !is_allowed_host(origin_host, access) {
            return Err((StatusCode::FORBIDDEN, "Cross-origin mutation blocked"));
        }
    }
    Ok(())
}

async fn api_get_prefs(State(state): State<AppState>, headers: HeaderMap) -> Json<PrefsPayload> {
    let prefs = state.prefs.read().await.clone();
    let library = state.library_status.read().await.clone();
    let public_base = resolve_public_base(&state, &headers);
    Json(PrefsPayload {
        prefs,
        library,
        languages: langs::all_lang_infos(),
        public_base,
    })
}

async fn api_save_prefs(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    if let Err(err) = check_mutation_origin(&headers, &state.access) {
        return err.into_response();
    }
    if body.len() > MAX_PREFS_BODY_BYTES {
        return (StatusCode::PAYLOAD_TOO_LARGE, "Body too large").into_response();
    }
    let Ok(parsed) = serde_json::from_slice::<DualSubPrefs>(&body) else {
        return (StatusCode::BAD_REQUEST, "Invalid preferences JSON").into_response();
    };
    let clean = match parsed.sanitize() {
        Ok(c) => c,
        Err(msg) => return (StatusCode::BAD_REQUEST, msg).into_response(),
    };
    if let Err(e) = prefs::save_prefs(&state.prefs_path, &clean) {
        return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response();
    }
    *state.prefs.write().await = clean.clone();
    state.library_trigger.notify_one();
    let library = state.library_status.read().await.clone();
    let public_base = resolve_public_base(&state, &headers);
    (
        StatusCode::OK,
        Json(PrefsPayload {
            prefs: clean,
            library,
            languages: langs::all_lang_infos(),
            public_base,
        }),
    )
        .into_response()
}

async fn api_trigger_scan(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if let Err(err) = check_mutation_origin(&headers, &state.access) {
        return err.into_response();
    }
    state.library_trigger.notify_one();
    (
        StatusCode::ACCEPTED,
        Json(serde_json::json!({ "ok": true })),
    )
        .into_response()
}

fn read_nonempty_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn extract_host_from_url(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))?;
    let host_port = rest.split('/').next()?;
    let h = strip_host_port(host_port);
    if h.is_empty() { None } else { Some(h) }
}

pub async fn serve(mut shutdown: tokio::sync::watch::Receiver<bool>) -> Result<(), String> {
    let public_base =
        read_nonempty_env("DUALSUB_PUBLIC_BASE").map(|s| s.trim_end_matches('/').to_string());

    let bind_addrs: Vec<SocketAddr> = read_nonempty_env("DUALSUB_BIND_ADDRS")
        .unwrap_or_else(|| "127.0.0.1:8891".to_string())
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    if bind_addrs.is_empty() {
        return Err("No valid DUALSUB_BIND_ADDRS configured".into());
    }

    let cache_dir = read_nonempty_env("DUALSUB_CACHE_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            read_nonempty_env("XDG_CACHE_HOME").map(|p| PathBuf::from(p).join("dualsub-stremio"))
        })
        .unwrap_or_else(|| PathBuf::from("data/cache"));

    let addon_id = read_nonempty_env("DUALSUB_ADDON_ID")
        .unwrap_or_else(|| "community.dualsub.local".to_string());
    let addon_name = read_nonempty_env("DUALSUB_ADDON_NAME").unwrap_or_else(|| "DualSub".into());

    let allow_remote = matches!(
        read_nonempty_env("DUALSUB_ALLOW_REMOTE").as_deref(),
        Some("1" | "true" | "TRUE" | "yes")
    );
    let mut extra_hosts: Vec<String> = read_nonempty_env("DUALSUB_ALLOWED_HOSTS")
        .unwrap_or_default()
        .split(',')
        .map(strip_host_port)
        .filter(|h| !h.is_empty())
        .collect();
    if let Some(ref pb) = public_base
        && let Some(h) = extract_host_from_url(pb)
        && !extra_hosts.contains(&h)
    {
        extra_hosts.push(h);
    }

    let access = AccessConfig {
        allow_remote,
        extra_hosts,
    };

    let oscom = match (
        read_nonempty_env("OSCOM_API_KEY"),
        read_nonempty_env("OSCOM_USER"),
        read_nonempty_env("OSCOM_PASS"),
    ) {
        (Some(api_key), Some(username), Some(password)) => Some(OscomCreds {
            api_key,
            username,
            password,
        }),
        _ => None,
    };

    let subdl_api_key = read_nonempty_env("SUBDL_API_KEY");
    let subsource_api_key = read_nonempty_env("SUBSOURCE_API_KEY");

    let client = reqwest::Client::builder()
        .user_agent(format!("DualSubStremio v{}", env!("CARGO_PKG_VERSION")))
        .build()
        .expect("http client");

    let prefs_path = prefs::default_prefs_path();
    let initial_prefs = prefs::load_prefs(&prefs_path);
    let prefs_state = Arc::new(RwLock::new(initial_prefs));
    let library_status = Arc::new(RwLock::new(LibraryStatus::default()));
    let library_trigger = Arc::new(Notify::new());

    let watcher_handle = library_watcher::spawn_watcher(
        library_watcher::configured_library_roots(),
        prefs_state.clone(),
        prefs_path.clone(),
        library_status.clone(),
        library_trigger.clone(),
        shutdown.clone(),
    );

    let state = AppState {
        client,
        public_base,
        addon_id,
        addon_name,
        cache_dir,
        cache: Arc::new(RwLock::new(HashMap::new())),
        oscom,
        oscom_token: Arc::new(RwLock::new(OscomTokenState::default())),
        v3p_failed_at: Arc::new(RwLock::new(None)),
        subdl_api_key,
        subsource_api_key,
        prefs: prefs_state,
        prefs_path,
        library_status,
        library_trigger,
        access: access.clone(),
    };

    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET, Method::HEAD, Method::OPTIONS])
        .allow_headers(Any);

    let app = Router::new()
        .route("/", get(configure_page))
        .route("/configure", get(configure_page))
        .route("/health", get(health))
        .route("/api/prefs", get(api_get_prefs).post(api_save_prefs))
        .route("/api/library/scan", post(api_trigger_scan))
        .route("/api/webhook", post(api_trigger_scan))
        .route("/manifest.json", get(manifest))
        .route("/subtitles/{media_type}/{id_json}", get(subtitles_simple))
        .route(
            "/subtitles/{media_type}/{id}/{extra_json}",
            get(subtitles_extra),
        )
        .route("/c/{langs}/manifest.json", get(custom_manifest))
        .route(
            "/c/{langs}/subtitles/{media_type}/{id_json}",
            get(custom_subtitles_simple),
        )
        .route(
            "/c/{langs}/subtitles/{media_type}/{id}/{extra_json}",
            get(custom_subtitles_extra),
        )
        .route("/merge-multi/{spec}", get(merge_srt_multi))
        .layer(middleware::from_fn_with_state(
            access,
            lan_and_headers_guard,
        ))
        .layer(cors)
        .with_state(state);

    let mut handles = Vec::new();
    for addr in bind_addrs {
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .map_err(|e| format!("dualsub bind {addr}: {e}"))?;
        eprintln!(
            "dualsub-stremio listening on http://{addr} (configure at http://{addr}/configure)"
        );
        let router = app.clone();
        handles.push(tokio::spawn(async move {
            let _ = axum::serve(
                listener,
                router.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await;
        }));
    }

    while !*shutdown.borrow() {
        if shutdown.changed().await.is_err() {
            break;
        }
    }
    watcher_handle.abort();
    for h in handles {
        h.abort();
    }
    Ok(())
}

async fn lan_and_headers_guard(
    State(access): State<AccessConfig>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    if !access.allow_remote && !is_private_or_local_ip(peer.ip()) {
        return (StatusCode::FORBIDDEN, "LAN/VPN access only").into_response();
    }
    let mut resp = next.run(req).await;
    let h = resp.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn validates_sub_ids_and_merge_specs() {
        assert!(is_safe_sub_id("123456"));
        assert!(is_safe_sub_id("3602674-8520054"));
        assert!(!is_safe_sub_id("../etc/passwd"));
        assert!(!is_safe_sub_id("123?api_key=abc"));

        let parsed =
            parse_merge_multi_spec("fi:strem:111+en:oscom:222+ar:subdl:333-444.srt").unwrap();
        assert_eq!(parsed.len(), 3);
        assert!(parse_merge_multi_spec("fi:strem:111+fi:strem:222.srt").is_none());
    }

    #[test]
    fn extracts_srt_from_zip_and_passes_plain_through() {
        let plain = b"1\n00:00:01,000 --> 00:00:02,000\nHello\n".to_vec();
        assert_eq!(extract_subtitle_bytes(plain.clone()), Some(plain.clone()));

        let mut buf = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zw.start_file("sub/movie.srt", opts).unwrap();
            zw.write_all(&plain).unwrap();
            zw.finish().unwrap();
        }
        assert_eq!(extract_subtitle_bytes(buf.into_inner()), Some(plain));
    }

    #[test]
    fn checks_private_ips_and_mutation_origin() {
        assert!(is_private_or_local_ip("127.0.0.1".parse().unwrap()));
        assert!(is_private_or_local_ip("192.168.1.50".parse().unwrap()));
        assert!(is_private_or_local_ip("100.64.1.2".parse().unwrap()));
        assert!(!is_private_or_local_ip("8.8.8.8".parse().unwrap()));

        let access = AccessConfig {
            allow_remote: false,
            extra_hosts: vec![],
        };
        let mut bad_headers = HeaderMap::new();
        bad_headers.insert(header::HOST, HeaderValue::from_static("127.0.0.1:8891"));
        bad_headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://evil.example"),
        );
        assert!(check_mutation_origin(&bad_headers, &access).is_err());
    }
}
