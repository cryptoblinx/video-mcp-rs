//! Short errors for the agent: no absolute paths, a hard character cap.

use std::path::Path;

/// Longest error text returned to the agent.
pub const MAX_ERROR_CHARS: usize = 300;

/// Replace every spelling of `root` with `<root>`, drop Windows verbatim prefixes,
/// collapse whitespace and cut to [`MAX_ERROR_CHARS`] on a character boundary.
pub fn clean(msg: &str, root: &Path) -> String {
    let mut s = msg.to_owned();
    let raw = root.to_string_lossy().into_owned();
    let plain = raw.trim_start_matches(r"\\?\").to_owned();
    let mut spellings = vec![
        raw.clone(),
        plain.clone(),
        plain.replace('\\', "/"),
        plain.replace('\\', "\\\\"),
    ];
    spellings.sort_by_key(|v| std::cmp::Reverse(v.len()));
    spellings.dedup();
    for sp in spellings.iter().filter(|v| !v.is_empty()) {
        s = s.replace(sp.as_str(), "<root>");
    }
    s = s.replace(r"\\?\", "");
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate(&s, MAX_ERROR_CHARS)
}

/// Cut to at most `max` characters, ending with `…` when cut.
pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}
