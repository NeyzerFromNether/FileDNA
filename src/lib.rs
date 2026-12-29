pub mod csv;
use std::{io, path::Path};

#[derive(Debug)]
pub struct Comparison {
    pub redacted: bool,
    pub a_name: String,
    pub b_name: String,
    pub a_size: u64,
    pub b_size: u64,
    pub equal_bytes: u64,
    pub changed_bytes: u64,
    pub added_bytes: u64,
    pub removed_bytes: u64,
    pub elapsed_ms: u64,
    /// Non-cryptographic CRC-32/ISO-HDLC checksums; absent in redacted results.
    pub a_crc32: Option<u32>,
    pub b_crc32: Option<u32>,
    /// Inclusive, zero-based bounds, or None for identical files.
    pub first_diff_offset: Option<u64>,
    pub last_diff_offset: Option<u64>,
    /// Longest same-kind nonidentical run, including unretained ranges.
    pub longest_diff_run: u64,
    pub ranges_total: u64,
    pub max_ranges: usize,
    pub ranges_truncated: bool,
    pub ranges: Vec<Range>,
    pub buckets: Vec<Bucket>,
}
#[derive(Debug)]
pub struct Range {
    pub offset: u64,
    pub length: u64,
    pub kind: String,
    pub a_hex: String,
    pub b_hex: String,
}
#[derive(Debug, Default)]
pub struct Bucket {
    pub offset: u64,
    pub length: u64,
    pub equal: u64,
    pub changed: u64,
    pub added: u64,
    pub removed: u64,
}

const BUFFER_SIZE: usize = 64 * 1024;
const MAX_BUCKETS: u64 = 128;
const MAX_RANGES: usize = 256;
const MAX_SELECTABLE_RANGES: usize = 4096;
const MAX_SAMPLE: usize = 32;

// CRC-32/ISO-HDLC (reflected polynomial 0xEDB88320).
// This table-based checksum detects ordinary corruption; it is not cryptographic
// and collisions are possible. Comparison decisions still use actual bytes.
const fn crc32_table() -> [u32; 256] {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut v = i as u32;
        let mut bit = 0;
        while bit < 8 {
            v = if v & 1 == 1 {
                (v >> 1) ^ 0xEDB88320
            } else {
                v >> 1
            };
            bit += 1;
        }
        table[i] = v;
        i += 1;
    }
    table
}
const CRC32_TABLE: [u32; 256] = crc32_table();
fn crc32_update(mut state: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        state = (state >> 8) ^ CRC32_TABLE[((state ^ u32::from(byte)) & 0xFF) as usize];
    }
    state
}

use std::{
    fs::{self, File, Metadata},
    io::Read,
    time::{Instant, SystemTime},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Equal,
    Changed,
    Added,
    Removed,
}
impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Equal => "equal",
            Self::Changed => "changed",
            Self::Added => "added",
            Self::Removed => "removed",
        }
    }
}

/// Check the path itself; do not intentionally follow links or Windows reparse points.
fn validate_metadata(meta: &Metadata) -> io::Result<()> {
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular file, not a link or directory",
        ));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT, including junctions and cloud placeholders.
        if meta.file_attributes() & 0x400 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Windows reparse points are not compared",
            ));
        }
    }
    Ok(())
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: SystemTime,
}
fn stamp(meta: &Metadata) -> io::Result<Stamp> {
    validate_metadata(meta)?;
    Ok(Stamp {
        len: meta.len(),
        modified: meta.modified()?,
    })
}
fn changed_during_read() -> io::Error {
    io::Error::other("input changed during comparison; retry with stable files")
}
fn open_checked(path: &Path) -> io::Result<(File, Stamp)> {
    let path_stamp = stamp(&fs::symlink_metadata(path)?)?;
    #[cfg(windows)]
    let file = {
        use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
        // OPEN_REPARSE_POINT avoids following a concurrently swapped final link;
        // SEQUENTIAL_SCAN requests read-ahead for a one-pass, read-only workload.
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x00200000;
        const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x08000000;
        OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_SEQUENTIAL_SCAN)
            .open(path)?
    };
    #[cfg(not(windows))]
    let file = File::open(path)?;
    if stamp(&file.metadata()?)? != path_stamp {
        return Err(changed_during_read());
    }
    Ok((file, path_stamp))
}
fn verify_unchanged(path: &Path, file: &File, expected: Stamp) -> io::Result<()> {
    if stamp(&file.metadata()?)? != expected || stamp(&fs::symlink_metadata(path)?)? != expected {
        return Err(changed_during_read());
    }
    Ok(())
}
fn basename(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn append_hex(out: &mut String, data: &[u8], sampled: usize) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    if sampled >= MAX_SAMPLE {
        return;
    }
    for &byte in data.iter().take(MAX_SAMPLE - sampled) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 15)]));
    }
}

