use crate::Comparison;
use std::io;

/// Export the retained difference ranges as UTF-8 CSV using CRLF records.
/// A report can retain fewer ranges than the total; omitted ranges are not exported.
/// Input filenames and sample bytes are intentionally excluded. The only text cells
/// are fixed enum labels, which are validated before serialization. Spreadsheet
/// software may round large decimal offsets, so the exact hex representation is also supplied.
pub fn to_csv(comparison: &Comparison) -> io::Result<String> {
    use std::fmt::Write as _;
    let mut csv = String::from("offset_decimal,offset_hex,length_bytes,kind\r\n");
    for range in &comparison.ranges {
        let kind = match range.kind.as_str() {
            "changed" => "changed",
            "added" => "added",
            "removed" => "removed",
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid difference range kind",
                ));
            }
        };
        write!(
            csv,
            "{},0x{:X},{},{}\r\n",
            range.offset, range.offset, range.length, kind
        )
        .expect("writing to a String cannot fail");
    }
    Ok(csv)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Range;

    fn fixture(ranges: Vec<Range>) -> Comparison {
        Comparison {
            redacted: false,
            a_name: "secret=SUM(1,2).bin".into(),
            b_name: "=HYPERLINK(\"file:///private\")".into(),
            a_size: 20,
            b_size: 30,
            equal_bytes: 10,
            changed_bytes: 5,
            added_bytes: 10,
            removed_bytes: 0,
            elapsed_ms: 10,
            first_diff_offset: None,
            last_diff_offset: None,
            longest_diff_run: 0,
            max_ranges: 256,
            a_crc32: None,
            b_crc32: None,
            ranges_total: 99,
            ranges_truncated: true,
            ranges,
            buckets: vec![],
        }
    }

    fn range(offset: u64, length: u64, kind: &str) -> Range {
        Range {
            offset,
            length,
            kind: kind.into(),
            a_hex: "AB CD EF".into(),
            b_hex: "FA CE".into(),
        }
    }

    #[test]
    fn empty_report_keeps_stable_crlf_header() {
        assert_eq!(
            to_csv(&fixture(vec![])).unwrap(),
            "offset_decimal,offset_hex,length_bytes,kind\r\n"
        );
    }

    #[test]
    fn exports_retained_metadata_only_in_input_order() {
        let c = fixture(vec![
            range(15, 5, "changed"),
            range(20, 10, "added"),
            range(64, 2, "removed"),
        ]);
        assert_eq!(
            to_csv(&c).unwrap(),
            concat!(
                "offset_decimal,offset_hex,length_bytes,kind\r\n",
                "15,0xF,5,changed\r\n",
                "20,0x14,10,added\r\n",
                "64,0x40,2,removed\r\n"
            )
        );
    }

    #[test]
    fn large_offsets_remain_exact_decimal_and_hex_text() {
        let c = fixture(vec![range(u64::MAX - 1, 1, "changed")]);
        assert_eq!(
            to_csv(&c).unwrap(),
            concat!(
                "offset_decimal,offset_hex,length_bytes,kind\r\n",
                "18446744073709551614,0xFFFFFFFFFFFFFFFE,1,changed\r\n"
            )
        );
    }

    #[test]
    fn rejects_injected_range_kind() {
        let c = fixture(vec![range(0, 1, "=HYPERLINK(\"evil\")")]);
        assert_eq!(to_csv(&c).unwrap_err().kind(), io::ErrorKind::InvalidData);
        let c = fixture(vec![range(0, 1, "changed,extra\r\n")]);
        assert_eq!(to_csv(&c).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }
}
