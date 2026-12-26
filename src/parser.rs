use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeRange {
    pub from: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
    pub is_full_season: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseMetadata {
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
    pub hdr: Vec<String>,
    pub audio_types: Vec<String>,
    pub audio_languages: Vec<String>,
    pub studios: Vec<String>,
    pub has_subtitles: bool,
    pub subtitle_languages: Vec<String>,
    pub is_updated: bool,
    pub is_video: bool,
}

fn push_unique(vec: &mut Vec<String>, val: &str) {
    if !vec.iter().any(|x| x.eq_ignore_ascii_case(val)) {
        vec.push(val.to_string());
    }
}

pub fn parse_release_metadata(title: &str) -> ReleaseMetadata {
    let lower = title.to_lowercase();
    let mut meta = ReleaseMetadata {
        is_video: !is_non_video(&lower),
        ..Default::default()
    };

    meta.year = extract_year(title);
    let (season, episodes) = extract_season_and_episodes(title, &lower);
    meta.season = season;
    meta.episodes = episodes;

    meta.resolution = extract_resolution(&lower);
    meta.source = extract_source(&lower);
    meta.codec = extract_codec(&lower);
    meta.hdr = extract_hdr(&lower);
    meta.studios = extract_studios(&lower);
    meta.audio_types = extract_audio_types(&lower);
    meta.audio_languages = extract_audio_languages(&lower, &meta.studios);
    let (has_subs, sub_langs) = extract_subtitles(&lower);
    meta.has_subtitles = has_subs;
    meta.subtitle_languages = sub_langs;
    meta.is_updated = lower.contains("обновляем")
        || lower.contains("обновляется")
        || lower.contains("updating");

    meta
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
        "flac",
        "lossless",
        "soundtrack",
        "ost ",
        " ost",
        "саундтрек",
        "repack",
        "portable",
        "x64",
        "x86",
        "pc game",
        "ps4",
        "ps5",
        "nintendo switch",
        "android apk",
    ];
    NON_VIDEO.iter().any(|k| lower.contains(k))
}

fn extract_year(title: &str) -> Option<u16> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?:^|[\s(\[/\-.,])((?:19|20)\d{2})(?:$|[\s)\]/\-.,])").unwrap());
    let mut best: Option<u16> = None;
    for cap in re.captures_iter(title) {
        if let Ok(y) = cap[1].parse::<u16>() {
            if (1920..=2035).contains(&y) {
                // Игнорируем 2160 как год (и так >2035), берём последнее вхождение в разумных границах
                best = Some(y);
            }
        }
    }
    best
}

fn extract_season_and_episodes(title: &str, lower: &str) -> (Option<u32>, Option<EpisodeRange>) {
    static RE_SXE: OnceLock<Regex> = OnceLock::new();
    static RE_XX: OnceLock<Regex> = OnceLock::new();
    static RE_SEASON_RU: OnceLock<Regex> = OnceLock::new();
    static RE_EP_RU: OnceLock<Regex> = OnceLock::new();

    // S01E01-08 of 10 / S1E1-8 / S01E05
    let re_sxe = RE_SXE.get_or_init(|| {
        Regex::new(r"(?i)\bS(\d{1,2})\s*E(\d{1,3})(?:\s*[-–]\s*E?(\d{1,3}))?(?:\s*(?:of|из|/)\s*(\d{1,3}))?").unwrap()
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
            }),
        );
    }

    // 01x01-02 из 08 / 1x01-08
    let re_xx = RE_XX.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[\s\[\(])(\d{1,2})x(\d{1,3})(?:\s*[-–]\s*(\d{1,3}))?(?:\s*(?:of|из|/)\s*(\d{1,3}))?").unwrap()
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
            }),
        );
    }

    // Сезон 1 / 1 сезон / S01 / Season 2
    let re_season = RE_SEASON_RU.get_or_init(|| {
        Regex::new(r"(?i)(?:\bS(\d{1,2})\b|\bseason\s*(\d{1,2})\b|сезон\s*(\d{1,2})|(\d{1,2})\s*сезон)").unwrap()
    });
    let season = re_season.captures(title).and_then(|c| {
        c.get(1)
            .or_else(|| c.get(2))
            .or_else(|| c.get(3))
            .or_else(|| c.get(4))
            .and_then(|m| m.as_str().parse::<u32>().ok())
    });

    // Серии 1-8 из 10 / 1-8 из 10
    let re_ep = RE_EP_RU.get_or_init(|| {
        Regex::new(r"(?i)(?:сери[ияй]|эпизод[ыа]?|ep\.?)\s*(\d{1,3})(?:\s*[-–]\s*(\d{1,3}))?(?:\s*(?:из|of|/)\s*(\d{1,3}))?").unwrap()
    });
    let episodes = re_ep.captures(title).map(|cap| {
        let from = cap[1].parse::<u32>().unwrap_or(1);
        let to = cap.get(2).and_then(|m| m.as_str().parse::<u32>().ok());
        let total = cap.get(3).and_then(|m| m.as_str().parse::<u32>().ok());
        let is_full = match (to, total) {
            (Some(t), Some(tot)) => from == 1 && t >= tot,
            _ => lower.contains("complete") || lower.contains("полный сезон"),
        };
        EpisodeRange {
            from,
            to,
            total,
            is_full_season: is_full,
        }
    });

    (season, episodes)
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
    if lower.contains("hevc") || lower.contains("h.265") || lower.contains("h265") || lower.contains("x265") {
        Some("HEVC".to_string())
    } else if lower.contains("av1") {
        Some("AV1".to_string())
    } else if lower.contains("avc") || lower.contains("h.264") || lower.contains("h264") || lower.contains("x264") {
        Some("AVC".to_string())
    } else if lower.contains("vp9") {
        Some("VP9".to_string())
    } else {
        None
    }
}

