//! Loose version comparison plus the two range syntaxes mods use:
//! Fabric/Quilt predicates (`>=1.2`, `~1.2.3`, `1.20.x`, arrays = OR)
//! and Maven ranges used by Forge/NeoForge (`[1.0,2.0)`).

use std::cmp::Ordering;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Num(u64),
    Text(String),
}

/// Splits `1.20.1-beta.3+build.7` into comparable parts. Build metadata after `+`
/// is dropped. A pre-release tag (`-beta`) sorts before the plain release.
fn parts(v: &str) -> (Vec<Part>, Option<Vec<Part>>) {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let v = v.split('+').next().unwrap_or(v);
    let (main, pre) = match v.split_once('-') {
        Some((m, p)) => (m, Some(p)),
        None => (v, None),
    };
    (split(main), pre.map(split))
}

fn split(s: &str) -> Vec<Part> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_num: Option<bool> = None;
    for ch in s.chars() {
        if ch == '.' || ch == '_' || ch == '-' {
            push(&mut out, &mut cur);
            cur_num = None;
            continue;
        }
        let is_num = ch.is_ascii_digit();
        if cur_num.is_some_and(|n| n != is_num) {
            push(&mut out, &mut cur);
        }
        cur_num = Some(is_num);
        cur.push(ch);
    }
    push(&mut out, &mut cur);
    out
}

fn push(out: &mut Vec<Part>, cur: &mut String) {
    if cur.is_empty() {
        return;
    }
    match cur.parse::<u64>() {
        Ok(n) => out.push(Part::Num(n)),
        Err(_) => out.push(Part::Text(cur.to_ascii_lowercase())),
    }
    cur.clear();
}

fn cmp_parts(a: &[Part], b: &[Part]) -> Ordering {
    let n = a.len().max(b.len());
    for i in 0..n {
        let x = a.get(i).unwrap_or(&Part::Num(0));
        let y = b.get(i).unwrap_or(&Part::Num(0));
        let o = match (x, y) {
            (Part::Num(x), Part::Num(y)) => x.cmp(y),
            (Part::Text(x), Part::Text(y)) => x.cmp(y),
            (Part::Num(_), Part::Text(_)) => Ordering::Greater,
            (Part::Text(_), Part::Num(_)) => Ordering::Less,
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    Ordering::Equal
}

pub fn compare(a: &str, b: &str) -> Ordering {
    let (am, ap) = parts(a);
    let (bm, bp) = parts(b);
    match cmp_parts(&am, &bm) {
        Ordering::Equal => match (ap, bp) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(x), Some(y)) => cmp_parts(&x, &y),
        },
        o => o,
    }
}

/// Fabric/Quilt dependency predicate. `any_of` is a list because fabric.mod.json
/// allows an array of predicates meaning OR.
pub fn fabric_matches(any_of: &[String], version: &str) -> bool {
    if any_of.is_empty() {
        return true;
    }
    any_of.iter().any(|p| fabric_single(p, version))
}

fn fabric_single(pred: &str, version: &str) -> bool {
    // Space separated terms are AND.
    pred.split_whitespace()
        .all(|term| fabric_term(term, version))
}

fn fabric_term(term: &str, v: &str) -> bool {
    let term = term.trim();
    if term.is_empty() || term == "*" {
        return true;
    }
    let ops = [">=", "<=", ">", "<", "=", "~", "^"];
    for op in ops {
        if let Some(rest) = term.strip_prefix(op) {
            let rest = rest.trim();
            return match op {
                ">=" => compare(v, rest) != Ordering::Less,
                "<=" => compare(v, rest) != Ordering::Greater,
                ">" => compare(v, rest) == Ordering::Greater,
                "<" => compare(v, rest) == Ordering::Less,
                "=" => wildcard_eq(rest, v),
                "~" => tilde(rest, v),
                "^" => caret(rest, v),
                _ => true,
            };
        }
    }
    wildcard_eq(term, v)
}

/// `1.20.x` matches any 1.20 patch, `1.20.1` matches exactly (ignoring build metadata).
fn wildcard_eq(pattern: &str, v: &str) -> bool {
    if pattern.contains(['x', 'X', '*']) {
        let pp: Vec<&str> = pattern.split('.').collect();
        let vp: Vec<&str> = v.split(['.', '-', '+']).collect();
        for (i, p) in pp.iter().enumerate() {
            if matches!(*p, "x" | "X" | "*") {
                return true;
            }
            if vp.get(i) != Some(p) {
                return false;
            }
        }
        return true;
    }
    compare(pattern, v) == Ordering::Equal
}

fn numeric_prefix(v: &str) -> Vec<u64> {
    let (main, _) = parts(v);
    main.iter()
        .map_while(|p| match p {
            Part::Num(n) => Some(*n),
            _ => None,
        })
        .collect()
}

