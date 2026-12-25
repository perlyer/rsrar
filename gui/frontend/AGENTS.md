# `gui/frontend/AGENTS.md` — SolidJS 1.9 Rules

1. **No prop destructuring:** Solid component functions run once on mount. Always read `props.foo` directly or use `splitProps` / `mergeProps`.
2. **Control flow components:** Use `<Show>`, `<Switch>/<Match>`, and `<For>` instead of ternary `.map()` patterns.
3. **Zero-copy binary IPC:** Parse `vfs_get_viewport` (`"RSRV"`, magic `0x52535256`) `ArrayBuffer` payloads directly through `DataView` and a shared `TextDecoder`. Never convert large entry lists to JSON objects.
4. **2M+ row scroll ceiling:** Both Blink and WebKit clamp CSS heights at `33_554_431 px`. `VirtualTable` MUST scale scroll coordinates to `MAX_SAFE_SCROLL_PX = 16_000_000`.
5. **Typography & motion:** Apply `font-variant-numeric: tabular-nums` on every size, ratio, speed, hash, and ETA column. Animate only `transform`/`opacity` (`<= 150ms`) and respect `prefers-reduced-motion`.
6. **Bundle budget:** Keep `quick-progress.html` `< 15 KiB gzip` and total JS+CSS `< 65 KiB gzip`.