fn count_bucket(b: &mut Bucket, k: Kind, len: u64) {
    match k {
        Kind::Equal => b.equal += len,
        Kind::Changed => b.changed += len,
        Kind::Added => b.added += len,
        Kind::Removed => b.removed += len,
    }
}
/// Consume consecutive bytes of one kind, preserving runs across read and bucket boundaries.
fn apply_span(
    c: &mut Comparison,
    last: &mut Kind,
    run_len: &mut u64,
    bucket_width: u64,
    mut offset: u64,
    k: Kind,
    a: &[u8],
    b: &[u8],
) {
    let len = a.len().max(b.len()) as u64;
    if len == 0 {
        return;
    }
    match k {
        Kind::Equal => c.equal_bytes += len,
        Kind::Changed => c.changed_bytes += len,
        Kind::Added => c.added_bytes += len,
        Kind::Removed => c.removed_bytes += len,
    }
    if *last != k {
        *run_len = 0;
    }
    if k != Kind::Equal {
        c.first_diff_offset.get_or_insert(offset);
        c.last_diff_offset = Some(offset + len - 1);
        *run_len += len;
        c.longest_diff_run = c.longest_diff_run.max(*run_len);
        if *last != k {
            c.ranges_total += 1;
            if c.ranges.len() < c.max_ranges {
                c.ranges.push(Range {
                    offset,
                    length: 0,
                    kind: k.label().to_owned(),
                    a_hex: String::new(),
                    b_hex: String::new(),
                });
            }
        }
        // Once the configured preview runs are complete, store no further range samples.
        if c.ranges_total <= c.max_ranges as u64 {
            let r = c.ranges.last_mut().expect("range exists");
            let sampled = r.length.min(MAX_SAMPLE as u64) as usize;
            append_hex(&mut r.a_hex, a, sampled);
            append_hex(&mut r.b_hex, b, sampled);
            r.length += len;
        }
    }
    *last = k;
    let mut remaining = len;
    while remaining > 0 {
        let bucket = &mut c.buckets[(offset / bucket_width) as usize];
        let count = remaining.min(bucket.offset + bucket.length - offset);
        count_bucket(bucket, k, count);
        offset += count;
        remaining -= count;
    }
}

/// Compare byte content at the same offset. A length difference is classified only
/// at the tail: B has extra bytes => added; A has extra bytes => removed.
/// This is not an edit-alignment algorithm and does not infer a shifted insertion.
/// All reads are streamed in bounded buffers. File names, ranges and byte samples
/// remain in the returned local result; only the configured number of nonidentical runs are stored (256 by default).
/// The count of runs and the bucket totals still represent the entire comparison.
///
/// Checks lengths and modification times before/after. This catches ordinary concurrent
/// changes but is not an atomic filesystem snapshot (timestamps may be restored or coarse).
pub fn compare(a: &Path, b: &Path) -> io::Result<Comparison> {
    compare_with_limit(a, b, MAX_RANGES)
}

