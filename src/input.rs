//! Size-limited reading of input files and stdin, so a huge file or a stream
//! that never ends cannot exhaust memory.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::str::FromStr;

/// Default of `--max-input-size`.
pub const DEFAULT_MAX_INPUT_SIZE: &str = "1GiB";

const UNITS: [(&str, u64); 4] = [("", 1), ("K", 1 << 10), ("M", 1 << 20), ("G", 1 << 30)];

/// Largest input to read, in bytes; 0 means unlimited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeLimit(pub u64);

impl FromStr for SizeLimit {
    type Err = String;

    /// A byte count with an optional binary unit: "1000", "512K", "100MB",
    /// "2GiB" (all units are powers of 1024, case-insensitive).
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let invalid = || format!("invalid size '{s}': expected e.g. 1000, 512K, 100M or 2GiB");
        let upper = s.trim().to_ascii_uppercase();
        let digits = upper
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(upper.len());
        let (number, unit) = upper.split_at(digits);
        let unit = unit.trim_start();
        // "K", "KB" and "KiB" are the same; "IB" alone is not a unit.
        let unit = match unit.strip_suffix("IB") {
            Some(prefix) if !prefix.is_empty() => prefix,
            Some(_) => return Err(invalid()),
            None => unit.strip_suffix('B').unwrap_or(unit),
        };
        let (_, factor) = UNITS
            .iter()
            .find(|(name, _)| *name == unit)
            .ok_or_else(invalid)?;
        number
            .parse::<u64>()
            .ok()
            .and_then(|n| n.checked_mul(*factor))
            .map(SizeLimit)
            .ok_or_else(invalid)
    }
}

/// `bytes` in the largest unit that keeps it at least 1, e.g. "1.5 MiB".
fn human(bytes: u64) -> String {
    match UNITS.iter().rev().find(|(_, f)| *f > 1 && bytes >= *f) {
        Some((name, factor)) if bytes.is_multiple_of(*factor) => {
            format!("{} {name}iB", bytes / factor)
        }
        Some((name, factor)) => format!("{:.1} {name}iB", bytes as f64 / *factor as f64),
        None => format!("{bytes} bytes"),
    }
}

fn too_large(size: Option<u64>, limit: u64) -> io::Error {
    // The size of a stream is unknown: reading stops at the limit.
    let size = size.map_or_else(
        || "larger than".to_string(),
        |n| format!("{}, over", human(n)),
    );
    io::Error::new(
        io::ErrorKind::FileTooLarge,
        format!(
            "input is {size} the {} limit; raise it with --max-input-size <SIZE> (0 for unlimited)",
            human(limit)
        ),
    )
}

/// Read `reader` to the end, failing once it yields more than `limit` bytes.
pub fn read_limited(reader: impl Read, limit: SizeLimit) -> io::Result<Vec<u8>> {
    read_into(reader, limit, Vec::new())
}

fn read_into(mut reader: impl Read, limit: SizeLimit, mut buf: Vec<u8>) -> io::Result<Vec<u8>> {
    let SizeLimit(max) = limit;
    if max == 0 {
        reader.read_to_end(&mut buf)?;
        return Ok(buf);
    }
    // One byte past the limit tells "exactly at the limit" from "over it".
    reader.take(max.saturating_add(1)).read_to_end(&mut buf)?;
    if buf.len() as u64 > max {
        return Err(too_large(None, max));
    }
    Ok(buf)
}

/// Read a file, rejecting it by its size before reading when that is known.
/// Devices and pipes report no size and are cut off while reading.
pub fn read_file_limited(path: &Path, limit: SizeLimit) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    if limit.0 != 0 && len > limit.0 {
        return Err(too_large(Some(len), limit.0));
    }
    let mut buf = Vec::new();
    buf.try_reserve_exact(usize::try_from(len).unwrap_or(usize::MAX))?;
    read_into(file, limit, buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sizes_with_binary_units() {
        for (text, bytes) in [
            ("0", 0),
            ("1000", 1000),
            ("10B", 10),
            ("2k", 2048),
            ("100MB", 100 << 20),
            ("1GiB", 1 << 30),
            ("3 G", 3 << 30),
        ] {
            assert_eq!(text.parse(), Ok(SizeLimit(bytes)), "{text}");
        }
    }

    #[test]
    fn rejects_bad_sizes() {
        for text in ["", "M", "-1", "1.5G", "10X", "10IB", "99999999999999999G"] {
            assert!(text.parse::<SizeLimit>().is_err(), "{text}");
        }
    }

    #[test]
    fn default_is_valid() {
        assert_eq!(DEFAULT_MAX_INPUT_SIZE.parse(), Ok(SizeLimit(1 << 30)));
    }

    #[test]
    fn limit_is_inclusive_and_zero_is_unlimited() {
        assert_eq!(read_limited(&b"abcd"[..], SizeLimit(4)).unwrap(), b"abcd");
        assert_eq!(read_limited(&b"abcd"[..], SizeLimit(0)).unwrap(), b"abcd");
        assert!(read_limited(&b"abcde"[..], SizeLimit(4)).is_err());
    }

    #[test]
    fn endless_input_is_cut_off() {
        let err = read_limited(io::repeat(0), SizeLimit(1024)).unwrap_err();
        assert!(
            err.to_string().contains("larger than the 1 KiB limit"),
            "{err}"
        );
    }
}
