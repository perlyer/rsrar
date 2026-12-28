// Shared IPC DTO types matching `gui/src-tauri/src/commands/*`.
import type { DecodedTaskSnapshot } from "./binaryQueue";

export type TaskSnapshot = DecodedTaskSnapshot;

export interface SessionMeta {
  sessionId: number;
  source: string;
  format: string;
  entryCount: number;
  isSolid: boolean;
  isEncrypted: boolean;
  hasTaint: boolean;
  activeEncoding: string;
  comment: string | null;
  isRemote: boolean;
  bytesTransferred: number;
  totalArchiveBytes: number;
  trafficSavedPct: number;
}

export interface FolderTreeNode {
  node_id: number;
  parent_id: number | null;
  name: string;
  has_children: boolean;
}

export interface BreadcrumbNode {
  node_id: number;
  name: string;
}

export interface PendingShellActionDto {
  kind: "extract-dialog" | "quick-compress";
  paths: string[];
  format: string | null;
}

export interface BinaryHeaderInfo {
  kind: string;
  arch: string;
  detail: string;
}

export interface HighlightedCodeDto {
  html: string;
  language: string;
  lineCount: number;
}

export interface ExifTagDto {
  tag: string;
  value: string;
}

export interface ConflictItemDto {
  archivePath: string;
  srcSize: number;
  dstSize: number;
  srcMtime: number;
  dstMtime: number;
  identicalBlake3: boolean;
}

export interface ContentSearchHit {
  entry_index: number;
  node_id: number;
  parent_dir_node: number;
  path: string;
  line_number: number;
  snippet: string;
}

export interface DiffReport {
  added: string[];
  removed: string[];
  changed: string[];
}

export interface PasswordProfile {
  id: string;
  label: string;
  hint: string | null;
  has_keyfile: boolean;
  keyfile_path?: string | null;
}

export type LanguageMode = "auto" | "en" | "ru";
export type ThemeMode = "system" | "light" | "dark";
export type RowDensity = "compact" | "normal" | "comfortable";
export type IoPriorityMode = "low" | "normal" | "high";

export interface AppSettingsDto {
  // Interface
  language: LanguageMode;
  theme: ThemeMode;
  uiScale: number;
  rowDensity: RowDensity;
  showTreeByDefault: boolean;
  showInspectorByDefault: boolean;
  autoPreviewReadme: boolean;
  defaultEncoding: string;
  // Extraction
  defaultSmartExtract: "auto" | "always" | "never";
  defaultOverwrite: "prompt" | "always" | "skip" | "rename" | "newer" | "fail";
  defaultExtractDirMode: "beside" | "custom";
  customExtractDir: string;
  skipOsJunk: boolean;
  preservePermissions: boolean;
  openFolderAfterExtract: boolean;
  // Compression
  defaultCreateFormat: "tar.zst" | "7z" | "zip" | "tar.xz" | "tar.gz" | "tar.zst.rsrar";
  defaultCreateLevel: number;
  defaultSmartCompress: boolean;
  defaultRespectGitignore: boolean;
  defaultEncryptHeaders: boolean;
  // Security
  preserveMotw: boolean;
  allowUnsafeLinks: boolean;
  zipBombMaxRatio: number;
  freeSpaceReserveMb: number;
  // System & Cache
  ioPriority: IoPriorityMode;
  remoteCachePages: number;
  // Updates & About
  autoUpdate: boolean;
  updateChannel: "stable" | "beta";
  githubUrl: string;
}

export const DEFAULT_APP_SETTINGS: AppSettingsDto = {
  language: "auto",
  theme: "system",
  uiScale: 100,
  rowDensity: "normal",
  showTreeByDefault: true,
  showInspectorByDefault: true,
  autoPreviewReadme: true,
  defaultEncoding: "auto",
  defaultSmartExtract: "auto",
  defaultOverwrite: "prompt",
  defaultExtractDirMode: "beside",
  customExtractDir: "~/Downloads",
  skipOsJunk: true,
  preservePermissions: true,
  openFolderAfterExtract: false,
  defaultCreateFormat: "tar.zst",
  defaultCreateLevel: 3,
  defaultSmartCompress: true,
  defaultRespectGitignore: false,
  defaultEncryptHeaders: true,
  preserveMotw: true,
  allowUnsafeLinks: false,
  zipBombMaxRatio: 1000,
  freeSpaceReserveMb: 512,
  ioPriority: "normal",
  remoteCachePages: 256,
  autoUpdate: true,
  updateChannel: "stable",
  githubUrl: "https://github.com/perlyer/rsrar",
};

export interface SystemDiagnosticsDto {
  version: string;
  osArch: string;
  sandboxMechanism: string;
  externalRar: string | null;
  externalUnrar: string | null;
  settingsPath: string;
  dragStagingBytes: number;
}

export interface UpdateStatusDto {
  status: "up_to_date" | "available" | "managed_by_distro" | "error";
  currentVersion: string;
  latestVersion: string;
  autoUpdateEnabled: boolean;
  channel: string;
  checkedAtUnix: number;
  canInstall: boolean;
  downloadUrl: string | null;
  notes: string | null;
  message: string;
}
