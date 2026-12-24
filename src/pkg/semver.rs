//! Semantic versions and version requirements.
//!
//! [`Version`] follows semver 2.0: `major.minor.patch[-pre][+build]`, ordered
//! by precedence (pre-releases sort before their release, numeric identifiers
//! numerically). Build metadata does not affect precedence; it only breaks
//! ties so that ordering stays total.
//!
//! [`VersionReq`] uses Cargo's requirement language:
//!
//! | written      | means                                   |
//! |--------------|-----------------------------------------|
//! | `1.2.3`      | `^1.2.3` (a bare version is a caret)    |
//! | `^1.2.3`     | `>=1.2.3, <2.0.0`                       |
//! | `^0.2.3`     | `>=0.2.3, <0.3.0` (0.x: minor is major) |
//! | `^0.0.3`     | `=0.0.3`                                |
//! | `~1.2.3`     | `>=1.2.3, <1.3.0`                       |
//! | `=1.2.3`     | exactly `1.2.3`                         |
//! | `>`, `>=`, `<`, `<=` | comparisons                     |
//! | `1.*`, `*`   | wildcards                               |
//! | `>=1.2, <1.5`| all comparators must match              |
//!
//! Missing minor/patch components widen the range (`^1` is `>=1.0.0, <2.0.0`).
//! A pre-release version only matches a requirement that names a pre-release
//! of the same `major.minor.patch`, so `^1.0` never selects `2.0.0-beta`.

use std::cmp::Ordering;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Identifier {
    Numeric(u64),
    Alpha(String),
}

impl Ord for Identifier {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Identifier::Numeric(a), Identifier::Numeric(b)) => a.cmp(b),
            (Identifier::Numeric(_), Identifier::Alpha(_)) => Ordering::Less,
            (Identifier::Alpha(_), Identifier::Numeric(_)) => Ordering::Greater,
            (Identifier::Alpha(a), Identifier::Alpha(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for Identifier {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Identifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Identifier::Numeric(n) => write!(f, "{n}"),
            Identifier::Alpha(s) => f.write_str(s),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Vec<Identifier>,
    pub build: String,
}

impl Version {
    pub fn new(major: u64, minor: u64, patch: u64) -> Version {
        Version {
            major,
            minor,
            patch,
            pre: Vec::new(),
            build: String::new(),
        }
    }

    pub fn parse(text: &str) -> Result<Version, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("empty version".into());
        }
        let (rest, build) = match text.split_once('+') {
            Some((r, b)) => {
                validate_identifiers(b, "build metadata", false)?;
                (r, b.to_string())
            }
            None => (text, String::new()),
        };
        let (core, pre) = match rest.split_once('-') {
            Some((c, p)) => (c, parse_pre(p)?),
            None => (rest, Vec::new()),
        };
        let parts: Vec<&str> = core.split('.').collect();
        if parts.len() != 3 {
            return Err(format!(
                "`{text}` is not a semantic version (expected major.minor.patch, like 1.0.0)"
            ));
        }
        let number = |s: &str| parse_number(s, text);
        Ok(Version {
            major: number(parts[0])?,
            minor: number(parts[1])?,
            patch: number(parts[2])?,
            pre,
            build,
        })
    }

    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }

    fn core(&self) -> (u64, u64, u64) {
        (self.major, self.minor, self.patch)
    }
}

fn parse_number(s: &str, whole: &str) -> Result<u64, String> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "`{whole}` is not a valid version: `{s}` is not a number"
        ));
    }
    if s.len() > 1 && s.starts_with('0') {
        return Err(format!(
            "`{whole}` is not a valid version: leading zeros are not allowed in `{s}`"
        ));
    }
    s.parse()
        .map_err(|_| format!("`{whole}` is not a valid version: `{s}` is too large"))
}

fn validate_identifiers(s: &str, what: &str, numeric_rule: bool) -> Result<(), String> {
    for id in s.split('.') {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err(format!(
                "invalid {what} `{s}`: identifiers use 0-9, A-Z, a-z and `-`, separated by `.`"
            ));
        }
        if numeric_rule
            && id.len() > 1
            && id.starts_with('0')
            && id.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(format!(
                "invalid {what} `{s}`: numeric identifiers cannot have leading zeros"
            ));
        }
    }
    Ok(())
}