/// Compare files with a caller-selected preview limit. Accepts 0..=4096,
/// including zero to retain no hex samples. All aggregate counts remain exact.
pub fn compare_with_limit(a: &Path, b: &Path, max_ranges: usize) -> io::Result<Comparison> {
    if max_ranges > MAX_SELECTABLE_RANGES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "max_ranges must be 0..=4096",
        ));
    }
    let now = Instant::now();
    let (mut af, astamp) = open_checked(a)?;
    let (mut bf, bstamp) = open_checked(b)?;
    let max_size = astamp.len.max(bstamp.len);
    let bucket_width = max_size.div_ceil(MAX_BUCKETS).max(1);
    let mut buckets = Vec::new();
    let mut at = 0u64;
    while at < max_size {
        let length = bucket_width.min(max_size - at);
        buckets.push(Bucket {
            offset: at,
            length,
            ..Bucket::default()
        });
        at += length;
    }
    let mut c = Comparison {
        redacted: false,
        a_name: basename(a),
        b_name: basename(b),
        a_size: astamp.len,
        b_size: bstamp.len,
        equal_bytes: 0,
        changed_bytes: 0,
        added_bytes: 0,
        removed_bytes: 0,
        elapsed_ms: 0,
        a_crc32: None,
        b_crc32: None,
        first_diff_offset: None,
        last_diff_offset: None,
        longest_diff_run: 0,
        ranges_total: 0,
        max_ranges,
        ranges_truncated: false,
        ranges: Vec::new(),
        buckets,
    };
    let mut left = vec![0u8; BUFFER_SIZE];
    let mut right = vec![0u8; BUFFER_SIZE];
    let mut last = Kind::Equal;
    let mut run_len = 0;
    let mut offset = 0u64;
    let mut a_crc32 = u32::MAX;
    let mut b_crc32 = u32::MAX;
    while offset < max_size {
        let n = (max_size - offset).min(BUFFER_SIZE as u64) as usize;
        let na = astamp.len.saturating_sub(offset).min(n as u64) as usize;
        let nb = bstamp.len.saturating_sub(offset).min(n as u64) as usize;
        af.read_exact(&mut left[..na])?;
        bf.read_exact(&mut right[..nb])?;
        a_crc32 = crc32_update(a_crc32, &left[..na]);
        b_crc32 = crc32_update(b_crc32, &right[..nb]);
        let common = na.min(nb);
        // Fast path: equal chunks need neither one-by-one counting nor run creation.
        if common > 0 && left[..common] == right[..common] {
            apply_span(
                &mut c,
                &mut last,
                &mut run_len,
                bucket_width,
                offset,
                Kind::Equal,
                &left[..common],
                &right[..common],
            );
        } else {
            let mut i = 0;
            while i < common {
                let equal = left[i] == right[i];
                let kind = if equal { Kind::Equal } else { Kind::Changed };
                let begin = i;
                i += 1;
                while i < common && (left[i] == right[i]) == equal {
                    i += 1;
                }
                apply_span(
                    &mut c,
                    &mut last,
                    &mut run_len,
                    bucket_width,
                    offset + begin as u64,
                    kind,
                    &left[begin..i],
                    &right[begin..i],
                );
            }
        }
        if na > common {
            apply_span(
                &mut c,
                &mut last,
                &mut run_len,
                bucket_width,
                offset + common as u64,
                Kind::Removed,
                &left[common..na],
                &[],
            );
        }
        if nb > common {
            apply_span(
                &mut c,
                &mut last,
                &mut run_len,
                bucket_width,
                offset + common as u64,
                Kind::Added,
                &[],
                &right[common..nb],
            );
        }
        offset += n as u64;
    }
    verify_unchanged(a, &af, astamp)?;
    verify_unchanged(b, &bf, bstamp)?;
    c.a_crc32 = Some(!a_crc32);
    c.b_crc32 = Some(!b_crc32);
    c.ranges_truncated = c.ranges_total > c.ranges.len() as u64;
    c.elapsed_ms = now.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
    Ok(c)
}

