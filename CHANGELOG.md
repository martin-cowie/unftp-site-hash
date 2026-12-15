# Changelog

## 0.2.0 - 2026-12-15

- **Breaking:** requires libunftp 0.27 (previously 0.23) and unftp-core 0.1.2. Applications on
  earlier versions of libunftp should stay on unftp-site-hash 0.1.0.
- `HELP SITE` now lists `HASH`, and `HELP SITE HASH` describes its syntax and default algorithm.
- libunftp is no longer a dependency of this crate; the handler is built on unftp-core alone.

## 0.1.0 - 2026-10-13

- Initial release: `HashCommandHandler` implementing `SITE HASH` for libunftp, supporting
  SHA-256, SHA-1, MD5 and CRC32.
- Depends on the crates.io releases of libunftp 0.23 and unftp-core 0.1 rather than git `master`.
- Minimum supported Rust version is 1.89.
- Integration tests exercising the handler against a filesystem storage backend.
