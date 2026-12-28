# ADR 0004: Platform-Native Drag-Out From Inside Archives

- **Status:** Accepted (2026-12)
- **Context:** HTML5 drag-and-drop cannot supply virtual archive files to OS file managers.
- **Decision:**
  1. Intercept `pointerdown` + `> 5 px` move in `VirtualTable` and invoke `start_native_drag_out`.
  2. Mode A (`< 64 MiB` total, or `< 256 MiB` on macOS when dragging folders so Finder receives native `NSURL` directories with icons/progress): fast extraction to a `0700` session temp dir + OS drag loop (`NSDraggingItem` / `CF_HDROP` / Wayland URI list).
  3. Mode B (`>= 64 MiB` lazy, or `>= 256 MiB` for macOS folder drags): macOS `NSFilePromiseProvider` streaming directly to Finder destination `NSURL` (`acceptFirstMouse: true`, self-drop disabled during drag); Windows STA COM `IDataObject` (`CFSTR_FILEDESCRIPTORW` + `IStream` `CFSTR_FILECONTENTS`) + `DoDragDrop`; Linux ephemeral FUSE3 mount in `/run/user/$UID/rsrar-dnd/{uuid}` with 30-second grace timer for Wayland spurious `leave()` events and automatic staging fallback if `/dev/fuse` is missing.
  4. Sweep orphaned drag session directories on startup and timer.
