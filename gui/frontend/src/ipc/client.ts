import { Channel, invoke } from "@tauri-apps/api/core";
import { decodeQueuePacket } from "./binaryQueue";
import { isTauri } from "./formatters";
import type {
  AppSettingsDto,
  BinaryHeaderInfo,
  BreadcrumbNode,
  ConflictItemDto,
  ContentSearchHit,
  DiffReport,
  ExifTagDto,
  FolderTreeNode,
  HighlightedCodeDto,
  PasswordProfile,
  PendingShellActionDto,
  SessionMeta,
  SystemDiagnosticsDto,
  TaskSnapshot,
  UpdateStatusDto,
} from "./types";

export * from "./types";
export { isTauri };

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

export function archiveOpen(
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

export function archiveClose(sessionId: number): Promise<void> {
  return invoke<void>("archive_close", { sessionId });
}

export function appSetWindowTitle(title: string): Promise<void> {
  return invoke<void>("app_set_window_title", { title });
}

export function vfsGetViewport(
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

export function vfsGetFolderTree(sessionId: number): Promise<FolderTreeNode[]> {
  return invoke<FolderTreeNode[]>("vfs_get_folder_tree", { sessionId });
}

export function vfsGetBreadcrumbs(
  sessionId: number,
  dirNode: number,
): Promise<BreadcrumbNode[]> {
  return invoke<BreadcrumbNode[]>("vfs_get_breadcrumbs", { sessionId, dirNode });
}

export function vfsSetEncoding(
  sessionId: number,
  encodingLabel: string,
): Promise<void> {
  return invoke<void>("vfs_set_encoding", { sessionId, encodingLabel });
}

export function taskEnqueueExtract(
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

export function taskEnqueueCompress(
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

export function taskEnqueueTest(sessionId: number): Promise<string> {
  return invoke<string>("task_enqueue_test", { sessionId });
}

export function taskEnqueueBatchConvert(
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

export function taskControl(taskId: string, action: string): Promise<void> {
  return invoke<void>("task_control", { taskId, action });
}

export function openQuickProgressWindow(): Promise<void> {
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

export function cliSerializeCommand(
  mode: "compress" | "extract",
  payload: Record<string, unknown>,
  shell: "posix" | "powershell" | "cmd",
): Promise<string> {
  return invoke<string>("cli_serialize_command", { mode, payload, shell });
}

export function startNativeDragOut(sessionId: number, nodeIds: number[]): Promise<void> {
  return invoke<void>("start_native_drag_out", { sessionId, nodeIds });
}

export function searchInsideContents(
  sessionId: number,
  pattern: string,
): Promise<ContentSearchHit[]> {
  return invoke<ContentSearchHit[]>("search_inside_contents", { sessionId, pattern });
}

export function previewInspectHeader(
  sessionId: number,
  nodeId: number,
): Promise<BinaryHeaderInfo> {
  return invoke<BinaryHeaderInfo>("preview_inspect_header", { sessionId, nodeId });
}

export function previewHighlightCode(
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

export function previewInspectExif(
  sessionId: number,
  nodeId: number,
): Promise<ExifTagDto[]> {
  return invoke<ExifTagDto[]>("preview_inspect_exif", { sessionId, nodeId });
}

export function checkExtractConflicts(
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

export function schedulePostQueuePower(action: string, delaySecs = 30): Promise<void> {
  return invoke<void>("schedule_post_queue_power", { action, delaySecs });
}

export function cancelPostQueuePower(): Promise<void> {
  return invoke<void>("cancel_post_queue_power");
}

export function archiveDiff(pathA: string, pathB: string): Promise<DiffReport> {
  return invoke<DiffReport>("archive_diff", { pathA, pathB });
}

export function vaultListProfiles(): Promise<PasswordProfile[]> {
  return invoke<PasswordProfile[]>("vault_list_profiles");
}

export function vaultSaveProfile(
  label: string,
  hint: string,
  secret: string,
  keyfilePath?: string | null,
): Promise<void> {
  return invoke<void>("vault_save_profile", {
    label,
    hint: hint || null,
    secret,
    keyfilePath: keyfilePath || null,
  });
}

export function vaultDeleteProfile(id: string): Promise<void> {
  return invoke<void>("vault_delete_profile", { id });
}

export function liveEditOpen(sessionId: number, nodeId: number): Promise<string> {
  return invoke<string>("live_edit_open", { sessionId, nodeId });
}

export function liveEditCommit(sessionId: number, nodeId: number): Promise<SessionMeta> {
  return invoke<SessionMeta>("live_edit_commit", { sessionId, nodeId });
}

export function takePendingOpenPaths(): Promise<string[]> {
  return invoke<string[]>("take_pending_open_paths");
}

export function takePendingShellAction(): Promise<PendingShellActionDto | null> {
  return invoke<PendingShellActionDto | null>("take_pending_shell_action").catch(() => null);
}

export function pickArchiveFileDialog(): Promise<string | null> {
  return invoke<string | null>("pick_archive_file_dialog");
}

export function pickDirectoryDialog(): Promise<string | null> {
  return invoke<string | null>("pick_directory_dialog");
}

export function pickInputPathsDialog(archivesOnly: boolean): Promise<string[]> {
  return invoke<string[]>("pick_input_paths_dialog", { archivesOnly });
}

export function settingsGet(): Promise<AppSettingsDto> {
  return invoke<AppSettingsDto>("settings_get");
}

export function settingsSave(settings: AppSettingsDto): Promise<AppSettingsDto> {
  return invoke<AppSettingsDto>("settings_save", { settings });
}

export function settingsGetDiagnostics(): Promise<SystemDiagnosticsDto> {
  return invoke<SystemDiagnosticsDto>("settings_get_diagnostics");
}

export function settingsClearCache(): Promise<number> {
  return invoke<number>("settings_clear_cache");
}

export function appCheckUpdate(): Promise<UpdateStatusDto> {
  return invoke<UpdateStatusDto>("app_check_update");
}

export function appInstallUpdate(): Promise<string> {
  return invoke<string>("app_install_update");
}

export function appOpenUrl(url: string): Promise<void> {
  return invoke<void>("app_open_url", { url });
}

export function osRegisterFileAssociations(): Promise<number> {
  return invoke<number>("os_register_file_associations");
}

export function osInstallContextMenu(): Promise<number> {
  return invoke<number>("os_install_context_menu");
}
