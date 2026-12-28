# macOS Finder Sync & Quick Actions Extension Guide

`rsrar` registers:
1. **`NSServices` Quick Actions** directly in `gui/src-tauri/Info.plist` (`Extract with rsrar`, `Create Archive with rsrar...`) — active immediately after installing `/Applications/rsrar.app`.
2. **UTI Document Declarations** (`LSHandlerRank: Owner` for `.rsrar` via `dev.rsrar.vault`; `LSHandlerRank: Alternate` for `.7z`, `.rar`, `.zip`, `.tar`, `.zst`, `.xz`, `.gz`, `.bz2`, `.lz4`, `.br`, `.iso`, `.udf`, `.dmg`, `.wim`, `.cab`, `.tgz`, `.tzst`, `.txz`, and `.tbz2`).
3. **URL Scheme** `rsrar-action://` for Finder extension IPC handoff.
4. **Native Drag-Out** via `NSDraggingItem` (`< 64 MiB`, or `< 256 MiB` for folder drags so Finder receives native `NSURL` directories) and lazy `NSFilePromiseProvider` (`acceptFirstMouse: true`, self-drop blocked).
