// Human-readable size/date/method formatters and localized file-kind classifier.
import { tr } from "../stores/i18n";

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

export function formatDateShort(sec: bigint): string {
  return formatDateTime(sec);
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

const IMAGE_EXTS = new Set(["png", "jpg", "jpeg", "webp", "gif", "svg", "ico", "bmp", "avif"]);
const ARCHIVE_EXTS = new Set(["zip", "rar", "7z", "tar", "gz", "tgz", "zst", "xz", "bz2", "lz4", "br", "rsrar", "dmg", "iso", "wim", "cab", "deb", "rpm"]);
const CODE_EXTS = new Set(["ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "go", "c", "cpp", "h", "hpp", "swift", "kt", "java", "sh", "bash", "zsh", "html", "css", "scss", "sql", "lua", "rb"]);
const AUDIO_EXTS = new Set(["mp3", "wav", "flac", "ogg", "m4a", "aac"]);
const VIDEO_EXTS = new Set(["mp4", "mov", "webm", "mkv", "avi"]);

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

export function methodLabel(code: number): string {
  const map: Record<number, string> = {
    0: "Store",
    1: "Deflate",
    2: "Deflate64",
    3: "BZip2",
    4: "LZMA",
    5: "LZMA2",
    6: "Zstd",
    7: "LZ4",
    8: "Brotli",
    9: "PPMd",
    10: "LZFSE",
    11: "XPRESS",
    12: "LZX",
    13: "RAR",
    14: "AEAD",
    15: "LZMS",
  };
  return map[code] ?? "—";
}

export type FileKind = "archive" | "code" | "image" | "file";

export function classifyFileKind(name: string): FileKind {
  const lower = name.toLowerCase();
  if (/\.(zip|7z|rar|tar|gz|tgz|zst|xz|bz2|lz4|br|rsrar|iso|dmg|wim|cab|deb|rpm)$/.test(lower)) {
    return "archive";
  }
  if (/\.(rs|ts|tsx|js|jsx|py|go|c|h|cpp|hpp|java|kt|swift|sh|toml|yaml|yml|json|xml|css|html|sql|md)$/.test(lower)) {
    return "code";
  }
  if (/\.(png|jpe?g|webp|gif|svg|bmp|ico|avif)$/.test(lower)) {
    return "image";
  }
  return "file";
}

export function defaultExtractDirFor(source: string): string {
  if (/^(https?|s3):\/\//i.test(source)) return "~/Downloads";
  const sep = Math.max(source.lastIndexOf("/"), source.lastIndexOf("\\"));
  return sep > 0 ? source.slice(0, sep) : ".";
}