fn extract_hdr(lower: &str) -> Vec<String> {
    let mut out = Vec::new();
    if lower.contains("dolby vision")
        || lower.contains("dovi")
        || lower.contains(" dv ")
        || lower.contains("| dv")
        || lower.contains("[dv")
        || lower.contains(", dv")
        || lower.contains("dv p8")
        || lower.contains("dv 8")
        || lower.contains("dv 5")
    {
        push_unique(&mut out, "DV");
    }
    if lower.contains("hdr10+") {
        push_unique(&mut out, "HDR10+");
    } else if lower.contains("hdr10") {
        push_unique(&mut out, "HDR10");
    } else if lower.contains("hdr") && !lower.contains("hdrip") {
        push_unique(&mut out, "HDR");
    }
    if lower.contains("hlg") {
        push_unique(&mut out, "HLG");
    }
    if lower.contains("10-bit") || lower.contains("10bit") {
        push_unique(&mut out, "10-bit");
    }
    if out.is_empty() && lower.contains("sdr") {
        push_unique(&mut out, "SDR");
    }
    out
}

fn extract_audio_types(lower: &str) -> Vec<String> {
    let mut out = Vec::new();
    if lower.contains("dub")
        || lower.contains("дубляж")
        || lower.contains("дублирован")
        || lower.contains("| d |")
        || lower.contains("| d|")
    {
        push_unique(&mut out, "DUB");
    }
    if lower.contains("mvo") || lower.contains("многоголос") || lower.contains("| m |") {
        push_unique(&mut out, "MVO");
    }
    if lower.contains("dvo") || lower.contains("двухголос") {
        push_unique(&mut out, "DVO");
    }
    if lower.contains("avo") || lower.contains("авторск") {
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
        ("субтитры", ""),
    ];

    let mut out = Vec::new();
    for (needle, canonical) in STUDIOS {
        if !canonical.is_empty() && lower.contains(needle) {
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
        || lower.contains("ass");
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
        assert_eq!(m.year, Some(2026));
        assert_eq!(m.season, Some(1));
        assert_eq!(
            m.episodes,
            Some(EpisodeRange {
                from: 1,
                to: Some(8),
                total: None,
                is_full_season: false,
            })
        );
        assert_eq!(m.resolution.as_deref(), Some("1080p"));
        assert_eq!(m.source.as_deref(), Some("WEB-DL"));
        assert!(m.audio_types.contains(&"DUB".to_string()));
        assert!(m.audio_types.contains(&"MVO".to_string()));
        assert!(m.audio_types.contains(&"DVO".to_string()));
        assert!(m.studios.contains(&"HDrezka Studio".to_string()));
        assert!(m.studios.contains(&"LostFilm".to_string()));
        assert!(m.studios.contains(&"Кубик в Кубе".to_string()));
        assert!(m.has_subtitles);
        assert!(m.audio_languages.contains(&"ru".to_string()));
        assert!(m.is_video);
    }

    #[test]
    fn parses_harry_potter_4k_dv_release() {
        let title = "Гарри Поттер / Harry Potter / S1E1-2 of 8 (2026) WEB-DL [H.265/2160p] [4K, HDR10+, DV 8.1 10-bit] Movie Dubbing, Postmodern (обновляемая)";
        let m = parse_release_metadata(title);
        assert_eq!(m.year, Some(2026));
        assert_eq!(m.season, Some(1));
        assert_eq!(
            m.episodes,
            Some(EpisodeRange {
                from: 1,
                to: Some(2),
                total: Some(8),
                is_full_season: false,
            })
        );
        assert_eq!(m.resolution.as_deref(), Some("2160p"));
        assert_eq!(m.codec.as_deref(), Some("HEVC"));
        assert!(m.hdr.contains(&"DV".to_string()));
        assert!(m.hdr.contains(&"HDR10+".to_string()));
        assert!(m.hdr.contains(&"10-bit".to_string()));
        assert!(m.studios.contains(&"Movie Dubbing".to_string()));
        assert!(m.studios.contains(&"Postmodern".to_string()));
        assert!(m.is_updated);
    }

    #[test]
    fn detects_non_video_release() {
        let m = parse_release_metadata("Гарри Поттер [Аудиокнига, MP3, 128 kbps]");
        assert!(!m.is_video);
    }
}
