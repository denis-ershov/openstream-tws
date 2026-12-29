use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

pub const PARSER_VERSION: &str = "2.0";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeRange {
    pub from: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
    pub is_full_season: bool,
    #[serde(default)]
    pub is_absolute: bool,
}

/// Явный профиль динамического диапазона (отличает «не указано» от «гарантированно SDR»).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DynamicRange {
    #[default]
    Unknown,
    Sdr,
    Hdr,
    Hdr10,
    Hdr10Plus,
    Hlg,
    DolbyVision,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseMetadata {
    pub parser_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normalized_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episodes: Option<EpisodeRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codec: Option<String>,
    pub dynamic_range: DynamicRange,
    pub hdr: Vec<String>,
    pub audio_types: Vec<String>,
    pub audio_languages: Vec<String>,
    pub audio_codecs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_channels: Option<String>,
    pub studios: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_group: Option<String>,
    pub has_subtitles: bool,
    pub subtitle_languages: Vec<String>,
    pub is_proper: bool,
    pub is_repack: bool,
    pub is_remux: bool,
    pub is_updated: bool,
    pub is_video: bool,
    /// Уровень уверенности распознавания метаданных (`0.0..=1.0`).
    pub confidence: f32,
}

fn push_unique(vec: &mut Vec<String>, val: &str) {
    if !vec.iter().any(|x| x.eq_ignore_ascii_case(val)) {
        vec.push(val.to_string());
    }
}

pub fn parse_release_metadata(title: &str) -> ReleaseMetadata {
    let lower = title.to_lowercase();
    let is_video = !is_non_video(&lower);

    let year = extract_year(title);
    let (season, episodes) = extract_season_and_episodes(title, &lower);
    let resolution = extract_resolution(&lower);
    let source = extract_source(&lower);
    let codec = extract_codec(&lower);
    let (hdr, dynamic_range) = extract_hdr(&lower);
    let studios = extract_studios(&lower);
    let audio_types = extract_audio_types(&lower);
    let audio_languages = extract_audio_languages(&lower, &studios);
    let audio_codecs = extract_audio_codecs(&lower);
    let audio_channels = extract_audio_channels(&lower);
    let (has_subtitles, subtitle_languages) = extract_subtitles(&lower);
    let is_proper = has_word(&lower, "proper");
    let is_repack = is_video && has_word(&lower, "repack");
    let is_remux = lower.contains("remux");
    let is_updated =
        lower.contains("обновляем") || lower.contains("обновляется") || lower.contains("updating");
    let release_group = extract_release_group(title);
    let normalized_title = normalize_title(title);

    let mut signals = 0u32;
    if normalized_title.is_some() {
        signals += 1;
    }
    if year.is_some() {
        signals += 1;
    }
    if resolution.is_some() {
        signals += 2;
    }
    if source.is_some() {
        signals += 2;
    }
    if codec.is_some() {
        signals += 1;
    }
    if dynamic_range != DynamicRange::Unknown {
        signals += 1;
    }
    if !audio_types.is_empty() || !studios.is_empty() || !audio_codecs.is_empty() {
        signals += 1;
    }
    if season.is_some() || episodes.is_some() {
        signals += 1;
    }
    let confidence = ((signals as f32) / 8.0).min(1.0);
    let confidence = (confidence * 100.0).round() / 100.0;

    ReleaseMetadata {
        parser_version: PARSER_VERSION.to_string(),
        normalized_title,
        year,
        season,
        episodes,
        resolution,
        source,
        codec,
        dynamic_range,
        hdr,
        audio_types,
        audio_languages,
        audio_codecs,
        audio_channels,
        studios,
        release_group,
        has_subtitles,
        subtitle_languages,
        is_proper,
        is_repack,
        is_remux,
        is_updated,
        is_video,
        confidence,
    }
}

fn has_word(lower: &str, word: &str) -> bool {
    lower
        .split(|c: char| !c.is_alphanumeric())
        .any(|tok| tok == word)
}

