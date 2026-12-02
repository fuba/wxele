//! UTF-8 URI fragments for package hyperlink relationship targets (RFC 3986).
use crate::Result;

pub(super) fn decode(value: &str) -> Result<String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = |b: u8| (b as char).to_digit(16).map(|v| v as u8);
            let high = bytes.get(at + 1).copied().and_then(hex);
            let low = bytes.get(at + 2).copied().and_then(hex);
            let (Some(high), Some(low)) = (high, low) else {
                return Err("内部リンクのURIエスケープが不正です".into());
            };
            decoded.push(high * 16 + low);
            at += 3;
        } else {
            decoded.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(decoded).map_err(|_| "内部リンクのURIがUTF-8ではありません".into())
}

pub(super) fn encode(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/?".contains(&b) {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 15) as usize] as char);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_percent_hash_and_plus_have_distinct_uri_meanings() {
        let raw = "'売上 % # + 😀'!$A$1:$B$2";
        let encoded = encode(raw);
        assert!(encoded.contains("%20%25%20%23%20+%20%F0%9F%98%80"));
        assert_eq!(decode(&encoded).unwrap(), raw);
        assert_eq!(encode("#REF!"), "%23REF!");
        assert_eq!(decode("%2520").unwrap(), "%20");
        for bad in ["%", "%1", "%GG", "%FF", "%C0%AF"] {
            assert!(decode(bad).is_err(), "{bad}");
        }
    }
}
