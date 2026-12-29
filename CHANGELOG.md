# Changelog

## 1.0.0
- Show full-comparison first and last difference offsets, longest run and CRC32 fingerprints in the standalone HTML report, preserving redaction and older snapshot compatibility.

## 0.9.0
- Filter difference ranges by minimum length, offset and type; reset all filters.

## 0.8.0
- Export retained range metadata to CSV, with no names or byte samples.

## 0.7.0
- Calculate streaming CRC32 for both inputs; omit fingerprints in redacted reports.

## 0.6.0
- Configure preview cap from 0 to 4096 ranges without changing aggregate counts.

## 0.5.0
- Improve interactive file selection and add a privacy prompt.

## 0.4.0
- Measure overall difference bounds and the longest same-kind run across all positions.

## 0.3.0
- Add check-only operation with distinct exit codes for automation.

## 0.2.0
- Redacted and JSON snapshots, sortable ranges and range navigation.

## 0.1.0
- Streaming comparison and self-contained visual HEX report.