fn is_non_video(lower: &str) -> bool {
    const NON_VIDEO: &[&str] = &[
        "аудиокниг",
        "audiobook",
        "fb2",
        "epub",
        "mobi",
        "pdf",
        "djvu",
        "mp3",
        "soundtrack",
        "ost ",
        " ost",
        "саундтрек",
        "portable",
        "x64",
        "x86",
        "pc game",
        "ps4",
        "ps5",
        "nintendo switch",
        "android apk",
        "repack от",
        "repack by",
    ];
    // `lossless`/`flac` в видеораздачах бывает как аудиодорожка (BDRip + FLAC) — проверяем отсутствие видеомаркеров
    let has_video_marker = lower.contains("1080p")
        || lower.contains("2160p")
        || lower.contains("720p")
        || lower.contains("bdrip")
        || lower.contains("web-dl")
        || lower.contains("bdremux")
        || lower.contains("hevc")
        || lower.contains("h.264")
        || lower.contains("h.265");

    if !has_video_marker && (lower.contains("flac") || lower.contains("lossless")) {
        return true;
    }
    NON_VIDEO.iter().any(|k| lower.contains(k))
}

/// Извлекает очищенное базовое название (до года / сезона / технических тегов).
pub fn normalize_title(title: &str) -> Option<String> {
    static RE_CUT: OnceLock<Regex> = OnceLock::new();
    let re_cut = RE_CUT.get_or_init(|| {
        Regex::new(
            r"(?i)(?:[\[\(]\s*(?:19|20)\d{2}\b|\bS\d{1,2}\s*E\d{1,3}\b|\bS\d{1,2}\b|\b(?:2160p|1080p|720p|480p|WEB-?DL|WEBRip|BDRip|BDRemux|HDRip|HDTV|Blu-?Ray)\b|\(\d{1,2}\s*сезон|\[TV\]|\[OVA\])",
        )
        .unwrap()
    });
    let head = if let Some(m) = re_cut.find(title) {
        &title[..m.start()]
    } else {
        title
    };
    let cleaned = head
        .replace(['.', '_'], " ")
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '/' | '-' | '–' | '|' | '[' | '('))
        .to_string();
    let collapsed: String = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() < 2 {
        None
    } else {
        Some(collapsed)
    }
}

fn extract_year(title: &str) -> Option<u16> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?:^|[\s(\[/\-.,])((?:19|20)\d{2})(?:$|[\s)\]/\-.,])").unwrap()
    });
    let mut best: Option<u16> = None;
    for cap in re.captures_iter(title) {
        if let Ok(y) = cap[1].parse::<u16>()
            && (1920..=2035).contains(&y)
        {
            best = Some(y);
        }
    }
    best
}