fn parse_pre(s: &str) -> Result<Vec<Identifier>, String> {
    validate_identifiers(s, "pre-release", true)?;
    Ok(s.split('.')
        .map(|id| match id.parse::<u64>() {
            Ok(n) if id.bytes().all(|b| b.is_ascii_digit()) => Identifier::Numeric(n),
            _ => Identifier::Alpha(id.to_string()),
        })
        .collect())
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.core()
            .cmp(&other.core())
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
            .then_with(|| self.build.cmp(&other.build))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            let pre: Vec<String> = self.pre.iter().map(ToString::to_string).collect();
            write!(f, "-{}", pre.join("."))?;
        }
        if !self.build.is_empty() {
            write!(f, "+{}", self.build)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Exact,
    Greater,
    GreaterEq,
    Less,
    LessEq,
    Tilde,
    Caret,
    Wildcard,
}

/// One comparator: an operator and a possibly partial version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparator {
    pub op: Op,
    pub major: u64,
    pub minor: Option<u64>,
    pub patch: Option<u64>,
    pub pre: Vec<Identifier>,
}

/// A conjunction of comparators. An empty list (`*`) matches every release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionReq {
    pub comparators: Vec<Comparator>,
}

impl VersionReq {
    /// `*`: any non-pre-release version.
    pub const STAR: VersionReq = VersionReq {
        comparators: Vec::new(),
    };

    pub fn parse(text: &str) -> Result<VersionReq, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("empty version requirement (use `*` to accept any version)".into());
        }
        if text == "*" {
            return Ok(VersionReq::STAR);
        }
        let mut comparators = Vec::new();
        for part in text.split(',') {
            let part = part.trim();
            if part == "*" {
                continue;
            }
            comparators.push(parse_comparator(part, text)?);
        }
        Ok(VersionReq { comparators })
    }

    /// `^version` — what a bare version in a manifest means.
    pub fn caret(version: &Version) -> VersionReq {
        VersionReq {
            comparators: vec![Comparator {
                op: Op::Caret,
                major: version.major,
                minor: Some(version.minor),
                patch: Some(version.patch),
                pre: version.pre.clone(),
            }],
        }
    }

    /// `=version`.
    pub fn exact(version: &Version) -> VersionReq {
        VersionReq {
            comparators: vec![Comparator {
                op: Op::Exact,
                major: version.major,
                minor: Some(version.minor),
                patch: Some(version.patch),
                pre: version.pre.clone(),
            }],
        }
    }

    pub fn matches(&self, version: &Version) -> bool {
        if !self.comparators.iter().all(|c| c.matches(version)) {
            return false;
        }
        if version.pre.is_empty() {
            return true;
        }
        // Pre-releases only match when a comparator opts into this exact release line.
        self.comparators.iter().any(|c| {
            !c.pre.is_empty()
                && c.major == version.major
                && c.minor == Some(version.minor)
                && c.patch == Some(version.patch)
        })
    }
}

fn parse_comparator(part: &str, whole: &str) -> Result<Comparator, String> {
    let (op, rest) = if let Some(r) = part.strip_prefix(">=") {
        (Op::GreaterEq, r)
    } else if let Some(r) = part.strip_prefix("<=") {
        (Op::LessEq, r)
    } else if let Some(r) = part.strip_prefix('>') {
        (Op::Greater, r)
    } else if let Some(r) = part.strip_prefix('<') {
        (Op::Less, r)
    } else if let Some(r) = part.strip_prefix('=') {
        (Op::Exact, r)
    } else if let Some(r) = part.strip_prefix('~') {
        (Op::Tilde, r)
    } else if let Some(r) = part.strip_prefix('^') {
        (Op::Caret, r)
    } else {
        (Op::Caret, part)
    };
    let rest = rest.trim();
    if rest.is_empty() {
        return Err(format!("`{whole}`: missing a version after the operator"));
    }
    let (core, pre) = match rest.split_once('-') {
        Some((c, p)) => (c, parse_pre(p.split('+').next().unwrap_or(p))?),
        None => (rest.split('+').next().unwrap_or(rest), Vec::new()),
    };
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() > 3 {
        return Err(format!("`{whole}`: `{rest}` has too many components"));
    }
    let wildcard = |s: &str| matches!(s, "*" | "x" | "X");
    let mut numbers: Vec<Option<u64>> = Vec::new();
    let mut saw_wildcard = false;
    for p in &parts {
        if wildcard(p) {
            saw_wildcard = true;
            numbers.push(None);
        } else if saw_wildcard {
            return Err(format!(
                "`{whole}`: a number cannot follow a wildcard in `{rest}`"
            ));
        } else {
            numbers.push(Some(parse_number(p, rest)?));
        }
    }
    let Some(major) = numbers[0] else {
        return Err(format!(
            "`{whole}`: use `*` on its own to accept any version"
        ));
    };
    let minor = numbers.get(1).copied().flatten();
    let patch = numbers.get(2).copied().flatten();
    if !pre.is_empty() && patch.is_none() {
        return Err(format!(
            "`{whole}`: a pre-release requirement needs a full version, like 1.0.0-beta"
        ));
    }
    let op = if saw_wildcard {
        if !matches!(op, Op::Caret) || part.starts_with('^') {
            return Err(format!(
                "`{whole}`: wildcards cannot be combined with operators"
            ));
        }
        Op::Wildcard
    } else {
        op
    };
    Ok(Comparator {
        op,
        major,
        minor,
        patch,
        pre,
    })
}