impl Comparison {
    /// Remove file names, fingerprints, and all retained byte samples before serialization.
    /// Sizes, offsets and change distribution remain potentially sensitive.
    pub fn redact(&mut self) {
        self.redacted = true;
        self.a_crc32 = None;
        self.b_crc32 = None;
        self.a_name = "File A".into();
        self.b_name = "File B".into();
        for range in &mut self.ranges {
            range.a_hex.clear();
            range.b_hex.clear();
        }
    }
}

fn json_string(s: &mut String, value: &str) {
    use std::fmt::Write as _;
    s.push('"');
    for ch in value.chars() {
        match ch {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\t' => s.push_str("\\t"),
            '\r' => s.push_str("\\r"),
            '\u{08}' => s.push_str("\\b"),
            '\u{0c}' => s.push_str("\\f"),
            '<' | '>' | '&' | '\u{2028}' | '\u{2029}' => write!(s, "\\u{:04X}", ch as u32).unwrap(),
            c if c <= '\u{1f}' => write!(s, "\\u{:04X}", c as u32).unwrap(),
            c => s.push(c),
        }
    }
    s.push('"');
}
/// Serialize a bounded comparison for a local HTML report. Strings escape HTML
/// metacharacters and JavaScript line separators as well as ordinary JSON escapes,
/// so a crafted filename cannot close a script tag.
pub fn to_json(c: &Comparison) -> String {
    use std::fmt::Write as _;
    let mut s = String::new();
    write!(s, r#"{{"redacted":{},"a_name":"#, c.redacted).unwrap();
    json_string(&mut s, &c.a_name);
    s.push_str(r#","b_name":"#);
    json_string(&mut s, &c.b_name);
    s.push_str(r#","a_crc32":"#);
    if let Some(crc) = c.a_crc32.filter(|_| !c.redacted) {
        write!(s, r#""{crc:08X}""#).unwrap();
    } else {
        s.push_str("null");
    }
    s.push_str(r#","b_crc32":"#);
    if let Some(crc) = c.b_crc32.filter(|_| !c.redacted) {
        write!(s, r#""{crc:08X}""#).unwrap();
    } else {
        s.push_str("null");
    }
    write!(s,r#","a_size":{},"b_size":{},"equal_bytes":{},"changed_bytes":{},"added_bytes":{},"removed_bytes":{},"elapsed_ms":{},"ranges_total":{},"max_ranges":{},"ranges_truncated":{},"first_diff_offset":{},"last_diff_offset":{},"longest_diff_run":{},"ranges":["#,
        c.a_size,c.b_size,c.equal_bytes,c.changed_bytes,c.added_bytes,c.removed_bytes,
        c.elapsed_ms,c.ranges_total,c.max_ranges,c.ranges_truncated,
        c.first_diff_offset.map_or_else(|| "null".into(), |v| v.to_string()),
        c.last_diff_offset.map_or_else(|| "null".into(), |v| v.to_string()),
        c.longest_diff_run).unwrap();
    for (i, r) in c.ranges.iter().enumerate() {
        if i != 0 {
            s.push(',');
        }
        write!(
            s,
            r#"{{"offset":{},"length":{},"kind":"#,
            r.offset, r.length
        )
        .unwrap();
        json_string(&mut s, &r.kind);
        s.push_str(r#","a_hex":"#);
        json_string(&mut s, &r.a_hex);
        s.push_str(r#","b_hex":"#);
        json_string(&mut s, &r.b_hex);
        s.push('}');
    }
    s.push_str(r#"],"buckets":["#);
    for (i, b) in c.buckets.iter().enumerate() {
        if i != 0 {
            s.push(',');
        }
        write!(
            s,
            r#"{{"offset":{},"length":{},"equal":{},"changed":{},"added":{},"removed":{}}}"#,
            b.offset, b.length, b.equal, b.changed, b.added, b.removed
        )
        .unwrap();
    }
    s.push_str("]}");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };
    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Fixture {
        root: PathBuf,
        names: Vec<PathBuf>,
    }
    impl Fixture {
        fn new() -> Self {
            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root = std::env::temp_dir().join(format!(
                "filedna-test-{}-{time}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).expect("create isolated fixture");
            Self {
                root,
                names: Vec::new(),
            }
        }
        fn file(&mut self, name: &str, data: &[u8]) -> PathBuf {
            let path = self.root.join(name);
            fs::write(&path, data).unwrap();
            self.names.push(path.clone());
            path
        }
        fn pair(&mut self, a: &[u8], b: &[u8]) -> (PathBuf, PathBuf) {
            (self.file("a.bin", a), self.file("b.bin", b))
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            assert_eq!(self.root.parent(), Some(std::env::temp_dir().as_path()));
            assert!(
                self.root
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("filedna-test-")
            );
            for p in &self.names {
                assert_eq!(p.parent(), Some(self.root.as_path()));
                fs::remove_file(p).expect("remove fixture file");
            }
            fs::remove_dir(&self.root).expect("remove empty fixture directory");
        }
    }

    fn assert_totals(c: &Comparison) {
        assert_eq!(c.equal_bytes + c.changed_bytes + c.removed_bytes, c.a_size);
        assert_eq!(c.equal_bytes + c.changed_bytes + c.added_bytes, c.b_size);
        assert!(c.buckets.len() <= 128);
        let mut offset = 0;
        for b in &c.buckets {
            assert_eq!(b.offset, offset);
            assert!(b.length > 0);
            assert_eq!(b.equal + b.changed + b.added + b.removed, b.length);
            offset += b.length;
        }
        assert_eq!(offset, c.a_size.max(c.b_size));
        assert_eq!(
            c.buckets.iter().map(|b| b.equal).sum::<u64>(),
            c.equal_bytes
        );
        assert_eq!(
            c.buckets.iter().map(|b| b.changed).sum::<u64>(),
            c.changed_bytes
        );
        assert_eq!(
            c.buckets.iter().map(|b| b.added).sum::<u64>(),
            c.added_bytes
        );
        assert_eq!(
            c.buckets.iter().map(|b| b.removed).sum::<u64>(),
            c.removed_bytes
        );
    }

    #[test]
    fn identical_files_have_only_equal_bytes_and_basename() {
        let mut f = Fixture::new();
        let (a, b) = f.pair(b"\0ABC\xff", b"\0ABC\xff");
        let c = compare(&a, &b).unwrap();
        assert_eq!((c.a_name.as_str(), c.b_name.as_str()), ("a.bin", "b.bin"));
        assert_eq!(
            (
                c.equal_bytes,
                c.changed_bytes,
                c.added_bytes,
                c.removed_bytes
            ),
            (5, 0, 0, 0)
        );
        assert_eq!(c.ranges_total, 0);
        assert!(!c.ranges_truncated);
        assert!(c.ranges.is_empty());
        assert_totals(&c);
    }
    #[test]
    fn empty_files_have_zero_buckets() {
        let mut f = Fixture::new();
        let (a, b) = f.pair(b"", b"");
        let c = compare(&a, &b).unwrap();
        assert_totals(&c);
        assert_eq!(c.ranges_total, 0);
        assert!(c.buckets.is_empty());
    }
    #[test]
    fn mixed_changes_and_added_tail_are_exact() {
        let mut f = Fixture::new();
        let (a, b) = f.pair(&[1, 2, 3, 4, 5], &[1, 9, 10, 4, 5, 11, 12]);
        let c = compare(&a, &b).unwrap();
        assert_totals(&c);
        assert_eq!(
            (
                c.equal_bytes,
                c.changed_bytes,
                c.added_bytes,
                c.removed_bytes
            ),
            (3, 2, 2, 0)
        );
        assert_eq!(c.ranges_total, 2);
        let r = &c.ranges[0];
        assert_eq!(
            (
                r.offset,
                r.length,
                r.kind.as_str(),
                r.a_hex.as_str(),
                r.b_hex.as_str()
            ),
            (1, 2, "changed", "02 03", "09 0A")
        );
        let r = &c.ranges[1];
        assert_eq!(
            (
                r.offset,
                r.length,
                r.kind.as_str(),
                r.a_hex.as_str(),
                r.b_hex.as_str()
            ),
            (5, 2, "added", "", "0B 0C")
        );
    }
    #[test]
    fn removed_tail_is_not_counted_as_changed() {
        let mut f = Fixture::new();
        let (a, b) = f.pair(&[8, 9, 10], &[8]);
        let c = compare(&a, &b).unwrap();
        assert_totals(&c);
        assert_eq!(
            (
                c.equal_bytes,
                c.changed_bytes,
                c.added_bytes,
                c.removed_bytes
            ),
            (1, 0, 0, 2)
        );
        let r = &c.ranges[0];
        assert_eq!(
            (
                r.offset,
                r.length,
                r.kind.as_str(),
                r.a_hex.as_str(),
                r.b_hex.as_str()
            ),
            (1, 2, "removed", "09 0A", "")
        );
    }
    #[test]
    fn change_crosses_buffer_and_bucket_boundaries_as_one_run() {
        let a = vec![0u8; 131_200];
        let mut b = a.clone();
        b[65_500..65_580].fill(0xBE);
        let mut f = Fixture::new();
        let (p, q) = f.pair(&a, &b);
        let c = compare(&p, &q).unwrap();
        assert_totals(&c);
        assert_eq!(c.changed_bytes, 80);
        assert_eq!(c.ranges_total, 1);
        let r = &c.ranges[0];
        assert_eq!((r.offset, r.length), (65_500, 80));
        assert_eq!(r.a_hex.split_whitespace().count(), 32);
        assert_eq!(r.b_hex, vec!["BE"; 32].join(" "));
    }
    #[test]
    fn many_runs_keep_first_256_and_count_every_run() {
        let a = vec![0u8; 600];
        let mut b = a.clone();
        for i in (0..600).step_by(2) {
            b[i] = 1;
        }
        let mut f = Fixture::new();
        let (p, q) = f.pair(&a, &b);
        let c = compare(&p, &q).unwrap();
        assert_totals(&c);
        assert_eq!(
            (c.changed_bytes, c.ranges_total, c.ranges.len()),
            (300, 300, 256)
        );
        assert!(c.ranges_truncated);
        assert_eq!(c.ranges.last().unwrap().offset, 510);
    }
    #[test]
    fn json_is_structured_and_safe_in_html_script() {
        let mut f = Fixture::new();
        let (p, q) = f.pair(&[1], &[2]);
        let mut c = compare(&p, &q).unwrap();
        c.a_name = "</script>&>\"\\\n\t\r\u{2028}\u{2029}\u{0001}".to_owned();
        let s = to_json(&c);
        assert!(
            s.contains(r#""a_name":"\u003C/script\u003E\u0026\u003E\"\\\n\t\r\u2028\u2029\u0001""#),
            "{s}"
        );
        assert!(!s.contains("</script>"));
        assert!(s.contains(r#""changed_bytes":1"#));
        assert!(s.contains(r#""kind":"changed""#));
        assert!(s.contains(
            r#""buckets":[{"offset":0,"length":1,"equal":0,"changed":1,"added":0,"removed":0}]"#
        ));
    }
    #[test]
    fn non_regular_and_missing_paths_are_rejected() {
        let mut f = Fixture::new();
        let a = f.file("a.bin", b"abc");
        assert!(compare(&a, &f.root).is_err());
        assert!(compare(&f.root.join("missing"), &a).is_err());
    }
    #[test]
    fn links_are_rejected_when_supported() {
        let mut f = Fixture::new();
        let a = f.file("a.bin", b"abc");
        let link = f.root.join("link");
        #[cfg(unix)]
        let created = std::os::unix::fs::symlink(&a, &link);
        #[cfg(windows)]
        let created = std::os::windows::fs::symlink_file(&a, &link);
        #[cfg(any(unix, windows))]
        if created.is_ok() {
            f.names.push(link.clone());
            assert!(compare(&link, &a).is_err());
        }
    }
    #[test]
    fn compares_large_mixed_inputs_against_naive_oracle() {
        let mut f = Fixture::new();
        // Both directions exercise differential tail reads and sample retention.
        for (case, la, lb) in [
            (0, 131_079, 100_033),
            (1, 65_529, 130_001),
            (2, 0, 66_000),
            (3, 66_000, 0),
        ] {
            let a: Vec<u8> = (0..la).map(|i| (i % 251) as u8).collect();
            let b: Vec<u8> = (0..lb)
                .map(|i| {
                    if i % 7 < 3 {
                        (i % 251) as u8
                    } else {
                        (i % 251) as u8 ^ 0xFF
                    }
                })
                .collect();
            let p = f.file(&format!("case{case}-a.bin"), &a);
            let q = f.file(&format!("case{case}-b.bin"), &b);
            let c = compare(&p, &q).unwrap();
            assert_totals(&c);
            let kinds: Vec<&str> = (0..la.max(lb))
                .map(|i| match (a.get(i), b.get(i)) {
                    (Some(x), Some(y)) if x == y => "equal",
                    (Some(_), Some(_)) => "changed",
                    (None, Some(_)) => "added",
                    (Some(_), None) => "removed",
                    _ => unreachable!(),
                })
                .collect();
            let mut expected = Vec::new();
            for (i, &k) in kinds.iter().enumerate() {
                if k == "equal" {
                    continue;
                }
                if i == 0 || kinds[i - 1] != k {
                    expected.push((i, k));
                }
            }
            assert_eq!(c.ranges_total, expected.len() as u64);
            assert_eq!(c.ranges.len(), expected.len().min(MAX_RANGES));
            for (r, (start, k)) in c.ranges.iter().zip(expected) {
                let real_len = kinds[start..].iter().take_while(|&&v| v == k).count();
                assert_eq!(
                    (r.offset, r.length, r.kind.as_str()),
                    (start as u64, real_len as u64, k)
                );
                let sample = |data: &[u8]| -> String {
                    (start..start + real_len.min(MAX_SAMPLE))
                        .filter_map(|i| data.get(i))
                        .map(|x| format!("{x:02X}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                assert_eq!(r.a_hex, sample(&a));
                assert_eq!(r.b_hex, sample(&b));
            }
            for b in &c.buckets {
                let slice = &kinds[b.offset as usize..(b.offset + b.length) as usize];
                let count = |k| slice.iter().filter(|&&v| v == k).count() as u64;
                assert_eq!(
                    (b.equal, b.changed, b.added, b.removed),
                    (
                        count("equal"),
                        count("changed"),
                        count("added"),
                        count("removed")
                    )
                );
            }
        }
    }

    #[test]
    fn whole_diff_bounds_and_longest_run_ignore_truncation() {
        let mut f = Fixture::new();
        let a = vec![0u8; 66_001];
        let mut b = a.clone();
        for i in (0..600).step_by(2) {
            b[i] = 1;
        }
        b[65_500..65_580].fill(42);
        let (p, q) = f.pair(&a, &b);
        let c = compare(&p, &q).unwrap();
        assert_eq!(c.first_diff_offset, Some(0));
        assert_eq!(c.last_diff_offset, Some(65_579));
        assert_eq!(c.longest_diff_run, 80);
        assert!(c.ranges_truncated);
        let json = to_json(&c);
        assert!(json.contains(r#""first_diff_offset":0"#));
        assert!(json.contains(r#""last_diff_offset":65579"#));
        assert!(json.contains(r#""longest_diff_run":80"#));
    }

    #[test]
    fn bounds_for_identical_files_and_kind_transition() {
        let mut f = Fixture::new();
        let a = f.file("left.bin", b"1234");
        let b = f.file("right.bin", b"123456");
        let c = compare(&a, &a).unwrap();
        assert_eq!(
            (c.first_diff_offset, c.last_diff_offset, c.longest_diff_run),
            (None, None, 0)
        );
        let json = to_json(&c);
        assert!(json.contains(r#""first_diff_offset":null"#));
        assert!(json.contains(r#""last_diff_offset":null"#));
        let c = compare(&a, &b).unwrap();
        assert_eq!(
            (c.first_diff_offset, c.last_diff_offset, c.longest_diff_run),
            (Some(4), Some(5), 2)
        );
        let d = f.file("other.bin", b"12xxxx");
        let c = compare(&a, &d).unwrap();
        assert_eq!(
            (c.first_diff_offset, c.last_diff_offset, c.longest_diff_run),
            (Some(2), Some(5), 2)
        );
    }

    #[test]
    fn bounded_previews_allow_zero_through_maximum() {
        let mut f = Fixture::new();
        let a = vec![0u8; 10_000];
        let mut b = a.clone();
        for i in (0..10_000).step_by(2) {
            b[i] = 1;
        }
        let (p, q) = f.pair(&a, &b);
        for cap in [0, 1, 13, 256, 4096] {
            let c = compare_with_limit(&p, &q, cap).unwrap();
            assert_totals(&c);
            assert_eq!(c.max_ranges, cap);
            assert_eq!(c.ranges.len(), cap);
            assert_eq!(
                (c.changed_bytes, c.ranges_total, c.longest_diff_run),
                (5000, 5000, 1)
            );
            assert_eq!(
                (c.first_diff_offset, c.last_diff_offset),
                (Some(0), Some(9998))
            );
            assert!(c.ranges_truncated);
            if cap > 0 {
                assert_eq!(c.ranges.last().unwrap().offset, 2 * (cap as u64 - 1));
            }
            assert!(to_json(&c).contains(&format!(r#""max_ranges":{cap}"#)));
        }
        let c = compare(&p, &q).unwrap();
        assert_eq!((c.max_ranges, c.ranges.len()), (256, 256));
        let err = compare_with_limit(&p, &q, 4097).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        let same = compare_with_limit(&p, &p, 0).unwrap();
        assert!(!same.ranges_truncated);
        assert!(same.ranges.is_empty());
    }
    #[test]
    fn crc32_known_vectors_and_redaction() {
        let mut f = Fixture::new();
        let a = f.file("vector.bin", b"123456789");
        let b = f.file("empty.bin", b"");
        let mut c = compare(&a, &b).unwrap();
        assert_eq!((c.a_crc32, c.b_crc32), (Some(0xCBF43926), Some(0)));
        let json = to_json(&c);
        assert!(json.contains(r#""a_crc32":"CBF43926""#));
        assert!(json.contains(r#""b_crc32":"00000000""#));
        c.redact();
        assert_eq!((c.a_crc32, c.b_crc32), (None, None));
        let json = to_json(&c);
        assert!(json.contains(r#""a_crc32":null"#));
        assert!(json.contains(r#""b_crc32":null"#));
        assert!(!json.contains("CBF43926"));
    }

    #[test]
    fn crc32_streams_over_multiple_buffers_and_unequal_tails() {
        // Independent expected values produced by independent bitwise reference implementation.
        let mut f = Fixture::new();
        let a: Vec<u8> = (0..150_000).map(|i| (i % 251) as u8).collect();
        let b: Vec<u8> = (0..70_000).map(|i| (i % 127) as u8).collect();
        let (p, q) = f.pair(&a, &b);
        let c = compare_with_limit(&p, &q, 0).unwrap();
        assert_eq!((c.a_crc32, c.b_crc32), (Some(0xEFEB8EB5), Some(0x06B9CFF0)));
        let r = compare(&q, &p).unwrap();
        assert_eq!((r.a_crc32, r.b_crc32), (c.b_crc32, c.a_crc32));
    }
    #[test]
    fn length_change_after_open_is_rejected() {
        let mut f = Fixture::new();
        let a = f.file("a.bin", b"abc");
        let (file, before) = open_checked(&a).unwrap();
        fs::write(&a, b"abcd").unwrap();
        assert!(verify_unchanged(&a, &file, before).is_err());
    }
}