fn extract_season_and_episodes(title: &str, lower: &str) -> (Option<u32>, Option<EpisodeRange>) {
    static RE_SXE: OnceLock<Regex> = OnceLock::new();
    static RE_XX: OnceLock<Regex> = OnceLock::new();
    static RE_SEASON_RU: OnceLock<Regex> = OnceLock::new();
    static RE_EP_RU: OnceLock<Regex> = OnceLock::new();
    static RE_ANIME_BRACKET: OnceLock<Regex> = OnceLock::new();
    static RE_ANIME_ABS: OnceLock<Regex> = OnceLock::new();

    // S01E01-08 of 10 / S1E1-8 / S01E05
    let re_sxe = RE_SXE.get_or_init(|| {
        Regex::new(
            r"(?i)\bS(\d{1,2})\s*E(\d{1,3})(?:\s*[-–]\s*E?(\d{1,3}))?(?:\s*(?:of|из|/)\s*(\d{1,3}))?",
        )
        .unwrap()
    });
    if let Some(cap) = re_sxe.captures(title) {
        let season = cap[1].parse::<u32>().ok();
        let from = cap[2].parse::<u32>().unwrap_or(1);
        let to = cap.get(3).and_then(|m| m.as_str().parse::<u32>().ok());
        let total = cap.get(4).and_then(|m| m.as_str().parse::<u32>().ok());
        let is_full = match (to, total) {
            (Some(t), Some(tot)) => from == 1 && t >= tot,
            _ => false,
        };
        return (
            season,
            Some(EpisodeRange {
                from,
                to,
                total,
                is_full_season: is_full,
                is_absolute: false,
            }),
        );
    }

    // 01x01-02 из 08 / 1x01-08
    let re_xx = RE_XX.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[\s\[\(])(\d{1,2})x(\d{1,3})(?:\s*[-–]\s*(\d{1,3}))?(?:\s*(?:of|из|/)\s*(\d{1,3}))?",
        )
        .unwrap()
    });
    if let Some(cap) = re_xx.captures(title) {
        let season = cap[1].parse::<u32>().ok();
        let from = cap[2].parse::<u32>().unwrap_or(1);
        let to = cap.get(3).and_then(|m| m.as_str().parse::<u32>().ok());
        let total = cap.get(4).and_then(|m| m.as_str().parse::<u32>().ok());
        let is_full = match (to, total) {
            (Some(t), Some(tot)) => from == 1 && t >= tot,
            _ => false,
        };
        return (
            season,
            Some(EpisodeRange {
                from,
                to,
                total,
                is_full_season: is_full,
                is_absolute: false,
            }),
        );
    }

    // Сезон 1 / 1 сезон / S01 / Season 2
    let re_season = RE_SEASON_RU.get_or_init(|| {
        Regex::new(
            r"(?i)(?:\bS(\d{1,2})\b|\bseason\s*(\d{1,2})\b|сезон\s*(\d{1,2})|(\d{1,2})\s*сезон)",
        )
        .unwrap()
    });
    let season = re_season.captures(title).and_then(|c| {
        c.get(1)
            .or_else(|| c.get(2))
            .or_else(|| c.get(3))
            .or_else(|| c.get(4))
            .and_then(|m| m.as_str().parse::<u32>().ok())
    });

    // Серии 1-8 из 10 / Ep 12 / 1-8 серии из 8
    let re_ep = RE_EP_RU.get_or_init(|| {
        Regex::new(
            r"(?i)(?:сери[ияй]|эпизод[ыа]?|ep\.?)\s*(\d{1,4})(?:\s*[-–]\s*(\d{1,4}))?(?:\s*(?:из|of|/)\s*(\d{1,4}))?",
        )
        .unwrap()
    });
    if let Some(cap) = re_ep.captures(title) {
        let from = cap[1].parse::<u32>().unwrap_or(1);
        let to = cap.get(2).and_then(|m| m.as_str().parse::<u32>().ok());
        let total = cap.get(3).and_then(|m| m.as_str().parse::<u32>().ok());
        let is_full = match (to, total) {
            (Some(t), Some(tot)) => from == 1 && t >= tot,
            _ => lower.contains("complete") || lower.contains("полный сезон"),
        };
        return (
            season,
            Some(EpisodeRange {
                from,
                to,
                total,
                is_full_season: is_full,
                is_absolute: season.is_none() && from >= 1,
            }),
        );
    }

    // Аниме-формат RuTracker: `[1-28 из 28]` или `[01-12 of 12]` или `(1-8 серии из 8)`
    let re_anime_bracket = RE_ANIME_BRACKET.get_or_init(|| {
        Regex::new(
            r"(?i)[\[\(]\s*(\d{1,4})\s*[-–]\s*(\d{1,4})(?:\s*сери[ияй])?\s*(?:из|of)\s*(\d{1,4})\s*[\]\)]",
        )
        .unwrap()
    });
    if let Some(cap) = re_anime_bracket.captures(title) {
        let from = cap[1].parse::<u32>().unwrap_or(1);
        let to = cap[2].parse::<u32>().ok();
        let total = cap[3].parse::<u32>().ok();
        let is_full = match (to, total) {
            (Some(t), Some(tot)) => from == 1 && t >= tot,
            _ => false,
        };
        return (
            season,
            Some(EpisodeRange {
                from,
                to,
                total,
                is_full_season: is_full,
                is_absolute: season.is_none(),
            }),
        );
    }

    // Абсолютная нумерация фансаб-релизов: `[SubsPlease] One Piece - 1122 (1080p)`
    let re_anime_abs = RE_ANIME_ABS.get_or_init(|| {
        Regex::new(r"(?i)\s[-–]\s(\d{2,4})(?:v\d)?\s*(?:[\[\(](?:2160p|1080p|720p|480p|WEB|BD))")
            .unwrap()
    });
    if season.is_none()
        && let Some(cap) = re_anime_abs.captures(title)
        && let Ok(ep) = cap[1].parse::<u32>()
        && ep > 0
        && ep < 1900
    {
        return (
            None,
            Some(EpisodeRange {
                from: ep,
                to: None,
                total: None,
                is_full_season: false,
                is_absolute: true,
            }),
        );
    }

    (season, None)
}

