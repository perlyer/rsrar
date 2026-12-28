// Human-readable size/date/method formatters, theme/host utilities, and localized file-kind classifier.
import { tr } from "../stores/i18n";
import type { ThemeMode } from "./types";

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function applyThemeMode(mode: ThemeMode): void {
  if (typeof document === "undefined") return;
  const effective =
    mode === "system"
      ? typeof window !== "undefined" && window.matchMedia?.("(prefers-color-scheme: light)").matches
        ? "light"
        : "dark"
      : mode;
  document.documentElement.setAttribute("data-theme", effective);
}

export function formatBytes(n: bigint | number): string {
  const v = typeof n === "bigint" ? Number(n) : n;
  if (v < 1024) return `${v} B`;
  if (v < 1024 * 1024) return `${(v / 1024).toFixed(1)} KiB`;
  if (v < 1024 ** 3) return `${(v / 1024 ** 2).toFixed(2)} MiB`;
  return `${(v / 1024 ** 3).toFixed(2)} GiB`;
}

export function formatDateTime(sec: bigint): string {
  if (sec <= 0n) return "—";
  const d = new Date(Number(sec) * 1000);
  if (Number.isNaN(d.getTime())) return "—";
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** Shared encoding table matching all 11 VFS EncodingId variants. */
export const ENCODINGS: ReadonlyArray<readonly [string, string]> = [
  ["utf-8", "UTF-8"],
  ["cp866", "CP866 (DOS)"],
  ["windows-1251", "Windows-1251"],
  ["windows-1252", "Windows-1252"],
  ["cp437", "CP437 (DOS)"],
  ["cp850", "CP850 (DOS)"],
  ["cp852", "CP852 (DOS)"],
  ["shift-jis", "Shift-JIS"],
  ["gbk", "GBK"],
  ["big5", "Big5"],
  ["euc-kr", "EUC-KR"],
];

export function basename(path: string): string {
  const clean = path.replace(/[/\\]+$/, "");
  return clean.split(/[/\\]/).pop() || path;
}

export function getUiScale(): number {
  if (typeof document === "undefined") return 1;
  const raw = Number.parseFloat(
    getComputedStyle(document.documentElement).getPropertyValue("--ui-scale"),
  );
  return Number.isFinite(raw) && raw > 0.25 ? raw : 1;
}

const FILE_TYPE_LABELS: Record<string, [string, string]> = {
  rs: ["Rust Source", "Исходный код Rust"],
  toml: ["TOML Config", "Конфигурация TOML"],
  json: ["JSON Document", "Документ JSON"],
  yaml: ["YAML Config", "Конфигурация YAML"],
  yml: ["YAML Config", "Конфигурация YAML"],
  md: ["Markdown", "Документ Markdown"],
  txt: ["Plain Text", "Текстовый файл"],
  log: ["Log File", "Журнал"],
  csv: ["CSV Table", "Таблица CSV"],
  tsv: ["TSV Table", "Таблица TSV"],
  pdf: ["PDF Document", "Документ PDF"],
  lock: ["Lockfile", "Файл блокировки"],
  xml: ["XML Document", "Документ XML"],
  ini: ["INI Config", "Конфигурация INI"],
  cfg: ["Config File", "Конфигурация CFG"],
  env: ["Env Variables", "Переменные среды"],
};

const toSet = (s: string) => new Set(s.split(" "));
export const IMAGE_EXTS = toSet("png jpg jpeg webp gif svg ico bmp avif tif tiff tga");
export const ARCHIVE_EXTS = toSet("zip cbz cbr rar 7z tar gz tgz zst tzst xz txz bz2 tbz tbz2 lz4 lzma br rsrar dmg iso udf wim esd cab msi deb rpm squashfs appimage 001");
export const CODE_EXTS = toSet("rs toml ts tsx js jsx mjs cjs json mcmeta yaml yml xml py go c cpp h hpp cs swift kt java sh bash zsh bat cmd ps1 html css scss sql ini cfg conf lock lua rb");
export const AUDIO_EXTS = toSet("mp3 wav flac ogg m4a aac opus");
export const VIDEO_EXTS = toSet("mp4 mov webm mkv avi");
export const EXEC_EXTS = toSet("exe msi dll sys jar apk appimage so dylib wasm bin");
export const SHEET_EXTS = toSet("csv tsv xls xlsx ods parquet");

export function describeFileType(
  name: string,
  isDir: boolean,
  isSymlink: boolean,
  childCount?: number,
): string {
  if (isSymlink) return tr("Symlink", "Симлинк");
  if (isDir) {
    return childCount !== undefined && childCount > 0
      ? tr(`Folder (${childCount})`, `Папка (${childCount})`)
      : tr("Folder", "Папка");
  }
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return tr("File", "Файл");
  const ext = name.slice(dot + 1).toLowerCase();
  const known = FILE_TYPE_LABELS[ext];
  if (known) return tr(known[0], known[1]);
  const upper = ext.toUpperCase();
  if (IMAGE_EXTS.has(ext)) return tr(`${upper} Image`, `Изображение ${upper}`);
  if (ARCHIVE_EXTS.has(ext)) return tr(`${upper} Archive`, `Архив ${upper}`);
  if (CODE_EXTS.has(ext)) return tr(`${upper} Source`, `Код ${upper}`);
  if (AUDIO_EXTS.has(ext)) return tr(`${upper} Audio`, `Аудио ${upper}`);
  if (VIDEO_EXTS.has(ext)) return tr(`${upper} Video`, `Видео ${upper}`);
  return tr(`${upper} File`, `Файл ${upper}`);
}

export function formatPermissions(modeShort: number, isDir: boolean, isSymlink: boolean): string {
  const perms = (modeShort & 0o777) || (isSymlink ? 0o777 : isDir ? 0o755 : 0o644);
  const typeChar = isSymlink ? "l" : isDir ? "d" : "-";
  const bit = (mask: number, ch: string) => ((perms & mask) !== 0 ? ch : "-");
  return (
    typeChar +
    bit(0o400, "r") + bit(0o200, "w") + bit(0o100, "x") +
    bit(0o040, "r") + bit(0o020, "w") + bit(0o010, "x") +
    bit(0o004, "r") + bit(0o002, "w") + bit(0o001, "x")
  );
}

const METHODS = [
  "Store", "Deflate", "Deflate64", "BZip2", "LZMA", "LZMA2", "Zstd", "LZ4",
  "Brotli", "PPMd", "LZFSE", "XPRESS", "LZX", "RAR", "AEAD", "LZMS",
];

export function methodLabel(code: number): string {
  return METHODS[code] ?? "—";
}

export function defaultExtractDirFor(source: string): string {
  if (/^(https?|s3):\/\//i.test(source)) return "~/Downloads";
  const sep = Math.max(source.lastIndexOf("/"), source.lastIndexOf("\\"));
  return sep > 0 ? source.slice(0, sep) : ".";
}