impl Comparator {
    fn matches(&self, v: &Version) -> bool {
        let (major, minor, patch) = (self.major, self.minor, self.patch);
        let lower = |v: &Version| -> Ordering {
            // Compares v with the comparator's version, filling missing parts with 0.
            let me = Version {
                major,
                minor: minor.unwrap_or(0),
                patch: patch.unwrap_or(0),
                pre: self.pre.clone(),
                build: String::new(),
            };
            Version {
                build: String::new(),
                ..v.clone()
            }
            .cmp(&me)
        };
        match self.op {
            Op::Exact | Op::Wildcard => match (minor, patch) {
                (Some(mi), Some(pa)) => v.core() == (major, mi, pa) && v.pre == self.pre,
                (Some(mi), None) => v.major == major && v.minor == mi,
                _ => v.major == major,
            },
            Op::Greater => match (minor, patch) {
                (Some(_), Some(_)) => lower(v) == Ordering::Greater,
                (Some(mi), None) => v.major > major || (v.major == major && v.minor > mi),
                _ => v.major > major,
            },
            Op::GreaterEq => lower(v) != Ordering::Less,
            Op::Less => lower(v) == Ordering::Less,
            Op::LessEq => match (minor, patch) {
                (Some(_), Some(_)) => lower(v) != Ordering::Greater,
                (Some(mi), None) => v.major < major || (v.major == major && v.minor <= mi),
                _ => v.major <= major,
            },
            Op::Tilde => {
                if lower(v) == Ordering::Less {
                    return false;
                }
                match minor {
                    Some(mi) => v.major == major && v.minor == mi,
                    None => v.major == major,
                }
            }
            Op::Caret => {
                if lower(v) == Ordering::Less {
                    return false;
                }
                match (minor, patch) {
                    _ if major > 0 => v.major == major,
                    (None, _) => v.major == 0,
                    (Some(mi), _) if mi > 0 => v.major == 0 && v.minor == mi,
                    (Some(_), Some(pa)) => v.core() == (0, 0, pa),
                    (Some(_), None) => v.major == 0 && v.minor == 0,
                }
            }
        }
    }
}

impl fmt::Display for Comparator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let op = match self.op {
            Op::Exact => "=",
            Op::Greater => ">",
            Op::GreaterEq => ">=",
            Op::Less => "<",
            Op::LessEq => "<=",
            Op::Tilde => "~",
            Op::Caret => "^",
            Op::Wildcard => "",
        };
        write!(f, "{op}{}", self.major)?;
        match self.minor {
            Some(mi) => write!(f, ".{mi}")?,
            None if self.op == Op::Wildcard => return write!(f, ".*"),
            None => return Ok(()),
        }
        match self.patch {
            Some(pa) => write!(f, ".{pa}")?,
            None if self.op == Op::Wildcard => return write!(f, ".*"),
            None => return Ok(()),
        }
        if !self.pre.is_empty() {
            let pre: Vec<String> = self.pre.iter().map(ToString::to_string).collect();
            write!(f, "-{}", pre.join("."))?;
        }
        Ok(())
    }
}

