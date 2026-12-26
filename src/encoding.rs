use encoding_rs::{UTF_8, WINDOWS_1251};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackerEncoding {
    Utf8,
    Windows1251,
}

pub fn decode_html(bytes: &[u8], enc: TrackerEncoding) -> String {
    match enc {
        TrackerEncoding::Utf8 => UTF_8.decode(bytes).0.into_owned(),
        TrackerEncoding::Windows1251 => WINDOWS_1251.decode(bytes).0.into_owned(),
    }
}

/// Кодирует строку для query/form-urlencoded в нужной кодировке (UTF-8 или windows-1251).
pub fn encode_query_component(input: &str, enc: TrackerEncoding) -> String {
    let raw_bytes: Vec<u8> = match enc {
        TrackerEncoding::Utf8 => input.as_bytes().to_vec(),
        TrackerEncoding::Windows1251 => WINDOWS_1251.encode(input).0.into_owned(),
    };
    let mut out = String::with_capacity(raw_bytes.len() * 2);
    for b in raw_bytes {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push_str(&format!("{:02X}", b));
            }
        }
    }
    out
}

pub fn encode_form_body(pairs: &[(&str, &str)], enc: TrackerEncoding) -> String {
    pairs
        .iter()
        .map(|(k, v)| {
            format!(
                "{}={}",
                encode_query_component(k, enc),
                encode_query_component(v, enc)
            )
        })
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_cyrillic_in_cp1251() {
        let encoded = encode_query_component("Гарри Поттер 2026", TrackerEncoding::Windows1251);
        assert_eq!(encoded, "%C3%E0%F0%F0%E8+%CF%EE%F2%F2%E5%F0+2026");
    }

    #[test]
    fn decodes_cp1251_bytes() {
        let bytes = [0xC3, 0xE0, 0xF0, 0xF0, 0xE8];
        assert_eq!(decode_html(&bytes, TrackerEncoding::Windows1251), "Гарри");
    }
}
