//! The passive groups: Network, Disk I/O and Pressure. Each is read once per collection,
//! after the required data, and gives its output and the (start, end) of its read.
//!
//! One file per group (network.rs, disk_io.rs, pressure.rs); this module keeps the counter parsing and the
//! timed read they share, and gives the collector and the slow readers the names they use.
mod disk_io;
mod network;
mod pressure;

pub use disk_io::{is_physical, Disks};
pub use network::{if_indexes, namespace_id, valid_ifname, Network};
pub use pressure::pressure;

use crate::collect::linux::sysfs::ReadError;
use crate::metadata::clock;
use std::io;

const MAX_COUNTER: u128 = u64::MAX as u128;

/// counters.counter: an unsigned 64-bit counter in ASCII digits; None otherwise (sign, decimals, other digits).
fn counter(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // more digits than u128 holds is beyond the limit too
    text.parse::<u128>().ok().filter(|v| *v <= MAX_COUNTER).map(|v| v as u64)
}

/// The read's (start, end): the end only when the file was read and decoded.
fn timed_read(path: &str, read: fn(&str) -> Result<String, ReadError>) -> (i64, Result<(String, i64), ReadError>) {
    let start = clock();
    (start, read(path).map(|t| (t, clock())))
}

pub fn strerror(e: &io::Error) -> String {
    let s = e.to_string(); // "No such file or directory (os error 2)"
    s.rsplit_once(" (os error").map_or(s.clone(), |(m, _)| m.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests' elapsed times, shared by the groups' tests: a start, and one second.
    pub(super) const T0: i64 = 1_000_000_000_000;
    pub(super) const S: i64 = 1_000_000_000;

    #[test]
    fn counters_like_python() {
        assert_eq!(counter("0"), Some(0));
        assert_eq!(counter("18446744073709551615"), Some(u64::MAX));
        assert_eq!(counter("18446744073709551616"), None);
        assert_eq!(counter("99999999999999999999999999999999999999999"), None);
        assert_eq!(counter("+1"), None);
        assert_eq!(counter("1.0"), None);
        assert_eq!(counter(""), None);
        assert_eq!(counter("١"), None); // an Arabic-Indic digit: isdigit, not isascii
    }

    #[test]
    fn counter_accepts_exactly_what_it_did() {
        for (text, expected) in [("0", Some(0)), ("00", Some(0)), ("7", Some(7)), ("18446744073709551615", Some(u64::MAX)),
                                 ("18446744073709551616", None), ("1000000000000000000000000000000", None), ("-1", None), ("+1", None),
                                 ("1.5", None), ("1e3", None), ("", None), (" ", None), ("abc", None), ("\u{663}", None), ("\u{b2}", None),
                                 ("0x10", None), ("1_000", None), ("\u{ff11}", None)] {
            assert_eq!(counter(text), expected, "{:?}", text);
        }
    }
}