fn extract_resolution(lower: &str) -> Option<String> {
    if lower.contains("2160p") || lower.contains("4k") || lower.contains("uhd") {
        Some("2160p".to_string())
    } else if lower.contains("1080p") || lower.contains("1080i") {
        Some("1080p".to_string())
    } else if lower.contains("720p") {
        Some("720p".to_string())
    } else if lower.contains("480p") || lower.contains("576p") {
        Some("480p".to_string())
    } else {
        None
    }
}

fn extract_source(lower: &str) -> Option<String> {
    if lower.contains("bdremux") || lower.contains("blu-ray remux") || lower.contains("remux") {
        Some("BDRemux".to_string())
    } else if lower.contains("web-dl") || lower.contains("webdl") {
        Some("WEB-DL".to_string())
    } else if lower.contains("webrip") || lower.contains("web-rip") {
        Some("WEBRip".to_string())
    } else if lower.contains("bdrip") || lower.contains("bd-rip") {
        Some("BDRip".to_string())
    } else if lower.contains("blu-ray") || lower.contains("bluray") {
        Some("Blu-Ray".to_string())
    } else if lower.contains("hdrip") {
        Some("HDRip".to_string())
    } else if lower.contains("hdtv") {
        Some("HDTV".to_string())
    } else if lower.contains("tvrip") || lower.contains("iptvrip") || lower.contains("satrip") {
        Some("TVRip".to_string())
    } else if lower.contains("dvdrip") {
        Some("DVDRip".to_string())
    } else if lower.contains("camrip") || lower.contains("telesync") || lower.contains(" ts ") {
        Some("TS/CAM".to_string())
    } else {
        None
    }
}

fn extract_codec(lower: &str) -> Option<String> {
    if lower.contains("hevc")
        || lower.contains("h.265")
        || lower.contains("h265")
        || lower.contains("x265")
    {
        Some("HEVC".to_string())
    } else if lower.contains("av1") {
        Some("AV1".to_string())
    } else if lower.contains("avc")
        || lower.contains("h.264")
        || lower.contains("h264")
        || lower.contains("x264")
    {
        Some("AVC".to_string())
    } else if lower.contains("vp9") {
        Some("VP9".to_string())
    } else {
        None
    }
}

fn extract_hdr(lower: &str) -> (Vec<String>, DynamicRange) {
    let mut out = Vec::new();
    let mut dr = DynamicRange::Unknown;

    if lower.contains("dolby vision")
        || has_word(lower, "dovi")
        || has_word(lower, "dv")
        || lower.contains("dv p8")
        || lower.contains("dv 8")
        || lower.contains("dv 5")
    {
        push_unique(&mut out, "DV");
        dr = DynamicRange::DolbyVision;
    }
    if lower.contains("hdr10+") {
        push_unique(&mut out, "HDR10+");
        if dr == DynamicRange::Unknown {
            dr = DynamicRange::Hdr10Plus;
        }
    } else if has_word(lower, "hdr10") {
        push_unique(&mut out, "HDR10");
        if dr == DynamicRange::Unknown {
            dr = DynamicRange::Hdr10;
        }
    } else if has_word(lower, "hdr") {
        push_unique(&mut out, "HDR");
        if dr == DynamicRange::Unknown {
            dr = DynamicRange::Hdr;
        }
    }
    if lower.contains("hlg") {
        push_unique(&mut out, "HLG");
        if dr == DynamicRange::Unknown {
            dr = DynamicRange::Hlg;
        }
    }
    if lower.contains("10-bit") || lower.contains("10bit") {
        push_unique(&mut out, "10-bit");
    }
    if out.is_empty() && has_word(lower, "sdr") {
        push_unique(&mut out, "SDR");
        dr = DynamicRange::Sdr;
    }
    (out, dr)
}

