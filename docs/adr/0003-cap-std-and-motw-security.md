# ADR 0003: Handle-Based `cap-std` Extraction & Transactional MOTW Propagation

- **Status:** Accepted (2026-12)
- **Context:** Path string checks before `File::create` are vulnerable to TOCTOU and two-stage symlink escapes. Writing `Zone.Identifier` after `FILE_ATTRIBUTE_READONLY` or `rename` enables Mark-of-the-Web bypasses.
- **Decision:**
  1. Open extraction destination directories once as `cap_std::fs::Dir` and disallow `std::fs::File::create` and `tar::Archive::unpack` outside `rsrar-security`.
  2. Normalize both `/` and `\` on all OSes; block `\0`, control chars, Unicode BiDi overrides, UNC/drive prefixes, NTFS ADS (`:`), and DOS reserved names (`CON`, `PRN`, `AUX`, `NUL`, `COM1..9`, `LPT1..9`).
  3. Defer all symlinks/hardlinks to a second pass (`finalize_links()`) validating targets stay inside the extraction root.
  4. Stamp `Zone.Identifier` / `com.apple.quarantine` / `user.xdg.origin.url` on the open `.rsrar-part-{seq}-{short}` temp file BEFORE applying `Read-Only` attributes and BEFORE atomic `rename`.
  5. Detect overlapping extents (`zbsm.zip`) prior to extraction and enforce dynamic compression ratio (`1000:1` after `64 MiB`) and free-space quotas.
