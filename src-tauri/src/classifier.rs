use sha2::{Digest, Sha256};

use crate::models::ContentType;

/// Compute SHA-256 hex digest for deduplication (exact content bytes).
pub fn compute_hash(prefix: &str, data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(prefix.as_bytes());
    hasher.update(b":");
    hasher.update(data);
    let result = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in result {
        hex.push_str(&format!("{:02x}", b));
    }
    hex
}

/// Produce a bounded preview string (up to ~800 chars) for fast card rendering.
pub fn make_text_preview(text: &str) -> String {
    const MAX_CHARS: usize = 800;
    let mut iter = text.chars();
    let preview: String = iter.by_ref().take(MAX_CHARS).collect();
    if iter.next().is_some() {
        format!("{}…", preview)
    } else {
        preview
    }
}

/// Classify a plain text clipboard entry into Color, Link, Code, or Text.
pub fn classify_text(text: &str) -> ContentType {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return ContentType::Text;
    }

    if is_color_literal(trimmed) {
        return ContentType::Color;
    }

    if is_single_url(trimmed) {
        return ContentType::Link;
    }

    if looks_like_code(trimmed) {
        return ContentType::Code;
    }

    ContentType::Text
}

pub fn is_color_literal(s: &str) -> bool {
    if s.len() > 48 || s.contains('\n') {
        return false;
    }
    // Hex color: #RGB, #RGBA, #RRGGBB, #RRGGBBAA
    if let Some(hex) = s.strip_prefix('#') {
        if matches!(hex.len(), 3 | 4 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return true;
        }
    }
    let lower = s.to_ascii_lowercase();
    if (lower.starts_with("rgb(")
        || lower.starts_with("rgba(")
        || lower.starts_with("hsl(")
        || lower.starts_with("hsla("))
        && lower.ends_with(')')
    {
        return true;
    }
    false
}

pub fn is_single_url(s: &str) -> bool {
    if s.contains('\n') || s.contains('\r') || s.contains(char::is_whitespace) {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("ftp://")) {
        return false;
    }
    let after_scheme = lower.split_once("://").map(|x| x.1).unwrap_or("");
    let host = after_scheme.split('/').next().unwrap_or("");
    !host.is_empty() && (host.contains('.') || host.starts_with("localhost"))
}

pub fn looks_like_code(s: &str) -> bool {
    // Reject obvious Windows/Unix file paths on a single line
    if !s.contains('\n') {
        let bytes = s.as_bytes();
        if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/') {
            return false;
        }
        if s.starts_with('/') && !s.contains(' ') {
            return false;
        }
    }

    // JSON object / array
    if (s.starts_with('{') && s.ends_with('}') && s.contains(':'))
        || (s.starts_with('[') && s.ends_with(']') && (s.contains('{') || s.contains('"')))
    {
        return true;
    }

    let mut score = 0i32;

    let strong_prefixes = [
        "import ", "export ", "const ", "let ", "var ", "function ", "async function ",
        "fn ", "pub fn ", "struct ", "enum ", "impl ", "use ",
        "def ", "class ", "from ", "SELECT ", "INSERT ", "UPDATE ", "DELETE ",
        "CREATE TABLE", "#include", "package ", "interface ", "type ",
        "<!DOCTYPE", "<html", "<div", "<svg",
    ];
    for line in s.lines().take(12) {
        let lt = line.trim_start();
        if strong_prefixes.iter().any(|p| lt.starts_with(p)) {
            score += 2;
        }
        if lt.ends_with(';') || lt.ends_with('{') || lt.ends_with("=> {") {
            score += 1;
        }
    }

    if s.contains("=>") || s.contains("::") || s.contains("->") || s.contains("===") || s.contains("!==") {
        score += 2;
    }
    if s.contains('{') && s.contains('}') {
        score += 1;
    }

    score >= 3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_colors() {
        assert_eq!(classify_text("#4D80E8"), ContentType::Color);
        assert_eq!(classify_text("#fff"), ContentType::Color);
        assert_eq!(classify_text("rgb(77, 128, 232)"), ContentType::Color);
        assert_eq!(classify_text("rgba(0, 0, 0, 0.5)"), ContentType::Color);
    }

    #[test]
    fn classifies_links() {
        assert_eq!(classify_text("https://github.com/gangz1o/Clipaste"), ContentType::Link);
        assert_eq!(classify_text("http://localhost:1420/test"), ContentType::Link);
        assert_eq!(classify_text("Check https://example.com now"), ContentType::Text);
    }

    #[test]
    fn classifies_code_and_plain_text() {
        assert_eq!(
            classify_text("pub fn main() {\n    println!(\"hello\");\n}"),
            ContentType::Code
        );
        assert_eq!(
            classify_text("{\"name\": \"clipaste\", \"version\": 1}"),
            ContentType::Code
        );
        assert_eq!(
            classify_text("D:\\Project\\Clipaste-Windows\\README.md"),
            ContentType::Text
        );
        assert_eq!(classify_text("今天下午三点开会"), ContentType::Text);
    }
}