fn extract_audio_codecs(lower: &str) -> Vec<String> {
    let mut out = Vec::new();
    if lower.contains("atmos") {
        push_unique(&mut out, "Atmos");
    }
    if lower.contains("truehd") || lower.contains("true-hd") {
        push_unique(&mut out, "TrueHD");
    }
    if lower.contains("dts-hd") || lower.contains("dtshd") {
        push_unique(&mut out, "DTS-HD");
    } else if has_word(lower, "dts") {
        push_unique(&mut out, "DTS");
    }
    if lower.contains("e-ac3")
        || lower.contains("eac3")
        || lower.contains("ddp")
        || lower.contains("dd+")
    {
        push_unique(&mut out, "EAC3");
    } else if has_word(lower, "ac3") || has_word(lower, "dd") || lower.contains("dolby digital") {
        push_unique(&mut out, "AC3");
    }
    if has_word(lower, "flac") {
        push_unique(&mut out, "FLAC");
    }
    if has_word(lower, "aac") {
        push_unique(&mut out, "AAC");
    }
    if has_word(lower, "opus") {
        push_unique(&mut out, "Opus");
    }
    out
}

fn extract_audio_channels(lower: &str) -> Option<String> {
    if lower.contains("7.1") {
        Some("7.1".to_string())
    } else if lower.contains("5.1") {
        Some("5.1".to_string())
    } else if lower.contains("2.0") {
        Some("2.0".to_string())
    } else {
        None
    }
}

fn extract_release_group(title: &str) -> Option<String> {
    static RE_BRACKET_PREFIX: OnceLock<Regex> = OnceLock::new();
    static RE_DASH_SUFFIX: OnceLock<Regex> = OnceLock::new();

    // `[SubsPlease] One Piece - 1122 (1080p)`
    let re_prefix = RE_BRACKET_PREFIX
        .get_or_init(|| Regex::new(r"^\s*\[([A-Za-z0-9][A-Za-z0-9._-]{1,24})\]").unwrap());
    if let Some(cap) = re_prefix.captures(title) {
        let grp = cap[1].trim();
        if !matches!(
            grp.to_ascii_lowercase().as_str(),
            "tv" | "ova" | "ona" | "bd" | "web" | "4k" | "uhd"
        ) {
            return Some(grp.to_string());
        }
    }

    // `Dune.Part.Two.2024.2160p.WEB-DL.DDP5.1.Atmos.DV.H.265-FLUX`
    let re_suffix =
        RE_DASH_SUFFIX.get_or_init(|| Regex::new(r"-([A-Za-z][A-Za-z0-9]{1,18})\s*$").unwrap());
    if let Some(cap) = re_suffix.captures(title) {
        let grp = cap[1].trim();
        let lower = grp.to_ascii_lowercase();
        if !matches!(
            lower.as_str(),
            "dl" | "rip" | "ray" | "bit" | "hd" | "rus" | "eng" | "russian" | "english" | "sub"
        ) {
            return Some(grp.to_string());
        }
    }
    None
}

fn has_ru_tracker_dub_tag(lower: &str) -> bool {
    lower.contains("| d |")
        || lower.contains("| d|")
        || lower.contains("| д |")
        || lower.contains("| д|")
        || lower.contains("/ дб /")
}

fn has_ru_tracker_mvo_tag(lower: &str) -> bool {
    lower.contains("| m |")
        || lower.contains("| m|")
        || lower.contains("| p |")
        || lower.contains("| p|")
        || lower.contains("| р |")
        || lower.contains("| р|")
        || lower.contains("| l |")
        || lower.contains("| l|")
        || lower.contains("| л |")
        || lower.contains("| л|")
}

fn has_ru_tracker_avo_tag(lower: &str) -> bool {
    lower.contains("| a |")
        || lower.contains("| a|")
        || lower.contains("| а |")
        || lower.contains("| а|")
}

fn extract_audio_types(lower: &str) -> Vec<String> {
    let mut out = Vec::new();
    if lower.contains("dub")
        || lower.contains("дубляж")
        || lower.contains("дублирован")
        || has_ru_tracker_dub_tag(lower)
    {
        push_unique(&mut out, "DUB");
    }
    if lower.contains("mvo") || lower.contains("многоголос") || has_ru_tracker_mvo_tag(lower) {
        push_unique(&mut out, "MVO");
    }
    if lower.contains("dvo") || lower.contains("двухголос") {
        push_unique(&mut out, "DVO");
    }
    if lower.contains("avo") || lower.contains("авторск") || has_ru_tracker_avo_tag(lower) {
        push_unique(&mut out, "AVO");
    }
    if lower.contains("original") || lower.contains("оригинал") {
        push_unique(&mut out, "Original");
    }
    if out.is_empty() && (lower.contains(" vo ") || lower.contains("одноголос")) {
        push_unique(&mut out, "VO");
    }
    out
}

