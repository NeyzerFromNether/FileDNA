# FileDNA 1.0

**Two files. Every differing byte position.**

FileDNA compares two regular files locally using a streaming Rust scanner and generates a standalone visual HTML report. It works with binary data, archives, textures, game assets, and text files. Nothing is uploaded or changed.

## What you see

- Original and candidate file lengths, exact equal and differing byte counts, and extra tail bytes.
- A proportional map of byte offsets, with equal, changed, added-tail and removed-tail regions.
- By default up to 256 contiguous difference ranges with the first 32 bytes per existing side as HEX samples. Set `--max-ranges N` (0–4096) to adjust the preview cap; 0 suppresses all ranges, preserving whole-file totals.
- Navigation, largest-first sorting, minimum length, offset and type filters in a self-contained offline report. Reset filters restores the complete retained range list and original sorting.
- Machine-readable JSON output; optional redacted snapshots without file names or byte samples.
- HTML and JSON include the first and last differing offsets (inclusive) and longest same-kind difference run across the entire file comparison, even when previews are truncated.
- Streaming CRC32 checksums for both inputs in HTML and JSON (non-cryptographic, not proof of identity); suppressed in redacted reports.

![FileDNA synthetic comparison](docs/preview.png)

## Start

Double-click the portable `filedna.exe` and enter two file paths, or drag one file onto the executable and enter the candidate path. The interactive terminal asks whether you want a redacted report. `--wizard` also enables this privacy prompt explicitly. Alternatively, run:

```powershell
filedna.exe "old.bin" "new.bin"
filedna.exe "old.bin" "new.bin" --output diff.html --no-open
filedna.exe "old.bin" "new.bin" --output diff.json
filedna.exe "old.bin" "new.bin" --output ranges.csv --max-ranges 4096

filedna.exe "old.bin" "new.bin" --redact --output share.html
filedna.exe --check "old.bin" "new.bin"
```

By default FileDNA creates a uniquely named report in the OS temporary directory and opens it in your default browser. A report contains filenames and byte samples; keep personal reports private. Use a new `.json` path for a machine-readable snapshot; JSON files are not auto-opened. A new `.csv` output exports retained range offsets (decimal and hex), lengths and types only; no names, fingerprints or byte samples. CSV is not auto-opened, and the CLI tells you how many ranges were retained. Spreadsheet applications may round very large decimal cells; the hexadecimal offset is exact. `--redact` replaces both file names with generic labels and removes all sample bytes and CRC32 checksums in HTML or JSON; sizes, ranges and byte distribution remain visible and may still be sensitive. Existing output files are never overwritten. On Windows, alternate data streams and device paths are rejected.

For automation or CI, `--check` only prints `Identical` or `Different` and does not create a report. Its exit codes are 0 (identical), 1 (different), and 2 (error). Other commands return 0 on success or 2 on error.

## How comparison works

Byte offset alignment is deliberate: offset X of A is compared with offset X of B. A middle insertion can shift all following comparisons. The tool does not infer a semantic edit, reconstruct content, patch files, or attempt to interpret the underlying format. Added and removed refer only to the non-overlapping tail. Identical counts are exact for the bytes read; concurrent file modifications can affect a read, and before/after metadata checks reject ordinary detected changes. This is not an atomic filesystem snapshot. The Rust counters use 64-bit integers; browser numbers beyond 2^53 bytes are approximate.

The scanner streams data using bounded buffers. Near-infinite alternating changes do not create an unbounded report: the displayed ranges and preview length are capped, while counts and map buckets still cover the whole input. No background process, app service, telemetry, account or network is required. FileDNA never executes input data.

## Build and verification

Rust stable with a standard linker (MSVC on Windows). No Cargo dependencies.

```sh
cargo test --locked --offline
cargo build --release --locked --offline
node tests/report-ui.cjs
```

The Windows executable is `target/release/filedna.exe`. Run `./demo.ps1` after building to generate a deterministic comparison of dummy bytes. Tests never read private user files.

Optional real Chromium smoke test with the generated synthetic report:

```sh
node tests/browser-smoke.cjs path/to/FileDNA-Demo.html
```
