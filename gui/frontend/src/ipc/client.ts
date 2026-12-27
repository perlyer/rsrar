import { Channel, invoke } from "@tauri-apps/api/core";
import { decodeQueuePacket } from "./binaryQueue";
import type {
  AppSettingsDto,
  BinaryHeaderInfo,
  BreadcrumbNode,
  ConflictItemDto,
  ContentSearchHit,
  DiffReport,
  EncodingPreviewItem,
  ExifTagDto,
  FolderTreeNode,
  HighlightedCodeDto,
  PasswordProfile,
  SessionMeta,
  SystemDiagnosticsDto,
  TaskSnapshot,
  UpdateStatusDto,
} from "./types";

export * from "./types";

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export const IS_MAC =
  typeof navigator !== "undefined" && /mac/i.test(navigator.platform || navigator.userAgent);

const USE_HTTP_SCHEME_HOST =
  typeof window !== "undefined" &&
  (window.location.hostname.endsWith(".localhost") || /windows/i.test(navigator.userAgent));

/** Builds a cross-platform `rsrar-preview` URI (`http://rsrar-preview.localhost/...` on Windows WebView2). */
export function previewProtocolUrl(path: string): string {
  const clean = path.startsWith("/") ? path : `/${path}`;
  return USE_HTTP_SCHEME_HOST
    ? `http://rsrar-preview.localhost${clean}`
    : `rsrar-preview://localhost${clean}`;
}

/** Formats a platform-native modifier shortcut (`⌘K` on macOS, `Ctrl+K` on Windows/Linux). */
export function modKey(key: string, shift = false): string {
  return IS_MAC ? `⌘${shift ? "⇧" : ""}${key}` : `Ctrl+${shift ? "Shift+" : ""}${key}`;
}

export const MAC_KEY_SYMBOLS = new Set(["⌘", "⇧", "⌥", "⌃", "←", "→"]);

/** Splits a shortcut string (`"Ctrl+Shift+F"` or `"⌘⇧F"`) into individual keycap tokens. */
export function splitKeyCombo(raw: string): string[] {
  const trimmed = raw.trim();
  if (!trimmed) return [];
  if (trimmed.includes("+")) return trimmed.split("+").filter(Boolean);
  const parts: string[] = [];
  let i = 0;
  while (i < trimmed.length && MAC_KEY_SYMBOLS.has(trimmed[i]!)) {
    parts.push(trimmed[i]!);
    i += 1;
  }
  const rest = trimmed.slice(i).trim();
  if (rest) parts.push(rest);
  return parts.length > 0 ? parts : [trimmed];
}

export async function archiveOpen(
  source: string,
  encoding?: string,
  password?: string,
): Promise<SessionMeta> {
  return invoke<SessionMeta>("archive_open", {
    source,
    encoding: encoding ?? null,
    password: password ?? null,
  });
}

export async function archiveClose(sessionId: number): Promise<void> {
  return invoke<void>("archive_close", { sessionId });
}

export async function appSetWindowTitle(title: string): Promise<void> {
  return invoke<void>("app_set_window_title", { title });
}

export async function vfsGetViewport(
  sessionId: number,
  dirNode: number,
  sortField: string,
  ascending: boolean,
  filter: string,
  offset: number,
  limit: number,
): Promise<ArrayBuffer> {
  return invoke<ArrayBuffer>("vfs_get_viewport", {
    sessionId,
    dirNode,
    sortField,
    ascending,
    filter: filter || null,
    offset,
    limit,
  });
}

export async function vfsGetFolderTree(sessionId: number): Promise<FolderTreeNode[]> {
  return invoke<FolderTreeNode[]>("vfs_get_folder_tree", { sessionId });
}

export async function vfsGetBreadcrumbs(
  sessionId: number,
  dirNode: number,
): Promise<BreadcrumbNode[]> {
  return invoke<BreadcrumbNode[]>("vfs_get_breadcrumbs", { sessionId, dirNode });
}

export async function vfsSetEncoding(
  sessionId: number,
  encodingLabel: string,
): Promise<EncodingPreviewItem[]> {
  return invoke<EncodingPreviewItem[]>("vfs_set_encoding", { sessionId, encodingLabel });
}

export async function taskEnqueueExtract(
  sessionId: number,
  nodeIds: number[],
  outputDir: string,
  smartExtract: string,
  overwrite: string,
  preserveMotw: boolean,
  trashSource: boolean,
): Promise<string> {
  return invoke<string>("task_enqueue_extract", {
    sessionId,
    nodeIds,
    outputDir,
    smartExtract,
    overwrite,
    preserveMotw,
    trashSource,
  });
}

export async function taskEnqueueCompress(
  inputs: string[],
  output: string,
  format: string,
  level: number,
  smartCompress: boolean,
  encrypt: boolean,
  encryptHeaders: boolean,
  respectGitignore: boolean,
  password?: string,
): Promise<string> {
  return invoke<string>("task_enqueue_compress", {
    inputs,
    output,
    format,
    level,
    smartCompress,
    encrypt,
    encryptHeaders,
    respectGitignore,
    password: password || null,
  });
}

export async function taskEnqueueTest(sessionId: number): Promise<string> {
  return invoke<string>("task_enqueue_test", { sessionId });
}

export async function taskEnqueueBatchConvert(
  archives: string[],
  targetFormat: string,
  outputDir: string,
  level: number,
  verifyAfter: boolean,
  trashOriginals: boolean,
  password?: string,
): Promise<string> {
  return invoke<string>("task_enqueue_batch_convert", {
    archives,
    targetFormat,
    outputDir,
    level,
    verifyAfter,
    trashOriginals,
    password: password || null,
  });
}

