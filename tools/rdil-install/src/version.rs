//! Versions and selectors, as `DIL_VERSIONS.md` writes them and `dil-install.cmake`
//! (`dil_version_compare`, `dil_version_max`, `dil_version_selector`) reads them.

use std::cmp::Ordering;

/// A part: `0`, or digits without a leading zero.
fn is_part(p: &str) -> bool {
    !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && (p == "0" || !p.starts_with('0'))
}

/// `major.minor.patch` or `major.minor.patch.build`, each part a whole number with no
/// leading zero ("1.0.0", "1.0.0.1", "1.10.0"; not "01.0.0", "1.00.0", "v1.0.0").
pub fn is_version(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    (parts.len() == 3 || parts.len() == 4) && parts.iter().all(|p| is_part(p))
}

/// What `dil_install_check_version` says of a name that is not a version.
pub fn not_a_version(v: &str) -> String {
    format!("rdil version \"{v}\": a version is major.minor.patch[.build], like 1.0.0 or 1.0.0.1, with no leading zeros (the git tag of the same name, without a \"v\")")
}

/// Four parts, a three-part version's build being "0".
fn parts4(v: &str) -> [&str; 4] {
    let mut p = ["0"; 4];
    for (i, s) in v.split('.').take(4).enumerate() {
        p[i] = s;
    }
    p
}

/// Two parts compared as numbers of any size: the longer is the larger (no leading
/// zeros), the same length digit by digit.
fn cmp_part(a: &str, b: &str) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// `a` against `b`, both versions: part by part, a missing build counting as 0.
pub fn compare(a: &str, b: &str) -> Ordering {
    let (x, y) = (parts4(a), parts4(b));
    for i in 0..4 {
        let c = cmp_part(x[i], y[i]);
        if c != Ordering::Equal {
            return c;
        }
    }
    Ordering::Equal
}

/// Both versions and the same one ("1.0.0" and "1.0.0.0" are; anything that is not a
/// version is the same as nothing).
pub fn same(a: &str, b: &str) -> bool {
    is_version(a) && is_version(b) && compare(a, b) == Ordering::Equal
}

/// The newest of `list`, in one pass. Of two names for the same version the four-part
/// one wins, whatever the order.
pub fn max<'a>(list: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let mut best: Option<&str> = None;
    for v in list {
        best = Some(match best {
            None => v,
            Some(b) => match compare(v, b) {
                Ordering::Greater => v,
                Ordering::Equal if v.split('.').count() == 4 => v,
                _ => b,
            },
        });
    }
    best
}

/// The parts a selector fixes ("1", "1.2", "1.2.3", "1.2.3.4"), or why it is not one:
/// `1` `1.` `1.*`, `1.2` `1.2.` `1.2.*`, `1.2.3` `1.2.3.` `1.2.3.*`, `1.2.3.4`.
pub fn selector(sel: &str) -> Result<String, String> {
    let why = || format!("rdil version \"{sel}\": a version is major.minor.patch[.build], like 1.0.0 or 1.0.0.1, with no leading zeros (the git tag of the same name, without a \"v\"), or a selector for the newest one under a prefix: \"1\", \"1.\" or \"1.*\"; \"1.2\", \"1.2.\" or \"1.2.*\"; \"1.2.3\", \"1.2.3.\" or \"1.2.3.*\" (RDIL_VERSIONS.md)");
    let parts: Vec<&str> = sel.split('.').collect();
    if parts.len() == 4 && parts.iter().all(|p| is_part(p)) {
        return Ok(sel.to_string());
    }
    let body = sel.strip_suffix(".*").or_else(|| sel.strip_suffix('.')).unwrap_or(sel);
    let parts: Vec<&str> = body.split('.').collect();
    if (1..=3).contains(&parts.len()) && parts.iter().all(|p| is_part(p)) {
        Ok(body.to_string())
    } else {
        Err(why())
    }
}

/// Whether version `v` falls under the prefix `selector` returned: its first parts
/// (build 0 when it has three) are the prefix's.
pub fn matches(prefix: &str, v: &str) -> bool {
    if !is_version(v) {
        return false;
    }
    let full = if v.split('.').count() == 3 { format!("{v}.0.") } else { format!("{v}.") };
    full.starts_with(&format!("{prefix}."))
}

