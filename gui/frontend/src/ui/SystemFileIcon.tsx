import { Show, createEffect, createSignal } from "solid-js";
import { isTauri, previewProtocolUrl } from "../ipc/client";

export interface SystemFileIconProps {
  name: string;
  isDir?: boolean;
  isParent?: boolean;
  size?: number;
}

type FileIconKind =
  | "archive"
  | "image"
  | "code"
  | "exec"
  | "media"
  | "pdf"
  | "sheet"
  | "doc";

const ARCHIVE_EXT = new Set([
  "rsrar", "rar", "7z", "zip", "tar", "gz", "tgz", "zst", "tzst", "xz", "txz",
  "bz2", "tbz2", "lz4", "br", "iso", "udf", "dmg", "wim", "cab", "deb", "rpm",
  "squashfs", "001",
]);
const IMAGE_EXT = new Set([
  "png", "jpg", "jpeg", "webp", "gif", "svg", "bmp", "ico", "avif", "tif", "tiff", "tga",
]);
const CODE_EXT = new Set([
  "rs", "ts", "tsx", "js", "jsx", "json", "mcmeta", "toml", "yaml", "yml", "xml",
  "html", "css", "scss", "py", "go", "c", "h", "cpp", "hpp", "cs", "java", "kt",
  "swift", "sh", "bash", "zsh", "bat", "cmd", "ps1", "sql", "ini", "cfg", "conf", "lock",
]);
const EXEC_EXT = new Set([
  "exe", "msi", "dll", "sys", "jar", "apk", "appimage", "so", "dylib", "wasm", "bin",
]);
const MEDIA_EXT = new Set([
  "mp3", "wav", "flac", "ogg", "m4a", "aac", "opus", "mp4", "mkv", "webm", "mov", "avi",
]);
const SHEET_EXT = new Set(["csv", "tsv", "xls", "xlsx", "ods", "parquet"]);

function extensionOf(name: string): string {
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return "file";
  return name.slice(dot + 1).toLowerCase().replace(/[^a-z0-9]/g, "").slice(0, 16) || "file";
}

function classifyExt(ext: string): FileIconKind {
  if (ARCHIVE_EXT.has(ext)) return "archive";
  if (IMAGE_EXT.has(ext)) return "image";
  if (CODE_EXT.has(ext)) return "code";
  if (EXEC_EXT.has(ext)) return "exec";
  if (MEDIA_EXT.has(ext)) return "media";
  if (ext === "pdf") return "pdf";
  if (SHEET_EXT.has(ext)) return "sheet";
  return "doc";
}

