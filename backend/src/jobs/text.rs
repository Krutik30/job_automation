//! Text utilities: HTML to plain text, entity decoding, term matching.

/// Decode common HTML entities, including numeric ones.
pub fn decode_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }

    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];

        // Search bytes, not a potentially invalid UTF-8 string slice.
        let end = after
            .as_bytes()
            .iter()
            .take(12)
            .position(|&b| b == b';');

        if let Some(end) = end {
            let entity = &after[1..end];

            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" | "#39" => Some('\''),
                "nbsp" => Some(' '),
                "ndash" => Some('–'),
                "mdash" => Some('—'),
                "rsquo" | "lsquo" => Some('\''),
                "rdquo" | "ldquo" => Some('"'),
                "bull" | "middot" => Some('•'),
                "hellip" => Some('…'),

                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }

                _ if entity.starts_with('#') => {
                    entity[1..]
                        .parse::<u32>()
                        .ok()
                        .and_then(char::from_u32)
                }

                _ => None,
            };

            if let Some(c) = decoded {
                out.push(c);
                rest = &after[end + 1..];
                continue;
            }
        }

        out.push('&');
        rest = &after[1..];
    }

    out.push_str(rest);
    out
}

/// Remove a whole element (opening tag through closing tag), case-insensitive.
fn remove_elements(html: &str, tag: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(html.len());
    let mut cursor = 0;

    while let Some(start_rel) = lower[cursor..].find(&open) {
        let start = cursor + start_rel;
        out.push_str(&html[cursor..start]);
        match lower[start..].find(&close) {
            Some(end_rel) => cursor = start + end_rel + close.len(),
            None => {
                cursor = html.len();
                break;
            }
        }
    }

    if cursor < html.len() {
        out.push_str(&html[cursor..]);
    }
    out
}

const BLOCK_TAGS: &[&str] = &[
    "p", "div", "br", "li", "ul", "ol", "h1", "h2", "h3", "h4", "h5", "h6", "tr", "section",
    "article", "header", "footer", "table", "blockquote", "hr",
];

/// Convert HTML to readable plain text with line breaks and bullets.
pub fn html_to_text(html: &str) -> String {
    // Some APIs (Greenhouse) return entity-encoded HTML.
    let html = if html.contains("&lt;") && !html.contains('<') {
        decode_entities(html)
    } else {
        html.to_string()
    };

    let mut cleaned = html;
    for tag in ["script", "style", "noscript", "svg", "head", "iframe"] {
        cleaned = remove_elements(&cleaned, tag);
    }

    let mut out = String::with_capacity(cleaned.len());
    let mut chars = cleaned.char_indices().peekable();
    let bytes = cleaned.as_str();

    while let Some((i, c)) = chars.next() {
        if c == '<' {
            let end = match bytes[i..].find('>') {
                Some(e) => i + e,
                None => break,
            };
            let raw = &bytes[i + 1..end];
            let name: String = raw
                .trim_start_matches('/')
                .chars()
                .take_while(|ch| ch.is_ascii_alphanumeric())
                .collect::<String>()
                .to_ascii_lowercase();

            if name == "li" && !raw.starts_with('/') {
                out.push_str("\n• ");
            } else if BLOCK_TAGS.contains(&name.as_str()) {
                out.push('\n');
            } else if name == "td" || name == "th" {
                out.push(' ');
            }

            while let Some(&(j, _)) = chars.peek() {
                if j > end {
                    break;
                }
                chars.next();
            }
        } else {
            out.push(c);
        }
    }

    normalize_whitespace(&decode_entities(&out))
}

/// Collapse runs of spaces and blank lines.
pub fn normalize_whitespace(text: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut blank = false;

    for line in text.replace('\r', "").lines() {
        let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.is_empty() || collapsed == "•" {
            if !blank && !lines.is_empty() {
                lines.push(String::new());
            }
            blank = true;
        } else {
            lines.push(collapsed);
            blank = false;
        }
    }

    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Find `term` in `haystack` with word boundaries. Both must already be in
/// the same case. Terms may contain symbols ("c++", "node.js", "ci/cd").
pub fn find_term(haystack: &str, term: &str) -> Option<usize> {
    if term.is_empty() {
        return None;
    }
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(term) {
        let pos = start + rel;
        let end = pos + term.len();
        let before_ok = haystack[..pos].chars().next_back().is_none_or(|c| !is_word_char(c));
        let after = haystack[end..].chars().next();
        let after_ok = match after {
            None => true,
            Some(c) => {
                // Treat "+"/"#" after terms like "c" as part of a different word.
                !is_word_char(c) && !(c == '+' || c == '#')
            }
        };
        if before_ok && after_ok {
            return Some(pos);
        }
        start = pos + term.len().max(1);
        while start < haystack.len() && !haystack.is_char_boundary(start) {
            start += 1;
        }
        if start >= haystack.len() {
            break;
        }
    }
    None
}

pub fn contains_term(haystack: &str, term: &str) -> bool {
    find_term(haystack, term).is_some()
}

pub fn count_term(haystack: &str, term: &str) -> usize {
    let mut count = 0;
    let mut start = 0;
    while start < haystack.len() {
        match find_term(&haystack[start..], term) {
            Some(rel) => {
                count += 1;
                start += rel + term.len().max(1);
                while start < haystack.len() && !haystack.is_char_boundary(start) {
                    start += 1;
                }
            }
            None => break,
        }
    }
    count
}

pub fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut s: String = text.chars().take(max_chars).collect();
        s.push('…');
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_conversion_keeps_structure() {
        let text = html_to_text("<h2>Requirements</h2><ul><li>Rust &amp; Go</li><li>SQL</li></ul>");
        assert!(text.contains("Requirements"));
        assert!(text.contains("• Rust & Go"));
        assert!(text.contains("• SQL"));
    }

    #[test]
    fn encoded_html_is_decoded() {
        let text = html_to_text("&lt;p&gt;Hello&lt;/p&gt;&lt;p&gt;World&lt;/p&gt;");
        assert_eq!(text, "Hello\nWorld");
    }

    #[test]
    fn term_boundaries() {
        assert!(contains_term("experience with c++ and rust", "c++"));
        assert!(contains_term("node.js, react.", "react"));
        assert!(!contains_term("reactive systems", "react"));
        assert!(!contains_term("c++ developer", "c"));
        assert_eq!(count_term("sql, nosql, sql", "sql"), 2);
    }
}
