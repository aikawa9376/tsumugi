//! Match bytes before decoding. Keep enough lookahead to finish any match
//! beginning in the part of a stream we can return.
use super::{Entries, OUTPUT_LIMIT, ProjectSecretKind};
use aho_corasick::AhoCorasick;
use base64::{Engine, engine::general_purpose::*};
use tokio::io::{AsyncRead, AsyncReadExt};

pub(super) struct Mask(AhoCorasick);

fn patterns(text: &str, out: &mut Vec<String>) {
    out.push(text.into());
    let json = serde_json::to_string(text).expect("string");
    out.push(json[1..json.len() - 1].into());
    for hex in [b"0123456789ABCDEF", b"0123456789abcdef"] {
        for all in [false, true] {
            let mut encoded = String::new();
            for byte in text.bytes() {
                if !all && (byte.is_ascii_alphanumeric() || b"-._~".contains(&byte)) {
                    encoded.push(byte as char)
                } else {
                    encoded.extend([
                        '%',
                        hex[(byte >> 4) as usize] as char,
                        hex[(byte & 15) as usize] as char,
                    ]);
                }
            }
            out.push(encoded);
        }
    }
    for engine in [STANDARD, URL_SAFE] {
        out.push(engine.encode(text));
        out.push(engine.encode(text).trim_end_matches('=').into());
        // A Base64 character holds six bits. Skip the first partial group and
        // stop before the last group that might include a neighbouring byte.
        for prefix in 0usize..3 {
            let bytes = format!("{}{text}", " ".repeat(prefix));
            out.push(engine.encode(&bytes)[(8 * prefix).div_ceil(6)..8 * bytes.len() / 6].into());
        }
    }
}

impl Mask {
    pub fn new(entries: &Entries) -> Result<Self, String> {
        let mut forms = Vec::new();
        for entry in entries
            .values()
            .filter(|e| e.kind == ProjectSecretKind::Secret)
        {
            let text = entry.value.expose();
            patterns(text, &mut forms);
            if text.contains('\n') {
                forms.extend(
                    text.lines()
                        .filter(|line| line.len() >= 8)
                        .map(String::from),
                );
            }
        }
        forms.sort_unstable();
        forms.dedup();
        AhoCorasick::builder()
            .kind(Some(aho_corasick::AhoCorasickKind::ContiguousNFA))
            .build(forms)
            .map(Self)
            .map_err(|_| "Cannot prepare output masking".into())
    }

    pub async fn capture(
        &self,
        mut input: impl AsyncRead + Unpin,
    ) -> Result<(String, bool), String> {
        // Masking may shrink the output. Bound raw capture independently
        // and reserve the longest pattern as lookahead if the pipe overflows.
        const CAPTURE: usize = 2 * OUTPUT_LIMIT;
        let limit = CAPTURE + self.0.max_pattern_len();
        let mut overflow = false;
        let mut bytes = Vec::new();
        let mut chunk = [0; 8192];
        loop {
            let n = input
                .read(&mut chunk)
                .await
                .map_err(|_| "Cannot read command output")?;
            if n == 0 {
                break;
            }
            let kept = n.min(limit - bytes.len());
            overflow |= kept < n;
            bytes.extend_from_slice(&chunk[..kept]);
        }
        Ok(self.redact(&bytes, if overflow { CAPTURE } else { bytes.len() }))
    }

    fn redact(&self, bytes: &[u8], n: usize) -> (String, bool) {
        // Keep the longest match at each offset and merge overlapping ranges
        // so one replacement cannot expose the tail of another Secret.
        let mut ends = vec![0; n];
        for hit in self.0.find_overlapping_iter(bytes) {
            if let Some(end) = ends.get_mut(hit.start()) {
                *end = (*end).max(hit.end());
            }
        }
        let mut output = Vec::new();
        let mut until = 0;
        for (i, end) in ends.into_iter().enumerate() {
            if i >= until {
                if end > i {
                    output.extend_from_slice(b"***")
                } else {
                    output.push(bytes[i])
                }
            }
            until = until.max(end);
        }
        let mut text = String::from_utf8_lossy(&output).into_owned();
        let cut = bytes.len() > n || text.len() > OUTPUT_LIMIT;
        text.truncate(text.floor_char_boundary(OUTPUT_LIMIT));
        (text, cut)
    }
}

#[test]
fn masking_keeps_a_contiguous_nfa_even_for_a_few_patterns() {
    assert_eq!(
        Mask::new(&Entries::new()).unwrap().0.kind(),
        aho_corasick::AhoCorasickKind::ContiguousNFA
    );
}
