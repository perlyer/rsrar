// Human-readable size/date/method formatters and file-kind classifier.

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

const FILE_TYPE_LABELS: Record<string, string> = {
  rs: "Исходный код Rust",
  toml: "Конфигурация TOML",
  json: "Документ JSON",
  yaml: "Конфигурация YAML",
  yml: "Конфигурация YAML",
  md: "Документ Markdown",
  txt: "Текстовый файл",
  log: "Журнал",
  csv: "Таблица CSV",
  tsv: "Таблица TSV",
  pdf: "Документ PDF",
  lock: "Файл блокировки",
  xml: "Документ XML",
  ini: "Конфигурация INI",
  cfg: "Конфигурация CFG",
  env: "Переменные среды",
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
  if (isSymlink) return "Симлинк";
  if (isDir) return childCount !== undefined && childCount > 0 ? `Папка (${childCount})` : "Папка";
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return "Файл";
  const ext = name.slice(dot + 1).toLowerCase();
  const known = FILE_TYPE_LABELS[ext];
  if (known) return known;
  const upper = ext.toUpperCase();
  if (IMAGE_EXTS.has(ext)) return `Изображение ${upper}`;
  if (ARCHIVE_EXTS.has(ext)) return `Архив ${upper}`;
  if (CODE_EXTS.has(ext)) return `Код ${upper}`;
  if (AUDIO_EXTS.has(ext)) return `Аудио ${upper}`;
  if (VIDEO_EXTS.has(ext)) return `Видео ${upper}`;
  return `Файл ${upper}`;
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
