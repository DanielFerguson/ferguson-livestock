use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdCampaign {
    pub source: String,
    pub medium: Option<String>,
    pub campaign: Option<String>,
}

impl AdCampaign {
    pub const COOKIE: &'static str = "fl_campaign";
    pub const META: &'static str = "meta";
    pub const DAYS: i64 = 90;

    pub fn from_tags(source: Option<&str>, medium: Option<&str>, campaign: Option<&str>) -> Option<Self> {
        let source = sanitize_tag(source?, 100)?.to_lowercase();
        let medium = medium.and_then(|m| sanitize_tag(m, 100)).map(|m| m.to_lowercase());
        let campaign = campaign.and_then(|c| sanitize_tag(c, 150));

        Some(Self {
            source,
            medium,
            campaign,
        })
    }

    pub fn from_cookie_value(raw: &str) -> Option<Self> {
        let mut source = None;
        let mut medium = None;
        let mut campaign = None;

        for pair in raw.split('&') {
            let Some((key, value)) = pair.split_once('=') else {
                continue;
            };
            let decoded = percent_decode(value);
            match key {
                "source" => source = Some(decoded),
                "medium" => medium = Some(decoded),
                "campaign" => campaign = Some(decoded),
                _ => {}
            }
        }

        Self::from_tags(source.as_deref(), medium.as_deref(), campaign.as_deref())
    }

    pub fn cookie_value(&self) -> String {
        let mut pairs = vec![format!("source={}", percent_encode(&self.source))];

        if let Some(medium) = &self.medium {
            pairs.push(format!("medium={}", percent_encode(medium)));
        }

        if let Some(campaign) = &self.campaign {
            pairs.push(format!("campaign={}", percent_encode(campaign)));
        }

        pairs.join("&")
    }
}

fn sanitize_tag(value: &str, max_chars: usize) -> Option<String> {
    let cleaned: String = value
        .chars()
        .filter(|c| !matches!(*c as u32, 0x00..=0x1F | 0x7F))
        .collect();
    let trimmed = cleaned.trim();

    if trimmed.is_empty() {
        return None;
    }

    Some(trimmed.chars().take(max_chars).collect())
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());

    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }

    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;

    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3])
                    && let Ok(val) = u8::from_str_radix(hex_str, 16)
                {
                    out.push(val);
                    i += 3;
                    continue;
                }
                out.push(bytes[i]);
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }

    String::from_utf8_lossy(&out).into_owned()
}
