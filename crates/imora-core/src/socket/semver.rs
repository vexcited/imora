//! the parts of `node-semver` gallery's release notice uses.

use std::cmp::Ordering;

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
enum Identifier {
    Number(u64),
    Text(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    prerelease: Vec<Identifier>,
}

fn number(part: &str) -> Option<u64> {
    (part == "0" || (!part.starts_with('0') && part.bytes().all(|b| b.is_ascii_digit()) && !part.is_empty()))
        .then(|| part.parse().ok())
        .flatten()
}

impl Version {
    /// `new SemVer(value)`, an optional `v` or `=` prefix and build metadata allowed.
    pub fn parse(input: &str) -> Option<Self> {
        let input = input.trim();
        let input = input.strip_prefix('=').unwrap_or(input);
        let input = input.strip_prefix('v').unwrap_or(input);
        let input = input.split_once('+').map_or(input, |(version, build)| {
            if build.is_empty()
                || !build.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
            {
                ""
            } else {
                version
            }
        });
        let (main, pre) = match input.split_once('-') {
            Some((main, pre)) => (main, Some(pre)),
            None => (input, None),
        };
        let mut parts = main.split('.');
        let (major, minor, patch) = (number(parts.next()?)?, number(parts.next()?)?, number(parts.next()?)?);
        if parts.next().is_some() {
            return None;
        }
        let prerelease = match pre {
            None => Vec::new(),
            Some(pre) => pre
                .split('.')
                .map(|id| {
                    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                        None
                    } else if id.bytes().all(|b| b.is_ascii_digit()) {
                        number(id).map(Identifier::Number)
                    } else {
                        Some(Identifier::Text(id.to_string()))
                    }
                })
                .collect::<Option<_>>()?,
        };
        Some(Self { major, minor, patch, prerelease })
    }

    fn compare_main(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch))
    }

    fn compare_pre(&self, other: &Self) -> Ordering {
        match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
            (true, true) => return Ordering::Equal,
            (true, false) => return Ordering::Greater,
            (false, true) => return Ordering::Less,
            _ => {}
        }
        for (a, b) in self.prerelease.iter().zip(&other.prerelease) {
            let order = match (a, b) {
                (Identifier::Number(a), Identifier::Number(b)) => a.cmp(b),
                (Identifier::Number(_), Identifier::Text(_)) => Ordering::Less,
                (Identifier::Text(_), Identifier::Number(_)) => Ordering::Greater,
                (Identifier::Text(a), Identifier::Text(b)) => a.cmp(b),
            };
            if order != Ordering::Equal {
                return order;
            }
        }
        self.prerelease.len().cmp(&other.prerelease.len())
    }

    fn compare(&self, other: &Self) -> Ordering {
        self.compare_main(other).then_with(|| self.compare_pre(other))
    }

    /// `ServerVersionResponseDto.fromSemVer`, the second prerelease identifier or null.
    pub fn to_json(&self) -> Value {
        let prerelease = match self.prerelease.get(1) {
            Some(Identifier::Number(n)) => Value::from(*n),
            Some(Identifier::Text(t)) => Value::from(t.clone()),
            None => Value::Null,
        };
        serde_json::json!({
            "major": self.major,
            "minor": self.minor,
            "patch": self.patch,
            "prerelease": prerelease,
            "featureLevel": crate::config::FEATURE_LEVEL,
        })
    }
}

/// `intersects('>' + current, release, { includePrerelease })` for a plain release version.
pub fn is_newer(current: &Version, release: &Version, include_prerelease: bool) -> bool {
    release.compare(current) == Ordering::Greater && (release.prerelease.is_empty() || include_prerelease)
}

/// `diff(v1, v2)`.
pub fn diff(v1: &Version, v2: &Version) -> Option<&'static str> {
    let comparison = v1.compare(v2);
    if comparison == Ordering::Equal {
        return None;
    }
    let (high, low) = if comparison == Ordering::Greater { (v1, v2) } else { (v2, v1) };
    let (high_pre, low_pre) = (!high.prerelease.is_empty(), !low.prerelease.is_empty());
    if low_pre && !high_pre {
        if low.patch == 0 && low.minor == 0 {
            return Some("major");
        }
        if low.compare_main(high) == Ordering::Equal {
            return Some(if low.minor != 0 && low.patch == 0 { "minor" } else { "patch" });
        }
    }
    let prefix = high_pre;
    let kind = if v1.major != v2.major {
        if prefix { "premajor" } else { "major" }
    } else if v1.minor != v2.minor {
        if prefix { "preminor" } else { "minor" }
    } else if v1.patch != v2.patch {
        if prefix { "prepatch" } else { "patch" }
    } else {
        "prerelease"
    };
    Some(kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn parses_and_compares() {
        assert_eq!(
            v("v5.7.0").to_json(),
            serde_json::json!({ "major": 5, "minor": 7, "patch": 0, "prerelease": null, "featureLevel": 1 })
        );
        assert_eq!(v("5.8.0-rc.2").to_json()["prerelease"], 2);
        assert!(Version::parse("5.7").is_none());
        assert!(Version::parse("05.7.0").is_none());
        assert!(is_newer(&v("5.7.0"), &v("v5.8.0"), false));
        assert!(!is_newer(&v("5.7.0"), &v("v5.7.0"), false));
        assert!(!is_newer(&v("5.7.0"), &v("5.8.0-rc.1"), false));
        assert!(is_newer(&v("5.7.0"), &v("5.8.0-rc.1"), true));
    }

    #[test]
    fn diffs_like_node_semver() {
        assert_eq!(diff(&v("5.7.0"), &v("v5.7.0")), None);
        assert_eq!(diff(&v("5.7.0"), &v("6.0.0")), Some("major"));
        assert_eq!(diff(&v("5.7.0"), &v("5.8.0")), Some("minor"));
        assert_eq!(diff(&v("5.7.0"), &v("5.7.1")), Some("patch"));
        assert_eq!(diff(&v("5.7.0"), &v("5.8.0-rc.1")), Some("preminor"));
        assert_eq!(diff(&v("5.8.0-rc.1"), &v("5.8.0")), Some("minor"));
        assert_eq!(diff(&v("5.8.0-rc.1"), &v("5.8.0-rc.2")), Some("prerelease"));
    }
}