impl fmt::Display for VersionReq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.comparators.is_empty() {
            return f.write_str("*");
        }
        for (i, c) in self.comparators.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{c}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn m(req: &str, version: &str) -> bool {
        VersionReq::parse(req).unwrap().matches(&v(version))
    }

    #[test]
    fn parsing() {
        assert_eq!(v("1.2.3"), Version::new(1, 2, 3));
        assert_eq!(
            v("1.0.0-alpha.1+build.5").to_string(),
            "1.0.0-alpha.1+build.5"
        );
        for bad in [
            "1.2", "1.2.3.4", "01.2.3", "1.2.x", "", "1.2.3-", "1.2.3-01", "a.b.c", "1.2.3+",
        ] {
            assert!(Version::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn ordering() {
        let ordered = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1",
            "1.1.0",
            "2.0.0",
            "10.0.0",
        ];
        for pair in ordered.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
        }
        assert_eq!(v("1.0.0+a").cmp(&v("1.0.0")), Ordering::Greater);
    }

    #[test]
    fn caret() {
        assert!(m("1.2.3", "1.2.3"));
        assert!(m("1.2.3", "1.9.0"));
        assert!(!m("1.2.3", "2.0.0"));
        assert!(!m("1.2.3", "1.2.2"));
        assert!(m("^0.2.3", "0.2.9"));
        assert!(!m("^0.2.3", "0.3.0"));
        assert!(m("0.1.0", "0.1.5"));
        assert!(!m("0.1.0", "0.2.0"));
        assert!(m("^0.0.3", "0.0.3"));
        assert!(!m("^0.0.3", "0.0.4"));
        assert!(m("^0.0", "0.0.7"));
        assert!(!m("^0.0", "0.1.0"));
        assert!(m("^0", "0.9.9"));
        assert!(!m("^0", "1.0.0"));
        assert!(m("^1", "1.9.9"));
        assert!(m("^1.2", "1.2.0"));
        assert!(!m("^1.2", "1.1.9"));
    }

    #[test]
    fn other_operators() {
        assert!(m("~1.2.3", "1.2.9"));
        assert!(!m("~1.2.3", "1.3.0"));
        assert!(m("~1", "1.9.0"));
        assert!(m("=1.2.3", "1.2.3"));
        assert!(!m("=1.2.3", "1.2.4"));
        assert!(m("=1.2", "1.2.7"));
        assert!(m(">1.2.3", "1.2.4"));
        assert!(!m(">1.2.3", "1.2.3"));
        assert!(!m(">1.2", "1.2.9"));
        assert!(m(">1.2", "1.3.0"));
        assert!(m(">=1.2", "1.2.0"));
        assert!(m("<1.2", "1.1.9"));
        assert!(!m("<1.2", "1.2.0"));
        assert!(m("<=1.2", "1.2.9"));
        assert!(!m("<=1.2", "1.3.0"));
        assert!(m(">=1.2, <1.5", "1.4.0"));
        assert!(!m(">=1.2, <1.5", "1.5.0"));
        assert!(m("*", "3.4.5"));
        assert!(m("1.*", "1.4.5"));
        assert!(!m("1.*", "2.0.0"));
        assert!(m("1.2.*", "1.2.5"));
        assert!(!m("1.2.*", "1.3.0"));
    }

    #[test]
    fn prereleases() {
        assert!(!m("^1.0", "2.0.0-beta"));
        assert!(!m("*", "1.0.0-alpha"));
        assert!(!m(">=1.0.0", "1.1.0-alpha"));
        assert!(m("^1.0.0-alpha", "1.0.0-beta"));
        assert!(m("^1.0.0-alpha", "1.0.0"));
        assert!(!m("^1.0.0-alpha", "1.1.0-alpha"));
        assert!(m("=1.0.0-rc.1", "1.0.0-rc.1"));
    }

    #[test]
    fn display_and_errors() {
        assert_eq!(VersionReq::parse("0.1.0").unwrap().to_string(), "^0.1.0");
        assert_eq!(
            VersionReq::parse(">= 1.2 , < 2").unwrap().to_string(),
            ">=1.2, <2"
        );
        assert_eq!(VersionReq::parse("1.*").unwrap().to_string(), "1.*");
        assert_eq!(VersionReq::parse("*").unwrap().to_string(), "*");
        for bad in ["", ">=", "1.2.3.4", "^1.*", "x", "1.*.3", "abc", "1.0-beta"] {
            assert!(VersionReq::parse(bad).is_err(), "{bad}");
        }
    }
}