export async function taskControl(taskId: string, action: string): Promise<void> {
  return invoke<void>("task_control", { taskId, action });
}

export async function openQuickProgressWindow(): Promise<void> {
  return invoke<void>("open_quick_progress_window");
}

export async function subscribeQueueChannel(
  onUpdate: (tasks: TaskSnapshot[]) => void,
): Promise<void> {
  const ch = new Channel<ArrayBuffer>();
  ch.onmessage = (buf) => {
    try {
      onUpdate(decodeQueuePacket(buf));
    } catch {
      // Ignore trailing frame during teardown.
    }
  };
  await invoke<void>("subscribe_queue_channel", { channel: ch });
}

export async function cliSerializeCommand(
  mode: "compress" | "extract",
  payload: Record<string, unknown>,
  shell: "posix" | "powershell" | "cmd",
): Promise<string> {
  return invoke<string>("cli_serialize_command", { mode, payload, shell });
}

export async function startNativeDragOut(sessionId: number, nodeIds: number[]): Promise<void> {
  return invoke<void>("start_native_drag_out", { sessionId, nodeIds });
}

export async function searchInsideContents(
  sessionId: number,
  pattern: string,
): Promise<ContentSearchHit[]> {
  return invoke<ContentSearchHit[]>("search_inside_contents", { sessionId, pattern });
}

export async function previewInspectHeader(
  sessionId: number,
  nodeId: number,
): Promise<BinaryHeaderInfo> {
  return invoke<BinaryHeaderInfo>("preview_inspect_header", { sessionId, nodeId });
}

export async function previewHighlightCode(
  sessionId: number,
  nodeId: number,
  darkMode: boolean,
  maxBytes?: number,
): Promise<HighlightedCodeDto> {
  return invoke<HighlightedCodeDto>("preview_highlight_code", {
    sessionId,
    nodeId,
    darkMode,
    maxBytes: maxBytes ?? null,
  });
}

export async function previewInspectExif(
  sessionId: number,
  nodeId: number,
): Promise<ExifTagDto[]> {
  return invoke<ExifTagDto[]>("preview_inspect_exif", { sessionId, nodeId });
}

export async function checkExtractConflicts(
  sessionId: number,
  nodeIds: number[],
  outputDir: string,
  smartExtract?: string,
  stripComponents?: number,
): Promise<ConflictItemDto[]> {
  return invoke<ConflictItemDto[]>("check_extract_conflicts", {
    sessionId,
    nodeIds,
    outputDir,
    smartExtract: smartExtract ?? null,
    stripComponents: stripComponents ?? null,
  });
}

export async function schedulePostQueuePower(action: string, delaySecs = 30): Promise<void> {
  return invoke<void>("schedule_post_queue_power", { action, delaySecs });
}

export async function cancelPostQueuePower(): Promise<void> {
  return invoke<void>("cancel_post_queue_power");
}

export async function archiveDiff(pathA: string, pathB: string): Promise<DiffReport> {
  return invoke<DiffReport>("archive_diff", { pathA, pathB });
}

export async function vaultListProfiles(): Promise<PasswordProfile[]> {
  return invoke<PasswordProfile[]>("vault_list_profiles");
}

export async function vaultSaveProfile(label: string, hint: string, secret: string): Promise<void> {
  return invoke<void>("vault_save_profile", { label, hint: hint || null, secret });
}

export async function vaultDeleteProfile(id: string): Promise<void> {
  return invoke<void>("vault_delete_profile", { id });
}

export async function liveEditOpen(sessionId: number, nodeId: number): Promise<string> {
  return invoke<string>("live_edit_open", { sessionId, nodeId });
}

export async function liveEditCommit(sessionId: number, nodeId: number): Promise<SessionMeta> {
  return invoke<SessionMeta>("live_edit_commit", { sessionId, nodeId });
}

export async function takePendingOpenPaths(): Promise<string[]> {
  return invoke<string[]>("take_pending_open_paths");
}

export async function pickArchiveFileDialog(): Promise<string | null> {
  return invoke<string | null>("pick_archive_file_dialog");
}

export async function pickDirectoryDialog(): Promise<string | null> {
  return invoke<string | null>("pick_directory_dialog");
}

export async function pickInputPathsDialog(archivesOnly: boolean): Promise<string[]> {
  return invoke<string[]>("pick_input_paths_dialog", { archivesOnly });
}

export async function settingsGet(): Promise<AppSettingsDto> {
  return invoke<AppSettingsDto>("settings_get");
}

export async function settingsSave(settings: AppSettingsDto): Promise<AppSettingsDto> {
  return invoke<AppSettingsDto>("settings_save", { settings });
}

export async function settingsGetDiagnostics(): Promise<SystemDiagnosticsDto> {
  return invoke<SystemDiagnosticsDto>("settings_get_diagnostics");
}

export async function settingsClearCache(): Promise<number> {
  return invoke<number>("settings_clear_cache");
}

export async function appCheckUpdate(): Promise<UpdateStatusDto> {
  return invoke<UpdateStatusDto>("app_check_update");
}

export async function appInstallUpdate(): Promise<string> {
  return invoke<string>("app_install_update");
}

export async function appOpenUrl(url: string): Promise<void> {
  return invoke<void>("app_open_url", { url });
}

export async function osRegisterFileAssociations(): Promise<number> {
  return invoke<number>("os_register_file_associations");
}

export async function osInstallContextMenu(): Promise<number> {
  return invoke<number>("os_install_context_menu");
}