/// The newest of `names` (tags and installed folders; non-versions passed over) that
/// `sel` picks, spelled as found.
pub fn pick<'a>(sel: &str, names: impl IntoIterator<Item = &'a str>) -> Result<Option<&'a str>, String> {
    let prefix = selector(sel)?;
    Ok(max(names.into_iter().filter(|n| matches(&prefix, n))))
}

/// "1.2.x" for a prefix, the prefix itself for a four-part one (for "nothing matches").
pub fn what(prefix: &str) -> String {
    if prefix.split('.').count() == 4 { prefix.to_string() } else { format!("{prefix}.x") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        for v in ["1.0.0", "1.0.0.1", "1.10.0", "0.0.0", "12345678901234567890.0.0"] {
            assert!(is_version(v), "{v}");
        }
        for v in ["1.0", "01.0.0", "1.00.0", "v1.0.0", "1.0.0-rc1", "1.0.0.0.0", "", "1..0", "1.0.0."] {
            assert!(!is_version(v), "{v}");
        }
    }

    #[test]
    fn comparing() {
        // DIL_VERSIONS.md's table
        assert_eq!(compare("1.2.3", "1.2.10"), Ordering::Less);
        assert_eq!(compare("1.10.0", "1.9.9.9"), Ordering::Greater);
        assert_eq!(compare("1.0.0", "1.0.0.0"), Ordering::Equal);
        assert_eq!(compare("1.0.0.1", "1.0.0"), Ordering::Greater);
        assert_eq!(compare("99999999999999999999.0.0", "100000000000000000000.0.0"), Ordering::Less);
        assert!(same("1.0.0", "1.0.0.0"));
        assert!(!same("1.0.0", "1.0.0.1"));
        assert!(!same("x", "x"));
    }

    #[test]
    fn newest() {
        assert_eq!(max(["1.0.0", "1.0.0.0"]), Some("1.0.0.0"));
        assert_eq!(max(["1.0.0.0", "1.0.0"]), Some("1.0.0.0"));
        assert_eq!(max(["1.2.9", "1.2.10", "1.2.2"]), Some("1.2.10"));
        assert_eq!(max(Vec::<&str>::new()), None);
    }

    #[test]
    fn selectors() {
        for (s, p) in [("1", "1"), ("1.", "1"), ("1.*", "1"), ("1.2", "1.2"), ("1.2.", "1.2"), ("1.2.*", "1.2"), ("1.2.3", "1.2.3"), ("1.2.3.", "1.2.3"), ("1.2.3.*", "1.2.3"), ("1.2.3.4", "1.2.3.4")] {
            assert_eq!(selector(s).as_deref(), Ok(p), "{s}");
        }
        for s in ["*", "1.*.3", "1.2.3.4.", "1.2.3.4.*", "1.02", "", "v1", "1..", "1.2.3.4.5"] {
            assert!(selector(s).is_err(), "{s}");
        }
    }

    #[test]
    fn picking() {
        let names = ["1.0.0", "1.0.0.6", "1.2.9", "1.2.10", "v2.0", "release", "05.0.0", "2.0.0"];
        assert_eq!(pick("1", names).unwrap(), Some("1.2.10"));
        assert_eq!(pick("1.0", names).unwrap(), Some("1.0.0.6"));
        assert_eq!(pick("1.0.0", names).unwrap(), Some("1.0.0.6"));
        assert_eq!(pick("1.0.0.0", names).unwrap(), Some("1.0.0"));
        assert_eq!(pick("1.0.0.6", names).unwrap(), Some("1.0.0.6"));
        assert_eq!(pick("1.0.0.7", names).unwrap(), None);
        assert_eq!(pick("3", names).unwrap(), None);
        assert_eq!(pick("1.2.3", ["1.2.3"]).unwrap(), Some("1.2.3"));
        // "1.2.1" is not under "1.2.10"'s prefix "1.2.1"? it is: parts, not text
        assert_eq!(pick("1.2.1", ["1.2.10", "1.2.1.3"]).unwrap(), Some("1.2.1.3"));
        assert_eq!(what("1.2"), "1.2.x");
        assert_eq!(what("1.2.3.4"), "1.2.3.4");
    }
}