fn tilde(base: &str, v: &str) -> bool {
    if compare(v, base) == Ordering::Less {
        return false;
    }
    let b = numeric_prefix(base);
    let x = numeric_prefix(v);
    // ~1.2.3 -> same major.minor
    let keep = if b.len() >= 2 { 2 } else { 1 };
    b.iter().take(keep).zip(x.iter()).all(|(a, c)| a == c) && x.len() >= keep.min(b.len())
}

fn caret(base: &str, v: &str) -> bool {
    if compare(v, base) == Ordering::Less {
        return false;
    }
    let b = numeric_prefix(base);
    let x = numeric_prefix(v);
    match (b.first(), x.first()) {
        (Some(0), Some(0)) => b.get(1) == x.get(1),
        (Some(a), Some(c)) => a == c,
        _ => true,
    }
}

/// Maven version range as used in mods.toml: `[1.0,2.0)`, `[1.0,)`, `(,2.0]`,
/// `[1.0]`, several ranges joined by commas, or a bare version (treated as a minimum).
pub fn maven_matches(range: &str, v: &str) -> bool {
    let range = range.trim();
    if range.is_empty() || range == "*" {
        return true;
    }
    if !range.starts_with(['[', '(']) {
        // Bare version: in Maven (and Forge) that's a soft "prefer this",
        // which any version satisfies.
        let _ = v;
        return true;
    }
    // Split into individual bracketed ranges.
    let mut ranges = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    for (i, ch) in range.char_indices() {
        match ch {
            '[' | '(' => {
                if depth == 0 {
                    start = i;
                }
                depth += 1;
            }
            ']' | ')' => {
                depth -= 1;
                if depth == 0 {
                    ranges.push(&range[start..=i]);
                }
            }
            _ => {}
        }
    }
    ranges.iter().any(|r| maven_single(r, v))
}

fn maven_single(r: &str, v: &str) -> bool {
    let lo_inc = r.starts_with('[');
    let hi_inc = r.ends_with(']');
    let inner = &r[1..r.len() - 1];
    match inner.split_once(',') {
        None => compare(v, inner.trim()) == Ordering::Equal,
        Some((lo, hi)) => {
            let lo = lo.trim();
            let hi = hi.trim();
            let lo_ok = lo.is_empty()
                || match compare(v, lo) {
                    Ordering::Greater => true,
                    Ordering::Equal => lo_inc,
                    Ordering::Less => false,
                };
            let hi_ok = hi.is_empty()
                || match compare(v, hi) {
                    Ordering::Less => true,
                    Ordering::Equal => hi_inc,
                    Ordering::Greater => false,
                };
            lo_ok && hi_ok
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordering() {
        assert_eq!(compare("1.20.1", "1.20"), Ordering::Greater);
        assert_eq!(compare("1.20", "1.20.0"), Ordering::Equal);
        assert_eq!(compare("0.15.11", "0.15.2"), Ordering::Greater);
        assert_eq!(compare("1.0.0-beta.2", "1.0.0"), Ordering::Less);
        assert_eq!(compare("1.0.0-beta.10", "1.0.0-beta.2"), Ordering::Greater);
        assert_eq!(compare("2.1+mc1.20", "2.1"), Ordering::Equal);
    }

    #[test]
    fn fabric() {
        let p = |s: &str| vec![s.to_string()];
        assert!(fabric_matches(&p(">=0.15.0"), "0.16.5"));
        assert!(!fabric_matches(&p(">=0.15.0"), "0.14.9"));
        assert!(fabric_matches(&p("~1.20"), "1.20.4"));
        assert!(!fabric_matches(&p("~1.20.1"), "1.21"));
        assert!(fabric_matches(&p("1.20.x"), "1.20.6"));
        assert!(fabric_matches(&p(">=1.20 <1.21"), "1.20.4"));
        assert!(!fabric_matches(&p(">=1.20 <1.21"), "1.21.1"));
        assert!(fabric_matches(&p("*"), "anything"));
        assert!(fabric_matches(
            &["1.19.2".into(), "1.20.1".into()],
            "1.20.1"
        ));
        assert!(fabric_matches(&p("^0.5.1"), "0.5.9"));
        assert!(!fabric_matches(&p("^0.5.1"), "0.6.0"));
    }

    #[test]
    fn maven() {
        assert!(maven_matches("[1.21,1.21.2)", "1.21.1"));
        assert!(!maven_matches("[1.21,1.21.2)", "1.21.2"));
        assert!(maven_matches("[47,)", "47.2.0"));
        assert!(!maven_matches("[47,)", "46.0.1"));
        assert!(maven_matches("[1.0]", "1.0"));
        assert!(maven_matches("(,1.0],[1.2,)", "1.3"));
        assert!(!maven_matches("(,1.0],[1.2,)", "1.1"));
        assert!(maven_matches("1.5", "1.6"));
        assert!(maven_matches("1.5", "1.4"));
    }
}
