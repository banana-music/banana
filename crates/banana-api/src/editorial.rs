//! Editorial note cleanup. Applies to Apple editorial HTML notes only, never
//! to track titles, artist names or album names.

use banana_core::track::PlainText;

/// Strips tags, decodes `&amp; &lt; &gt; &quot; &#39; &nbsp;` and numeric
/// entities, then collapses whitespace.
pub fn editorial_to_plain(html: &str) -> PlainText {
    let without_tags = strip_tags(html);
    let decoded = decode_entities(&without_tags);
    let collapsed = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
    PlainText::sanitize(&collapsed)
}

fn strip_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        if c == '<' {
            for skipped in chars.by_ref() {
                if skipped == '>' {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn decode_entities(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '&' {
            // Look for a terminating ';' within a small window.
            let limit = (i + 12).min(chars.len());
            if let Some(rel) = (i + 1..limit).find(|&j| chars[j] == ';') {
                let entity: String = chars[i + 1..rel].iter().collect();
                if let Some(decoded) = decode_one(&entity) {
                    out.push(decoded);
                    i = rel + 1;
                    continue;
                }
            }
            out.push('&');
            i += 1;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn decode_one(entity: &str) -> Option<char> {
    match entity {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" | "#39" | "#x27" | "#X27" => Some('\''),
        "nbsp" => Some(' '),
        _ => {
            if let Some(rest) = entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
            {
                u32::from_str_radix(rest, 16).ok().and_then(char::from_u32)
            } else if let Some(rest) = entity.strip_prefix('#') {
                rest.parse::<u32>().ok().and_then(char::from_u32)
            } else {
                None
            }
        }
    }
}
