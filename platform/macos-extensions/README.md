# macOS Finder Sync & Quick Actions Extension Guide

`rsrar` registers:
1. **`NSServices` Quick Actions** directly in `gui/src-tauri/Info.plist` (`Extract with rsrar`, `Create Archive with rsrar`) — active immediately after installing `/Applications/rsrar.app`.
2. **UTI Document Declarations** (`LSHandlerRank: Alternate`) for `.rsrar`, `.7z`, `.rar`, `.zip`, `.tar.zst`, `.tar.xz`, `.tar.gz`, `.zst`, `.iso`, and `.dmg`.
3. **URL Scheme** `rsrar-action://` for Finder extension IPC handoff.
4. **Native Drag-Out** via `NSFilePromiseProvider` (`acceptFirstMouse: true`).