fn extract_studios(lower: &str) -> Vec<String> {
    const STUDIOS: &[(&str, &str)] = &[
        ("hdrezka", "HDrezka Studio"),
        ("lostfilm", "LostFilm"),
        ("tvshows", "TVShows"),
        ("kubik", "Кубик в Кубе"),
        ("кубик в кубе", "Кубик в Кубе"),
        ("movie dubbing", "Movie Dubbing"),
        ("postmodern", "Postmodern"),
        ("red head sound", "Red Head Sound"),
        ("rhs", "Red Head Sound"),
        ("new-team", "New-Team"),
        ("jaskier", "Jaskier"),
        ("alexfilm", "AlexFilm"),
        ("novamedia", "Novamedia"),
        ("пифагор", "Пифагор"),
        ("невафильм", "Невафильм"),
        ("мосфильм", "Мосфильм"),
        ("дубляжная", "Дубляжная"),
        ("кураж-бамбей", "Кураж-Бамбей"),
        ("anilibria", "AniLibria"),
        ("anidub", "AniDUB"),
        ("shiza", "SHIZA Project"),
        ("студийная банда", "Студийная Банда"),
        ("softbox", "SoftBox"),
        ("baibako", "BaibaKo"),
        ("coldfilm", "ColdFilm"),
        ("flarrow", "Flarrow Films"),
        ("rudub", "RuDub"),
        ("kerob", "Kerob"),
        ("newstudio", "NewStudio"),
        ("amedia", "Amedia"),
        ("linefilm", "LineFilm"),
        ("dream cast", "Dream Cast"),
        ("anistar", "AniStar"),
        ("смотри кино", "Смотри Кино"),
    ];

    let mut out = Vec::new();
    for (needle, canonical) in STUDIOS {
        if lower.contains(needle) {
            push_unique(&mut out, canonical);
        }
    }
    out
}

fn extract_audio_languages(lower: &str, studios: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    if lower.contains("rus")
        || lower.contains("russian")
        || lower.contains("дубляж")
        || lower.contains("многоголос")
        || lower.contains("двухголос")
        || has_ru_tracker_dub_tag(lower)
        || has_ru_tracker_mvo_tag(lower)
        || has_ru_tracker_avo_tag(lower)
        || !studios.is_empty()
    {
        push_unique(&mut out, "ru");
    }
    if lower.contains("eng") || lower.contains("english") || lower.contains("original") {
        push_unique(&mut out, "en");
    }
    if lower.contains("ukr") || lower.contains("укр") {
        push_unique(&mut out, "uk");
    }
    if lower.contains("jap") || lower.contains("jpn") || lower.contains("япон") {
        push_unique(&mut out, "ja");
    }
    out
}

