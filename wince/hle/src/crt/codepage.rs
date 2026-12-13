//! Codepages: 949 (ANSI and OEM; 0 = CP_ACP, 1 = CP_OEMCP, 2 = CP_MACCP and 3 = CP_THREAD_ACP all mean 949),
//! 1252 and 65001 (UTF-8). 949 uses encoding_rs::EUC_KR, whose WHATWG "euc-kr" is windows-949 (UHC).
//!
//! Encoding: characters the codepage cannot represent become '?' (or the caller's default byte).
//! Decoding: malformed 949/1252 sequences become '?'; malformed UTF-8 becomes U+FFFD (what Windows does for UTF-8).

use super::constants::*;
use encoding_rs::{DecoderResult, EncoderResult, Encoding, EUC_KR, UTF_8, WINDOWS_1252};

/// The encoding behind a Windows codepage number; None if unsupported.
pub fn encoding_for(codepage: u32) -> Option<&'static Encoding> {
    match codepage {
        CP_ACP | CP_OEMCP | CP_MACCP | CP_THREAD_ACP | CP_KOREAN => Some(EUC_KR),
        CP_LATIN1 => Some(WINDOWS_1252),
        CP_UTF8 => Some(UTF_8),
        _ => None,
    }
}

pub fn is_supported(codepage: u32) -> bool {
    encoding_for(codepage).is_some()
}

fn enc_or_default(codepage: u32) -> &'static Encoding {
    encoding_for(codepage).unwrap_or(EUC_KR)
}

/// Decodes to UTF-16. Returns the units and whether any byte sequence was malformed. Unsupported codepages decode
/// as 949.
pub fn decode_utf16(bytes: &[u8], codepage: u32) -> (Vec<u16>, bool) {
    if bytes.is_ascii() {
        return (bytes.iter().map(|&b| b as u16).collect(), false);
    }
    let enc = enc_or_default(codepage);
    let repl: u16 = if enc == UTF_8 { 0xFFFD } else { b'?' as u16 };
    let mut dec = enc.new_decoder_without_bom_handling();
    let cap = dec.max_utf16_buffer_length(bytes.len()).unwrap_or(bytes.len() * 2 + 16);
    let mut out = vec![0u16; cap.max(4)];
    let mut written = 0;
    let mut src = bytes;
    let mut errors = false;
    loop {
        let (res, read, w) = dec.decode_to_utf16_without_replacement(src, &mut out[written..], true);
        written += w;
        src = &src[read..];
        match res {
            DecoderResult::InputEmpty => break,
            DecoderResult::OutputFull => {
                let n = out.len();
                out.resize(n * 2 + 16, 0);
            }
            DecoderResult::Malformed(_, _) => {
                errors = true;
                if written >= out.len() {
                    let n = out.len();
                    out.resize(n * 2 + 16, 0);
                }
                out[written] = repl;
                written += 1;
            }
        }
    }
    out.truncate(written);
    (out, errors)
}

/// Encodes UTF-16 units. Unmappable characters (and unpaired surrogates) become `default`. Returns the bytes and
/// whether the default was used.
pub fn encode_utf16(units: &[u16], codepage: u32, default: u8) -> (Vec<u8>, bool) {
    if units.iter().all(|&u| u < 0x80) {
        return (units.iter().map(|&u| u as u8).collect(), false);
    }
    let enc = enc_or_default(codepage);
    let mut encoder = enc.new_encoder();
    let mut out = vec![0u8; units.len() * 3 + 16];
    let mut written = 0;
    let mut src = units;
    let mut used = false;
    loop {
        let (res, read, w) = encoder.encode_from_utf16_without_replacement(src, &mut out[written..], true);
        written += w;
        src = &src[read..];
        match res {
            EncoderResult::InputEmpty => break,
            EncoderResult::OutputFull => {
                let n = out.len();
                out.resize(n * 2 + 16, 0);
            }
            EncoderResult::Unmappable(_) => {
                used = true;
                if written >= out.len() {
                    let n = out.len();
                    out.resize(n * 2 + 16, 0);
                }
                out[written] = default;
                written += 1;
            }
        }
    }
    out.truncate(written);
    (out, used)
}

pub fn decode(bytes: &[u8], codepage: u32) -> String {
    String::from_utf16_lossy(&decode_utf16(bytes, codepage).0)
}

/// Unmappable characters become '?'.
pub fn encode(s: &str, codepage: u32) -> Vec<u8> {
    if s.is_ascii() {
        return s.as_bytes().to_vec();
    }
    let units: Vec<u16> = s.encode_utf16().collect();
    encode_utf16(&units, codepage, b'?').0
}

pub fn is_lead_byte(b: u8, codepage: u32) -> bool {
    match codepage {
        CP_ACP | CP_OEMCP | CP_MACCP | CP_THREAD_ACP | CP_KOREAN => (0x81..=0xFE).contains(&b),
        _ => false,
    }
}

/// Byte length of each encoded character of `units` (used to avoid splitting a DBCS character on truncation).
pub fn encoded_char_lengths(units: &[u16], codepage: u32, default: u8) -> Vec<usize> {
    let mut lens = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        let n = if (0xD800..0xDC00).contains(&units[i]) && i + 1 < units.len() && (0xDC00..0xE000).contains(&units[i + 1]) { 2 } else { 1 };
        lens.push(encode_utf16(&units[i..i + n], codepage, default).0.len());
        i += n;
    }
    lens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hangul_round_trip_949() {
        let s = "안녕하세요 App 내비";
        let b = encode(s, 949);
        assert_eq!(&b[..2], &[0xBE, 0xC8]); // '안' in KS X 1001
        assert_eq!(decode(&b, 0), s);
        assert_eq!(decode(&b, 1), s);
        // UHC extension (not in KS X 1001): '똠' = 0x8C 0x63
        assert_eq!(encode("똠", 949), vec![0x8C, 0x63]);
        assert_eq!(decode(&[0x8C, 0x63], 949), "똠");
    }

    #[test]
    fn unmappable_becomes_question_mark() {
        assert_eq!(encode("a\u{0E01}b", 949), b"a?b".to_vec());
        let (b, used) = encode_utf16(&[0x41, 0xD800, 0x42], 949, b'#');
        assert_eq!(b, b"A#B".to_vec());
        assert!(used);
        assert_eq!(encode("€", 1252), vec![0x80]);
        assert_eq!(encode("한", 1252), b"?".to_vec());
    }

    #[test]
    fn malformed_decode() {
        let (u, err) = decode_utf16(&[0x41, 0xB0], 949);
        assert!(err);
        assert_eq!(u, vec![0x41, b'?' as u16]);
        let (u, err) = decode_utf16(&[0xFF, 0x41], 65001);
        assert!(err);
        assert_eq!(u, vec![0xFFFD, 0x41]);
    }

    #[test]
    fn utf8_and_lead_bytes() {
        assert_eq!(decode("가".as_bytes(), 65001), "가");
        assert_eq!(encode("가", 65001), "가".as_bytes().to_vec());
        assert!(is_lead_byte(0x81, 949) && is_lead_byte(0xFE, 0) && !is_lead_byte(0x80, 949) && !is_lead_byte(0xFF, 949));
        assert!(!is_lead_byte(0xB0, 1252));
        assert_eq!(encoded_char_lengths(&[0x41, 0xAC00], 949, b'?'), vec![1, 2]);
    }
}
