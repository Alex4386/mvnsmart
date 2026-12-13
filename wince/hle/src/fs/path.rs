//! CE path handling: normalisation, component splitting, case-insensitive comparison, wildcards, device names.

/// Splits a CE path into normalised components ("." dropped, ".." resolved, '/' accepted, relative = from root).
pub fn components(path: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in path.split(['\\', '/']) {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            p => out.push(p.to_string()),
        }
    }
    out
}

/// Builds "\\a\\b" from components ("\\" for none).
pub fn join(comps: &[String]) -> String {
    if comps.is_empty() {
        return "\\".to_string();
    }
    let mut s = String::new();
    for c in comps {
        s.push('\\');
        s.push_str(c);
    }
    s
}

pub fn normalize(path: &str) -> String {
    join(&components(path))
}

/// Case-insensitive equality of path components (CE file systems fold case).
pub fn eq_ci(a: &str, b: &str) -> bool {
    a.chars().map(fold).eq(b.chars().map(fold))
}

fn fold(c: char) -> char {
    if c.is_ascii() { c.to_ascii_lowercase() } else { c.to_lowercase().next().unwrap_or(c) }
}

/// Lower-cased key for maps keyed by path.
pub fn key(path: &str) -> String {
    normalize(path).to_lowercase()
}

/// True if `prefix` (components) is a prefix of `comps`, case-insensitively.
pub fn has_prefix(comps: &[String], prefix: &[String]) -> bool {
    prefix.len() <= comps.len() && prefix.iter().zip(comps).all(|(a, b)| eq_ci(a, b))
}

/// Windows wildcard match (case-insensitive): '*' any run, '?' one character. "*.*" matches every name, and a
/// pattern ending in ".*" also matches names without an extension ("foo.*" matches "foo").
pub fn wildcard_match(pattern: &str, name: &str) -> bool {
    if pattern == "*" || pattern == "*.*" {
        return true;
    }
    let p: Vec<char> = pattern.chars().map(fold).collect();
    let n: Vec<char> = name.chars().map(fold).collect();
    if glob(&p, &n) {
        return true;
    }
    // "base.*" also matches "base" (no dot).
    if p.len() >= 2 && p[p.len() - 2..] == ['.', '*'] && !n.contains(&'.') {
        return glob(&p[..p.len() - 2], &n);
    }
    false
}

fn glob(p: &[char], n: &[char]) -> bool {
    let (mut pi, mut ni) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ni));
            pi += 1;
        } else if let Some((sp, sn)) = star {
            pi = sp + 1;
            ni = sn + 1;
            star = Some((sp, sn + 1));
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// True if every component is a legal file name: no wildcards, no `<>|":`, no control characters.
pub fn valid_names(comps: &[String]) -> bool {
    comps.iter().all(|c| !c.chars().any(|ch| (ch as u32) < 0x20 || super::constants::INVALID_NAME_CHARS.contains(&ch)))
}

pub fn has_wildcards(s: &str) -> bool {
    s.contains(['*', '?'])
}

/// Splits a FindFirstFile spec into (directory components, pattern). The pattern is the last component of the raw
/// string; an empty pattern (spec ends in a separator) is returned as "".
pub fn split_find_spec(spec: &str) -> (Vec<String>, String) {
    let trimmed_end = spec.ends_with(['\\', '/']);
    let mut comps = components(spec);
    if trimmed_end {
        return (comps, String::new());
    }
    let last = spec.rsplit(['\\', '/']).next().unwrap_or("");
    if last == "." || last == ".." || last.is_empty() {
        // "dir\\.." already resolved: the spec names the directory itself.
        let name = comps.pop().unwrap_or_default();
        return (comps, name);
    }
    let pat = comps.pop().unwrap_or_default();
    (comps, pat)
}

/// Recognises serial device names: "COM1:", "COM1", "\\COM1:", "\\$device\\COM1". Returns "COMn:".
pub fn com_port_name(path: &str) -> Option<String> {
    let mut s = path.trim();
    for pre in ["\\$device\\", "\\\\.\\", "\\"] {
        if s.len() >= pre.len() && s[..pre.len()].eq_ignore_ascii_case(pre) {
            s = &s[pre.len()..];
            break;
        }
    }
    let s = s.strip_suffix(':').unwrap_or(s);
    if s.len() < 4 || !s[..3].eq_ignore_ascii_case("COM") {
        return None;
    }
    let num = &s[3..];
    if num.is_empty() || !num.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let n: u32 = num.parse().ok()?;
    Some(format!("COM{n}:"))
}

/// A stream-driver name ("XXXn:", "\\XXXn:", "\\$device\\XXXn") normalized to upper-case "XXXn:". Without the
/// $device prefix the colon is required, so plain file names never match.
pub fn device_name(path: &str) -> Option<String> {
    let mut s = path.trim();
    let mut dev_prefix = false;
    for pre in ["\\$device\\", "$device\\", "\\\\.\\", "\\"] {
        if s.len() >= pre.len() && s[..pre.len()].eq_ignore_ascii_case(pre) {
            dev_prefix = pre.contains("device");
            s = &s[pre.len()..];
            break;
        }
    }
    let body = match s.strip_suffix(':') {
        Some(b) => b,
        None if dev_prefix => s,
        None => return None,
    };
    let b = body.as_bytes();
    if b.len() < 4 || !b[..3].iter().all(u8::is_ascii_alphabetic) || !b[3..].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let n: u32 = body[3..].parse().ok()?;
    Some(format!("{}{n}:", body[..3].to_ascii_uppercase()))
}

/// Other stream-driver names ("XXXn:"), which we do not provide.
pub fn is_device_name(path: &str) -> bool {
    let s = path.trim_start_matches('\\');
    let b = s.as_bytes();
    b.len() == 5 && b[..3].iter().all(|c| c.is_ascii_alphabetic()) && b[3].is_ascii_digit() && b[4] == b':'
}