fn extract_subtitles(lower: &str) -> (bool, Vec<String>) {
    let has = lower.contains("sub")
        || lower.contains("субтитр")
        || lower.contains("srt")
        || has_word(lower, "ass");
    if !has {
        return (false, Vec::new());
    }
    let mut langs = Vec::new();
    if lower.contains("rus") || lower.contains("russian") || lower.contains("рус") {
        push_unique(&mut langs, "ru");
    }
    if lower.contains("eng") || lower.contains("english") {
        push_unique(&mut langs, "en");
    }
    if lower.contains("ukr") || lower.contains("укр") {
        push_unique(&mut langs, "uk");
    }
    (true, langs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nocturne_release() {
        let title = "Ноктюрн Nocturne - S1E1-8 - 2026 2 x DUB, MVO (HDrezka Studio, TVShows, LostFilm), DVO (Kubik), Sub WEBDL 1080p - RUSSIAN";
        let m = parse_release_metadata(title);
        assert_eq!(m.parser_version, PARSER_VERSION);
        assert_eq!(m.normalized_title.as_deref(), Some("Ноктюрн Nocturne"));
        assert_eq!(m.year, Some(2026));
        assert_eq!(m.season, Some(1));
        assert_eq!(
            m.episodes,
            Some(EpisodeRange {
                from: 1,
                to: Some(8),
                total: None,
                is_full_season: false,
                is_absolute: false,
            })
        );
        assert_eq!(m.resolution.as_deref(), Some("1080p"));
        assert_eq!(m.source.as_deref(), Some("WEB-DL"));
        assert_eq!(m.dynamic_range, DynamicRange::Unknown);
        assert!(m.audio_types.contains(&"DUB".to_string()));
        assert!(m.studios.contains(&"HDrezka Studio".to_string()));
        assert!(m.confidence >= 0.7);
    }

    #[test]
    fn parses_harry_potter_4k_dv_release() {
        let title = "Гарри Поттер / Harry Potter / S1E1-2 of 8 (2026) WEB-DL [H.265/2160p] [4K, HDR10+, DV 8.1 10-bit] Movie Dubbing, Postmodern (обновляемая)";
        let m = parse_release_metadata(title);
        assert_eq!(m.year, Some(2026));
        assert_eq!(m.season, Some(1));
        assert_eq!(m.resolution.as_deref(), Some("2160p"));
        assert_eq!(m.codec.as_deref(), Some("HEVC"));
        assert_eq!(m.dynamic_range, DynamicRange::DolbyVision);
        assert!(m.hdr.contains(&"DV".to_string()));
        assert!(m.hdr.contains(&"HDR10+".to_string()));
        assert!(m.is_updated);
    }

    #[test]
    fn parses_anime_absolute_and_bracket_episodes() {
        let a1 = parse_release_metadata("[SubsPlease] One Piece - 1122 (1080p) [AAC 2.0]");
        assert_eq!(a1.release_group.as_deref(), Some("SubsPlease"));
        assert_eq!(a1.season, None);
        assert_eq!(
            a1.episodes,
            Some(EpisodeRange {
                from: 1122,
                to: None,
                total: None,
                is_full_season: false,
                is_absolute: true,
            })
        );
        assert!(a1.audio_codecs.contains(&"AAC".to_string()));
        assert_eq!(a1.audio_channels.as_deref(), Some("2.0"));

        let a2 = parse_release_metadata(
            "Провожающая в последний путь Фрирен / Sousou no Frieren [TV] [1-28 из 28] [RUS(int), JAP+Sub] [2023, BDRip 1080p, FLAC]",
        );
        assert!(a2.is_video);
        assert_eq!(
            a2.episodes,
            Some(EpisodeRange {
                from: 1,
                to: Some(28),
                total: Some(28),
                is_full_season: true,
                is_absolute: true,
            })
        );
        assert!(a2.audio_codecs.contains(&"FLAC".to_string()));
    }

    #[test]
    fn parses_scene_flags_audio_codecs_and_explicit_sdr() {
        let title = "Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.PROPER.REPACK.SDR.TrueHD.Atmos.7.1.HEVC-FLUX";
        let m = parse_release_metadata(title);
        assert_eq!(m.normalized_title.as_deref(), Some("Dune Part Two 2024"));
        assert_eq!(m.dynamic_range, DynamicRange::Sdr);
        assert!(m.is_proper);
        assert!(m.is_repack);
        assert!(m.is_remux);
        assert!(m.is_video);
        assert_eq!(m.release_group.as_deref(), Some("FLUX"));
        assert!(m.audio_codecs.contains(&"TrueHD".to_string()));
        assert!(m.audio_codecs.contains(&"Atmos".to_string()));
        assert_eq!(m.audio_channels.as_deref(), Some("7.1"));
    }

    #[test]
    fn detects_non_video_release() {
        let m = parse_release_metadata("Гарри Поттер [Аудиокнига, MP3, 128 kbps]");
        assert!(!m.is_video);
        let ost = parse_release_metadata("Dune Soundtrack [FLAC, Lossless]");
        assert!(!ost.is_video);
    }

    #[test]
    fn parses_cyrillic_rutor_voice_tags_and_smotri_kino() {
        let title =
            "Знакомство с Факерами: Новая глава / Focker In-Law (2026) WEBRip 1080p | Р | Смотри Кино";
        let m = parse_release_metadata(title);
        assert!(m.is_video);
        assert!(m.audio_types.contains(&"MVO".to_string()));
        assert!(m.audio_languages.contains(&"ru".to_string()));
        assert!(m.studios.contains(&"Смотри Кино".to_string()));

        let dub_cyr = parse_release_metadata("Фильм (2026) WEB-DL 1080p | Д |");
        assert!(dub_cyr.audio_types.contains(&"DUB".to_string()));
        assert!(dub_cyr.audio_languages.contains(&"ru".to_string()));
    }
}