function FluentVectorIcon(props: { ext: string; isDir?: boolean; isParent?: boolean; size: number }) {
  const sz = () => props.size;
  const kind = () => classifyExt(props.ext);

  return (
    <Show
      when={!props.isDir}
      fallback={
        <svg width={sz()} height={sz()} viewBox="0 0 20 20" fill="none" aria-hidden="true" style={{ "flex-shrink": 0, display: "block" }}>
          <path d="M2 5.2C2 4.1 2.9 3.2 4 3.2h4.1c.6 0 1.1.27 1.48.72l.84 1.03H16c1.1 0 2 .9 2 2v8.1c0 1.1-.9 2-2 2H4c-1.1 0-2-.9-2-2V5.2Z" fill="#D98A1C" />
          <path d="M2 7.3c0-.94.76-1.7 1.7-1.7h12.6c.94 0 1.7.76 1.7 1.7v7.8c0 1.05-.85 1.9-1.9 1.9H3.9A1.9 1.9 0 0 1 2 15.1V7.3Z" fill="#F5B841" />
          <path d="M2.2 7.4c.14-.72.77-1.25 1.53-1.25h12.54c.76 0 1.39.53 1.53 1.25H2.2Z" fill="#FDE08D" fill-opacity="0.65" />
          <Show when={props.isParent}>
            <path d="M10 14.3V8.8m0 0-2.3 2.2M10 8.8l2.3 2.2" stroke="#5C3404" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" />
          </Show>
        </svg>
      }
    >
      <svg width={sz()} height={sz()} viewBox="0 0 20 20" fill="none" aria-hidden="true" style={{ "flex-shrink": 0, display: "block" }}>
        <Show when={kind() === "archive"}>
          <rect x="2.5" y="3" width="15" height="14" rx="3" fill="#D8642E" />
          <rect x="2.5" y="3" width="15" height="4.2" rx="2" fill="#EE834E" />
          <rect x="8.6" y="3" width="2.8" height="14" fill="#4A2110" fill-opacity="0.46" />
          <rect x="8.9" y="8.2" width="2.2" height="3.4" rx="0.7" fill="#FDE5D2" />
        </Show>

        <Show when={kind() === "image"}>
          <rect x="2.5" y="3" width="15" height="14" rx="2.8" fill="#0E7490" />
          <circle cx="7.2" cy="7.3" r="1.6" fill="#FDE047" />
          <path d="M3 14.6 7.4 10l3.2 3.1 2.3-2.1 4.1 3.6v.6A1.8 1.8 0 0 1 15.2 17H4.8A1.8 1.8 0 0 1 3 15.2v-.6Z" fill="#38BDF8" />
        </Show>

        <Show when={kind() === "code"}>
          <path d="M4.5 2.5h7.6l3.9 3.9v11.1a1.5 1.5 0 0 1-1.5 1.5h-10A1.5 1.5 0 0 1 3 17.5v-13A1.5 1.5 0 0 1 4.5 2.5Z" fill="#283040" stroke="#4B5874" stroke-width="0.9" />
          <path d="M8.1 9.2 5.9 11.3l2.2 2.1M11.9 9.2l2.2 2.1-2.2 2.1" stroke="#F59E0B" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round" />
        </Show>

        <Show when={kind() === "exec"}>
          <rect x="2.5" y="3" width="15" height="14" rx="2.8" fill="#1E3A34" stroke="#10B981" stroke-width="1" />
          <rect x="2.5" y="3" width="15" height="3.6" rx="1.8" fill="#10B981" />
          <path d="m6.5 10.2 2.2 2-2.2 2M10.4 14.2h3.1" stroke="#6EE7B7" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
        </Show>

        <Show when={kind() === "media"}>
          <rect x="2.5" y="3" width="15" height="14" rx="3" fill="#5B21B6" />
          <path d="M8.2 7.2 13.6 10l-5.4 2.8V7.2Z" fill="#DDD6FE" />
        </Show>

        <Show when={kind() === "pdf"}>
          <path d="M4.5 2.5h7.6l3.9 3.9v11.1a1.5 1.5 0 0 1-1.5 1.5h-10A1.5 1.5 0 0 1 3 17.5v-13A1.5 1.5 0 0 1 4.5 2.5Z" fill="#991B1B" />
          <path d="M12 2.5v4h4" fill="#FCA5A5" fill-opacity="0.45" />
          <path d="M6.2 12.8h7.6M6.2 9.8h4.8" stroke="#FEE2E2" stroke-width="1.5" stroke-linecap="round" />
        </Show>

        <Show when={kind() === "sheet"}>
          <path d="M4.5 2.5h7.6l3.9 3.9v11.1a1.5 1.5 0 0 1-1.5 1.5h-10A1.5 1.5 0 0 1 3 17.5v-13A1.5 1.5 0 0 1 4.5 2.5Z" fill="#14532D" stroke="#22C55E" stroke-width="0.9" />
          <path d="M6 9.5h8M6 12.5h8M9.8 7.8v6.5" stroke="#86EFAC" stroke-width="1.25" stroke-linecap="round" />
        </Show>

        <Show when={kind() === "doc"}>
          <path d="M4.5 2.5h7.6l3.9 3.9v11.1a1.5 1.5 0 0 1-1.5 1.5h-10A1.5 1.5 0 0 1 3 17.5v-13A1.5 1.5 0 0 1 4.5 2.5Z" fill="#CBD5E1" />
          <path d="M12.1 2.5v3.9H16" fill="#94A3B8" />
          <path d="M6.2 9.6h7.2M6.2 12.3h7.2M6.2 15h4.6" stroke="#475569" stroke-width="1.35" stroke-linecap="round" />
        </Show>
      </svg>
    </Show>
  );
}

/** Renders native OS system icons (`NSWorkspace` on macOS, `SHGetFileInfoW` on Windows), with vector fallback. */
export function SystemFileIcon(props: SystemFileIconProps) {
  const [failed, setFailed] = createSignal(false);
  const sz = () => props.size ?? 16;
  const ext = () => extensionOf(props.name);
  createEffect(() => {
    void ext();
    void props.isDir;
    setFailed(false);
  });
  const useNativeIcon = () => isTauri() && !failed();
  const src = () =>
    props.isDir
      ? previewProtocolUrl("/icon/dir")
      : previewProtocolUrl(`/icon/ext/${ext()}`);

  return (
    <Show
      when={useNativeIcon()}
      fallback={<FluentVectorIcon ext={ext()} isDir={props.isDir} isParent={props.isParent} size={sz()} />}
    >
      <img
        src={src()}
        width={sz()}
        height={sz()}
        alt=""
        draggable={false}
        decoding="async"
        style={{ width: `${sz()}px`, height: `${sz()}px`, "object-fit": "contain", "flex-shrink": 0, display: "block" }}
        onError={() => setFailed(true)}
      />
    </Show>
  );
}
