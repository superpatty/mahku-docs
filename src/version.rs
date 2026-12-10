//! The version string: the crate version, plus the git commit and commit
//! date the build came from, e.g. `0.1.0 (a38949d 2026-12-10)`.
//!
//! `build.rs` asks git for the commit and passes it in
//! `MAHKU_STAMP_COMMIT`, `MAHKU_STAMP_DATE` and `MAHKU_STAMP_DIRTY`; empty
//! values (no git, a source tarball) give the plain crate version. The
//! formatting lives here, in [`describe`] and [`commit_date`], so it is
//! tested.

use std::sync::LazyLock;

/// The crate version, from `Cargo.toml`.
pub const PACKAGE_VERSION: &str = env!("CARGO_PKG_VERSION");

const STAMP_COMMIT: &str = match option_env!("MAHKU_STAMP_COMMIT") {
    Some(value) => value,
    None => "",
};
const STAMP_DATE: &str = match option_env!("MAHKU_STAMP_DATE") {
    Some(value) => value,
    None => "",
};
const STAMP_DIRTY: &str = match option_env!("MAHKU_STAMP_DIRTY") {
    Some(value) => value,
    None => "",
};

/// The version of this build, e.g. `0.1.0 (a38949d 2026-12-10)`, or
/// `0.1.0` when the build was not stamped.
#[must_use]
pub fn full() -> &'static str {
    static FULL: LazyLock<String> = LazyLock::new(|| {
        describe(
            PACKAGE_VERSION,
            Some(STAMP_COMMIT),
            commit_date(STAMP_DATE).as_deref(),
            STAMP_DIRTY == "1",
        )
    });
    &FULL
}

/// Formats a version: `version (commit date)`, with `-dirty` after the
/// commit when the tree had uncommitted changes, e.g.
/// `0.1.0 (a38949d-dirty 2026-12-10)`.
///
/// Without a commit (`None` or blank) it is just `version`: the date and the
/// dirty flag mean nothing on their own. Without a date it is
/// `version (commit)`.
#[must_use]
pub fn describe(version: &str, commit: Option<&str>, date: Option<&str>, dirty: bool) -> String {
    let Some(commit) = commit.map(str::trim).filter(|commit| !commit.is_empty()) else {
        return version.to_owned();
    };
    let dirty = if dirty { "-dirty" } else { "" };
    match date.map(str::trim).filter(|date| !date.is_empty()) {
        Some(date) => format!("{version} ({commit}{dirty} {date})"),
        None => format!("{version} ({commit}{dirty})"),
    }
}

/// The commit date as `YYYY-MM-DD` (UTC), from Unix seconds (what git
/// gives the build script) or from a date already in that form (what a
/// packager may set in `MAHKU_BUILD_DATE`). Anything else is `None`.
#[must_use]
pub fn commit_date(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit()) {
        let seconds: i64 = raw.parse().ok()?;
        let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
        return Some(format!("{year:04}-{month:02}-{day:02}"));
    }
    let number = |range: std::ops::Range<usize>| -> Option<u32> {
        let part = raw.get(range)?;
        if part.bytes().all(|b| b.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let bytes = raw.as_bytes();
    let valid = bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && number(0..4).is_some()
        && number(5..7).is_some_and(|month| (1..=12).contains(&month))
        && number(8..10).is_some_and(|day| (1..=31).contains(&day));
    valid.then(|| raw.to_owned())
}

/// The proleptic Gregorian date of a day count since 1970-01-01 (Howard
/// Hinnant's `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether `version` is `PACKAGE_VERSION`, optionally followed by
    /// ` (<hex>[-dirty][ YYYY-MM-DD])`.
    fn is_version_format(version: &str) -> bool {
        let Some(rest) = version.strip_prefix(PACKAGE_VERSION) else {
            return false;
        };
        if rest.is_empty() {
            return true;
        }
        let Some(inner) = rest.strip_prefix(" (").and_then(|r| r.strip_suffix(')')) else {
            return false;
        };
        let (commit, date) = inner.split_once(' ').unwrap_or((inner, ""));
        let hash = commit.strip_suffix("-dirty").unwrap_or(commit);
        hash.len() >= 7
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && (date.is_empty() || commit_date(date).as_deref() == Some(date))
    }

    #[test]
    fn full_version_of_this_build() {
        let full = full();
        assert!(is_version_format(full), "{full:?}");
        assert_eq!(STAMP_COMMIT.is_empty(), full == PACKAGE_VERSION);
        assert!(std::ptr::eq(full, super::full()), "computed once");
    }

    #[test]
    fn describe_with_commit_date_and_dirty_flag() {
        assert_eq!(
            describe("0.1.0", Some("a38949d"), Some("2026-12-10"), false),
            "0.1.0 (a38949d 2026-12-10)"
        );
        assert_eq!(
            describe("0.1.0", Some("a38949d"), Some("2026-12-10"), true),
            "0.1.0 (a38949d-dirty 2026-12-10)"
        );
        assert_eq!(
            describe("0.1.0", Some(" a38949d\n"), None, true),
            "0.1.0 (a38949d-dirty)"
        );
        assert_eq!(
            describe("0.1.0", Some("a38949d"), Some(" "), false),
            "0.1.0 (a38949d)"
        );
    }

    #[test]
    fn describe_without_a_commit_is_the_plain_version() {
        for commit in [None, Some(""), Some("  ")] {
            assert_eq!(describe("0.1.0", commit, Some("2026-12-10"), true), "0.1.0");
        }
    }

    #[test]
    fn commit_dates_from_unix_seconds_are_utc() {
        for (seconds, date) in [
            ("0", "1970-01-01"),
            ("86399", "1970-01-01"),
            ("951868800", "2000-03-01"),
            ("1709164800", "2024-02-29"),
            ("1796860800", "2026-12-10"),
            // 14:24:51 -0500: still the 10th in UTC (19:24).
            ("1796930691", "2026-12-10"),
            ("4107542400", "2100-03-01"),
        ] {
            assert_eq!(commit_date(seconds).as_deref(), Some(date), "{seconds}");
        }
        assert_eq!(commit_date(" 0\n").as_deref(), Some("1970-01-01"));
    }

    #[test]
    fn commit_dates_given_as_dates_are_kept() {
        assert_eq!(commit_date("2026-12-10").as_deref(), Some("2026-12-10"));
        assert_eq!(commit_date(" 2026-01-31 ").as_deref(), Some("2026-01-31"));
    }

    #[test]
    fn anything_else_is_no_date() {
        for raw in [
            "",
            "   ",
            "99999999999999999999999",
            "2026-13-01",
            "2026-00-10",
            "2026-12-00",
            "2026-12-32",
            "2026-1-10",
            "2026/12/10",
            "2026-12-1x",
            "2026-12-é",
            "+202-12-10",
            "yesterday",
            "-86400",
            "2026-12-10T00:00",
        ] {
            assert_eq!(commit_date(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn the_format_check_used_by_other_tests() {
        let version = PACKAGE_VERSION;
        for good in [
            version.to_owned(),
            format!("{version} (a38949d)"),
            format!("{version} (a38949d-dirty 2026-12-10)"),
            format!("{version} (a38949dbeef 2026-12-10)"),
        ] {
            assert!(is_version_format(&good), "{good:?}");
        }
        for bad in [
            "9.9.9".to_owned(),
            format!("{version} "),
            format!("{version} (a38949d"),
            format!("{version} (a389)"),
            format!("{version} (xyz1234 2026-12-10)"),
            format!("{version} (a38949d 2026-12)"),
        ] {
            assert!(!is_version_format(&bad), "{bad:?}");
        }
    }
}
