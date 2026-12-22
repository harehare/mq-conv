//! Guards the converters of ZIP-based formats against ZIP bombs.

use std::io::{Cursor, Read};

use crate::error::{Error, Result};

/// The most one entry may expand to.
const MAX_ENTRY_SIZE: u64 = 256 * 1024 * 1024;
/// The most all entries together may expand to.
const MAX_TOTAL_SIZE: u64 = 1024 * 1024 * 1024;

/// Fails when an entry, or the whole archive, expands past the limits.
///
/// Every entry is decompressed and discarded before the converter reads any of
/// them, because the sizes in the headers can lie and some readers (`calamine`)
/// do their own decompression. Input that is not a ZIP archive passes.
pub fn check(input: &[u8], format: &'static str) -> Result<()> {
    check_with_limits(input, format, MAX_ENTRY_SIZE, MAX_TOTAL_SIZE)
}

fn check_with_limits(
    input: &[u8],
    format: &'static str,
    max_entry: u64,
    max_total: u64,
) -> Result<()> {
    let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(input)) else {
        return Ok(());
    };
    let too_large = |what: String, limit: u64| Error::Conversion {
        format,
        message: format!("{what} expands to more than {limit} bytes; refusing a possible ZIP bomb"),
    };
    let mut buf = vec![0; 64 * 1024];
    let mut total = 0;
    for i in 0..archive.len() {
        // An entry that cannot be opened cannot be read by the converter either.
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        let name = entry
            .name()
            .map_or_else(|_| format!("#{i}"), |n| n.into_owned());
        let mut size = 0;
        // Counted chunk by chunk, so bytes before a corrupt tail still count.
        while let Ok(n @ 1..) = entry.read(&mut buf) {
            size += n as u64;
            total += n as u64;
            if size > max_entry {
                return Err(too_large(format!("entry '{name}'"), max_entry));
            }
            if total > max_total {
                return Err(too_large("the archive".to_string(), max_total));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn archive(sizes: &[usize]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (i, &size) in sizes.iter().enumerate() {
            zip.start_file(format!("{i}.xml"), options).unwrap();
            zip.write_all(&vec![0; size]).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn error(sizes: &[usize]) -> Option<String> {
        check_with_limits(&archive(sizes), "word", 100_000, 150_000)
            .err()
            .map(|e| e.to_string())
    }

    #[test]
    fn limits_each_entry_and_the_total() {
        assert_eq!(error(&[100_000, 50_000]), None);
        let entry = error(&[100_001]).unwrap();
        assert!(entry.contains("entry '0.xml'"), "{entry}");
        let total = error(&[80_000, 80_000]).unwrap();
        assert!(total.contains("the archive"), "{total}");
    }

    #[test]
    fn input_that_is_not_an_archive_passes() {
        assert!(check(b"not a zip", "excel").is_ok());
    }
}
