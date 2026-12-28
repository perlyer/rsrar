import { TauriEvent, listen } from "@tauri-apps/api/event";
import { Show, createEffect, createMemo, createSignal, onCleanup, onMount } from "solid-js";
import { FLAG_DIR, type ViewportRow, decodeViewportPacket } from "../../ipc/binaryViewport";
import { applyThemeMode, basename, defaultExtractDirFor, getUiScale } from "../../ipc/formatters";
import { ARCHIVE_DROP_RE } from "../../ipc/previewHelper";
import {
  type AppSettingsDto,
  type BreadcrumbNode,
  type ConflictItemDto,
  DEFAULT_APP_SETTINGS,
  type FolderTreeNode,
  type PendingShellActionDto,
  type SessionMeta,
  type TaskSnapshot,
  type ThemeMode,
  type UpdateStatusDto,
  appCheckUpdate,
  appInstallUpdate,
  appOpenUrl,
  appSetWindowTitle,
  archiveClose,
  archiveOpen,
  checkExtractConflicts,
  isTauri,
  liveEditCommit,
  liveEditOpen,
  pickArchiveFileDialog,
  settingsGet,
  settingsSave,
  startNativeDragOut,
  subscribeQueueChannel,
  takePendingOpenPaths,
  takePendingShellAction,
  taskEnqueueExtract,
  taskEnqueueTest,
  vaultSaveProfile,
  vfsGetBreadcrumbs,
  vfsGetFolderTree,
  vfsGetViewport,
  vfsSetEncoding,
} from "../../ipc/client";
import { applyLanguageMode, tr } from "../../stores/i18n";
import { Button } from "../../ui/primitives";
import { ArchiveDiffDialog } from "../dialogs/ArchiveDiffDialog";
import { BatchConvertDialog } from "../dialogs/BatchConvertDialog";
import { CommandPaletteDialog } from "../dialogs/CommandPaletteDialog";
import { ConflictDialog } from "../dialogs/ConflictDialog";
import { ContentSearchDialog } from "../dialogs/ContentSearchDialog";
import { CreateArchiveDialog } from "../dialogs/CreateArchiveDialog";
import { ExtractDialog } from "../dialogs/ExtractDialog";
import { PasswordPromptDialog } from "../dialogs/PasswordPromptDialog";
import { PasswordVaultDialog } from "../dialogs/PasswordVaultDialog";
import { RemoteOpenDialog } from "../dialogs/RemoteOpenDialog";
import { SettingsDialog } from "../dialogs/SettingsDialog";
import { QueueDrawer } from "../queue/QueueDrawer";
import { QuickLookModal } from "../quicklook/QuickLookModal";
import { ActionToolbar } from "./ActionToolbar";
import { FolderTreeSidebar } from "./FolderTreeSidebar";
import { InspectorPanel } from "./InspectorPanel";
import { NavigationBar } from "./NavigationBar";
import { StatusBar } from "./StatusBar";
import { TitlebarTabs } from "./TitlebarTabs";
import { VirtualTable } from "./VirtualTable";
import { WelcomeDropzone } from "./WelcomeDropzone";

interface TabState {
  id: string;
  session: SessionMeta | null;
  dirNode: number;
  history: number[];
  historyPos: number;
  rows: ViewportRow[];
  totalRows: number;
  totalUncompressedBytes: bigint;
  startRow: number;
  scrollTop: number;
  sortField: string;
  sortAsc: boolean;
  filterText: string;
  selectedIds: number[];
  selectedRowSnapshot: ViewportRow | null;
  tree: FolderTreeNode[];
  breadcrumbs: BreadcrumbNode[];
}

function makeTab(): TabState {
  return {
    id: `tab-${Math.random().toString(36).slice(2, 9)}`,
    session: null,
    dirNode: 0,
    history: [0],
    historyPos: 0,
    rows: [],
    totalRows: 0,
    totalUncompressedBytes: 0n,
    startRow: 0,
    scrollTop: 0,
    sortField: "name",
    sortAsc: true,
    filterText: "",
    selectedIds: [],
    selectedRowSnapshot: null,
    tree: [],
    breadcrumbs: [],
  };
}

const RECENT_KEY = "rsrar.recentArchives";
const THEME_KEY = "rsrar.theme";
const SCALE_KEY = "rsrar.uiScale";
const UI_SCALE_STEPS = [90, 100, 110, 125, 140] as const;

function loadRecent(): string[] {
  try {
    const raw = localStorage.getItem(RECENT_KEY);
    const parsed = raw ? JSON.parse(raw) : [];
    return Array.isArray(parsed) ? parsed.filter((x) => typeof x === "string") : [];
  } catch {
    return [];
  }
}

function rowHeightForDensity(density: AppSettingsDto["rowDensity"]): number {
  if (density === "compact") return 27;
  if (density === "comfortable") return 37;
  return 31;
}

function applyUiScale(scale: number) {
  const clamped = Math.max(80, Math.min(160, Math.round(scale || 100)));
  const factor = clamped / 100;
  const rootStyle = document.documentElement.style as unknown as { zoom?: string };
  rootStyle.zoom = clamped === 100 ? "" : String(factor);
  document.documentElement.style.setProperty("--ui-scale", String(factor));
}

function applyVisualSettings(s: AppSettingsDto) {
  applyLanguageMode(s.language);
  applyThemeMode(s.theme);
  applyUiScale(s.uiScale);
  document.documentElement.style.setProperty("--row-height", `${rowHeightForDensity(s.rowDensity)}px`);
}

function resolveDefaultExtractDir(source: string, cfg: AppSettingsDto): string {
  if (cfg.defaultExtractDirMode === "custom" && cfg.customExtractDir.trim()) {
    return cfg.customExtractDir.trim();
  }
  return defaultExtractDirFor(source);
}

export function ExplorerShell() {
  const initialTab = makeTab();
  const [tabs, setTabs] = createSignal<TabState[]>([initialTab]);
  const [activeTabId, setActiveTabId] = createSignal(initialTab.id);
  const initialWide = typeof window === "undefined" || window.innerWidth >= 980;
  const initialMed = typeof window === "undefined" || window.innerWidth >= 820;
  const [showTree, setShowTree] = createSignal(initialWide);
  const [showInspector, setShowInspector] = createSignal(initialMed);
  const [showQueue, setShowQueue] = createSignal(false);
  const [powerAction, setPowerAction] = createSignal("none");
  const [editingPath, setEditingPath] = createSignal(false);
  const [tasks, setTasks] = createSignal<TaskSnapshot[]>([]);
  const [recentPaths, setRecentPaths] = createSignal<string[]>(loadRecent());
  const [modal, setModal] = createSignal<string | null>(null);
  const [quickLookRow, setQuickLookRow] = createSignal<ViewportRow | null>(null);
  const [banner, setBanner] = createSignal<{ tone: "info" | "ok" | "error"; text: string } | null>(null);
  const [pendingLiveEdit, setPendingLiveEdit] = createSignal<{
    sessionId: number;
    nodeId: number;
    archivePath: string;
  } | null>(null);
  const [pendingUpdate, setPendingUpdate] = createSignal<UpdateStatusDto | null>(null);
  const [installingUpdate, setInstallingUpdate] = createSignal(false);
  const [quickExtractConflicts, setQuickExtractConflicts] = createSignal<{
    sessionId: number;
    nodeIds: number[];
    dest: string;
    smartExtract: string;
    preserveMotw: boolean;
    conflicts: ConflictItemDto[];
  } | null>(null);
  const [pwPrompt, setPwPrompt] = createSignal<{ source: string; tabId: string; invalid: boolean } | null>(null);
  const [createSeedPaths, setCreateSeedPaths] = createSignal<string[]>([]);
  const [createInitialFormat, setCreateInitialFormat] = createSignal<string | null>(null);
  const [externalDragOver, setExternalDragOver] = createSignal(false);
  const [settings, setSettings] = createSignal<AppSettingsDto>(DEFAULT_APP_SETTINGS);

  let filterInputEl: HTMLInputElement | undefined;
  let addressInputEl: HTMLInputElement | undefined;
  const filterTimers = new Map<string, number>();
  const clearFilterTimer = (tid: string) => {
    const t = filterTimers.get(tid);
    if (t !== undefined) {
      window.clearTimeout(t);
      filterTimers.delete(tid);
    }
  };
  const viewSeqByTab = new Map<string, number>();
  const nextViewSeq = (tid: string) => {
    const seq = (viewSeqByTab.get(tid) ?? 0) + 1;
    viewSeqByTab.set(tid, seq);
    return seq;
  };
  const isLatestView = (tid: string, seq: number) => viewSeqByTab.get(tid) === seq;

  const activeTab = createMemo(() => tabs().find((t) => t.id === activeTabId()) ?? tabs()[0]);
  const activeTree = createMemo(() => activeTab().tree);
  const activeDirNode = createMemo(() => activeTab().dirNode);
  const selectedSet = createMemo(() => new Set(activeTab().selectedIds));
  const selectedRow = createMemo(() => {
    const tab = activeTab();
    const id = tab.selectedIds[0];
    if (id === undefined) return null;
    if (tab.selectedRowSnapshot && tab.selectedRowSnapshot.nodeId === id) {
      return tab.selectedRowSnapshot;
    }
    return tab.rows.find((r) => r.nodeId === id) ?? null;
  });
  const fileRows = createMemo(() => activeTab().rows.filter((r) => (r.flags & FLAG_DIR) === 0));

  createEffect(() => {
    const src = activeTab().session?.source ?? "";
    const title = src ? `${basename(src)} — rsrar` : "rsrar";
    document.title = title;
    if (isTauri()) {
      void appSetWindowTitle(title).catch(() => {});
    }
  });

  const patchTab = (tabId: string, updater: (t: TabState) => TabState) => {
    setTabs((prev) => prev.map((t) => (t.id === tabId ? updater(t) : t)));
  };

  const pushRecent = (path: string) => {
    const next = [path, ...recentPaths().filter((p) => p !== path)].slice(0, 8);
    setRecentPaths(next);
    try {
      localStorage.setItem(RECENT_KEY, JSON.stringify(next));
    } catch {
      // Ignore storage quota issues.
    }
  };

  const updateSettings = (next: AppSettingsDto) => {
    setSettings(next);
    applyVisualSettings(next);
    try {
      localStorage.setItem(THEME_KEY, next.theme);
      localStorage.setItem(SCALE_KEY, String(next.uiScale));
    } catch {
      // Ignore storage quota issues.
    }
  };

  const stepUiScale = (dir: -1 | 0 | 1) => {
    const cur = settings().uiScale || 100;
    let nextScale = 100;
    if (dir !== 0) {
      const idx = UI_SCALE_STEPS.findIndex((s) => s >= cur);
      const baseIdx = idx === -1 ? UI_SCALE_STEPS.length - 1 : idx;
      const targetIdx = Math.max(0, Math.min(UI_SCALE_STEPS.length - 1, baseIdx + dir));
      nextScale = UI_SCALE_STEPS[targetIdx]!;
    }
    const next = { ...settings(), uiScale: nextScale };
    updateSettings(next);
    if (isTauri()) void settingsSave(next).catch(() => {});
  };

  const loadViewport = async (tabId: string, offset = 0, limit = 120) => {
    const tab = tabs().find((t) => t.id === tabId);
    if (!tab?.session || !isTauri()) return;
    const seq = nextViewSeq(tabId);
    try {
      const buf = await vfsGetViewport(
        tab.session.sessionId,
        tab.dirNode,
        tab.sortField,
        tab.sortAsc,
        tab.filterText,
        offset,
        limit,
      );
      if (!isLatestView(tabId, seq)) return;
      const packet = decodeViewportPacket(buf);
      patchTab(tabId, (t) => ({
        ...t,
        totalRows: packet.totalFilteredRows,
        totalUncompressedBytes: packet.totalUncompressedBytes,
        startRow: offset,
        rows: packet.rows,
      }));
    } catch (e) {
      if (isLatestView(tabId, seq)) setBanner({ tone: "error", text: String(e) });
    }
  };

  const openArchiveSource = async (
    source: string,
    targetTabId?: string,
    password?: string,
    saveToVault?: boolean,
  ): Promise<boolean> => {
    const trimmed = source.trim();
    if (!trimmed || !isTauri()) return false;
    const tid = targetTabId ?? activeTab().id;
    const prevSessionId = tabs().find((t) => t.id === tid)?.session?.sessionId;
    const seq = nextViewSeq(tid);
    try {
      setBanner(null);
      const meta = await archiveOpen(trimmed, undefined, password);
      if (!isLatestView(tid, seq)) {
        void archiveClose(meta.sessionId);
        return false;
      }
      if (saveToVault && password) {
        const label = basename(trimmed) || "archive";
        void vaultSaveProfile(label, tr("Auto-saved", "Автосохранение"), password).catch(() => {});
      }
      if (prevSessionId !== undefined && prevSessionId !== meta.sessionId) {
        void archiveClose(prevSessionId);
      }
      const [tree, crumbs] = await Promise.all([
        vfsGetFolderTree(meta.sessionId),
        vfsGetBreadcrumbs(meta.sessionId, 0),
      ]);
      if (!isLatestView(tid, seq)) {
        void archiveClose(meta.sessionId);
        return false;
      }
      setPwPrompt(null);
      patchTab(tid, (t) => ({
        ...t,
        session: meta,
        dirNode: 0,
        history: [0],
        historyPos: 0,
        scrollTop: 0,
        selectedIds: [],
        selectedRowSnapshot: null,
        filterText: "",
        tree,
        breadcrumbs: crumbs,
      }));
      pushRecent(trimmed);
      await loadViewport(tid, 0, 120);
      return true;
    } catch (e) {
      if (!isLatestView(tid, seq)) return false;
      const msg = String(e);
      if (msg.includes("PASSWORD_REQUIRED:")) {
        setPwPrompt({ source: trimmed, tabId: tid, invalid: false });
        return false;
      }
      if (msg.includes("PASSWORD_INVALID:")) {
        setPwPrompt({ source: trimmed, tabId: tid, invalid: true });
        return false;
      }
      setBanner({ tone: "error", text: msg });
      return false;
    }
  };

  const openArchivePaths = async (paths: string[]): Promise<boolean> => {
    const clean = Array.from(new Set(paths.map((p) => p.trim()).filter(Boolean)));
    if (clean.length === 0 || !isTauri()) return false;
    let openedAny = false;
    for (let i = 0; i < clean.length; i++) {
      const p = clean[i]!;
      const existing = tabs().find((t) => t.session?.source === p);
      if (existing) {
        if (existing.id !== activeTabId()) setQuickLookRow(null);
        setActiveTabId(existing.id);
        openedAny = true;
        continue;
      }
      const cur = activeTab();
      let tid: string;
      if (i === 0 && !cur.session) {
        tid = cur.id;
      } else {
        const fresh = makeTab();
        setTabs((prev) => [...prev, fresh]);
        setActiveTabId(fresh.id);
        setQuickLookRow(null);
        tid = fresh.id;
      }
      const ok = await openArchiveSource(p, tid);
      if (ok) openedAny = true;
    }
    return openedAny;
  };

  const handleShellAction = async (action: PendingShellActionDto) => {
    const clean = Array.from(new Set(action.paths.map((p) => p.trim()).filter(Boolean)));
    if (action.kind === "quick-compress") {
      setCreateSeedPaths(clean);
      setCreateInitialFormat(action.format);
      setModal("create");
    } else if (action.kind === "extract-dialog" && clean.length > 0) {
      const ok = await openArchivePaths([clean[0]!]);
      if (ok && activeTab().session) setModal("extract");
    }
  };

  const loadDirView = (
    tab: TabState,
    dirNode: number,
    nextHist: number[],
    nextHistPos: number,
    selectIds: number[],
    filterText: string,
  ) => {
    if (!tab.session || !isTauri()) return;
    const tid = tab.id;
    const sid = tab.session.sessionId;
    const seq = nextViewSeq(tid);
    void Promise.all([
      vfsGetBreadcrumbs(sid, dirNode),
      vfsGetViewport(sid, dirNode, tab.sortField, tab.sortAsc, filterText, 0, 120),
    ])
      .then(([crumbs, buf]) => {
        if (!isLatestView(tid, seq)) return;
        const packet = decodeViewportPacket(buf);
        const snap =
          selectIds[0] !== undefined
            ? packet.rows.find((r) => r.nodeId === selectIds[0]) ?? null
            : null;
        patchTab(tid, (t) => ({
          ...t,
          dirNode,
          history: nextHist,
          historyPos: nextHistPos,
          filterText,
          selectedIds: selectIds,
          selectedRowSnapshot: snap,
          breadcrumbs: crumbs,
          totalRows: packet.totalFilteredRows,
          totalUncompressedBytes: packet.totalUncompressedBytes,
          startRow: 0,
          scrollTop: 0,
          rows: packet.rows,
        }));
      })
      .catch((e) => {
        if (isLatestView(tid, seq)) setBanner({ tone: "error", text: String(e) });
      });
  };

  const navigateDir = (
    dirNode: number,
    pushHistory = true,
    selectIds: number[] = [],
    clearFilter = false,
  ) => {
    const tab = activeTab();
    if (!tab.session || !isTauri()) return;
    if (clearFilter) clearFilterTimer(tab.id);
    const filterText = clearFilter ? "" : tab.filterText;
    const nextHist = pushHistory
      ? [...tab.history.slice(0, tab.historyPos + 1), dirNode]
      : tab.history;
    const nextHistPos = pushHistory ? nextHist.length - 1 : tab.historyPos;
    loadDirView(tab, dirNode, nextHist, nextHistPos, selectIds, filterText);
  };

  const goHistory = (delta: -1 | 1) => {
    const tab = activeTab();
    const nextPos = tab.historyPos + delta;
    if (nextPos < 0 || nextPos >= tab.history.length || !tab.session || !isTauri()) return;
    loadDirView(tab, tab.history[nextPos]!, tab.history, nextPos, [], tab.filterText);
  };

  const goUp = () => {
    const crumbs = activeTab().breadcrumbs;
    if (crumbs.length >= 2) {
      navigateDir(crumbs[crumbs.length - 2].node_id);
    } else if (activeTab().dirNode !== 0) {
      navigateDir(0);
    }
  };

  const newTab = () => {
    const next = makeTab();
    setQuickLookRow(null);
    setTabs((prev) => [...prev, next]);
    setActiveTabId(next.id);
  };

  const closeTab = (id: string) => {
    const target = tabs().find((t) => t.id === id);
    if (target?.session && isTauri()) {
      void archiveClose(target.session.sessionId);
    }
    clearFilterTimer(id);
    viewSeqByTab.delete(id);
    if (activeTabId() === id) setQuickLookRow(null);
    const remaining = tabs().filter((t) => t.id !== id);
    if (remaining.length === 0) {
      const fresh = makeTab();
      setTabs([fresh]);
      setActiveTabId(fresh.id);
      return;
    }
    setTabs(remaining);
    if (activeTabId() === id) {
      setActiveTabId(remaining[remaining.length - 1].id);
    }
  };

  const handleSort = (field: string) => {
    const tab = activeTab();
    const nextAsc = tab.sortField === field ? !tab.sortAsc : true;
    patchTab(tab.id, (t) => ({ ...t, sortField: field, sortAsc: nextAsc }));
    void loadViewport(tab.id, 0, 120);
  };

  const handleOpenRow = (row: ViewportRow) => {
    if ((row.flags & FLAG_DIR) !== 0) navigateDir(row.nodeId);
    else setQuickLookRow(row);
  };

  const handleEncodingChange = async (label: string) => {
    const tab = activeTab();
    if (!tab.session || !isTauri()) return;
    const tid = tab.id;
    const sid = tab.session.sessionId;
    const seq = nextViewSeq(tid);
    try {
      await vfsSetEncoding(sid, label);
      if (!isLatestView(tid, seq)) return;
      const cur = tabs().find((t) => t.id === tid);
      if (!cur || cur.session?.sessionId !== sid) return;
      const [tree, crumbs, buf] = await Promise.all([
        vfsGetFolderTree(sid),
        vfsGetBreadcrumbs(sid, cur.dirNode),
        vfsGetViewport(sid, cur.dirNode, cur.sortField, cur.sortAsc, cur.filterText, cur.startRow, 120),
      ]);
      if (!isLatestView(tid, seq)) return;
      const packet = decodeViewportPacket(buf);
      patchTab(tid, (t) => {
        if (!t.session || t.session.sessionId !== sid) return t;
        const selId = t.selectedIds[0];
        const snap =
          selId !== undefined
            ? packet.rows.find((r) => r.nodeId === selId) ?? t.selectedRowSnapshot
            : null;
        return {
          ...t,
          tree,
          breadcrumbs: crumbs,
          rows: packet.rows,
          totalRows: packet.totalFilteredRows,
          totalUncompressedBytes: packet.totalUncompressedBytes,
          selectedRowSnapshot: snap,
          session: { ...t.session, activeEncoding: label },
        };
      });
    } catch (e) {
      if (isLatestView(tid, seq)) setBanner({ tone: "error", text: String(e) });
    }
  };

  const enqueueQuickExtract = async (
    sessionId: number,
    nodeIds: number[],
    dest: string,
    smartExtract: string,
    overwrite: string,
    preserveMotw: boolean,
  ) => {
    try {
      await taskEnqueueExtract(sessionId, nodeIds, dest, smartExtract, overwrite, preserveMotw, false);
      setShowQueue(true);
      setBanner({
        tone: "ok",
        text: tr(`Extraction started to ${dest}`, `Извлечение запущено в ${dest}`),
      });
    } catch (e) {
      setBanner({ tone: "error", text: String(e) });
    }
  };

  const handleExtractHere = async () => {
    const tab = activeTab();
    if (!tab.session || !isTauri()) return;
    const cfg = settings();
    const dest = resolveDefaultExtractDir(tab.session.source, cfg);
    if (cfg.defaultOverwrite === "prompt") {
      try {
        const found = await checkExtractConflicts(
          tab.session.sessionId,
          tab.selectedIds,
          dest,
          cfg.defaultSmartExtract,
        );
        if (found.length > 0) {
          setQuickExtractConflicts({
            sessionId: tab.session.sessionId,
            nodeIds: [...tab.selectedIds],
            dest,
            smartExtract: cfg.defaultSmartExtract,
            preserveMotw: cfg.preserveMotw,
            conflicts: found,
          });
          return;
        }
      } catch (e) {
        setBanner({ tone: "error", text: String(e) });
        return;
      }
      await enqueueQuickExtract(
        tab.session.sessionId,
        tab.selectedIds,
        dest,
        cfg.defaultSmartExtract,
        "always",
        cfg.preserveMotw,
      );
      return;
    }
    await enqueueQuickExtract(
      tab.session.sessionId,
      tab.selectedIds,
      dest,
      cfg.defaultSmartExtract,
      cfg.defaultOverwrite,
      cfg.preserveMotw,
    );
  };

  const handleTestArchive = async () => {
    const tab = activeTab();
    if (!tab.session || !isTauri()) return;
    try {
      await taskEnqueueTest(tab.session.sessionId);
      setShowQueue(true);
    } catch (e) {
      setBanner({ tone: "error", text: String(e) });
    }
  };

  const handleLiveEdit = async () => {
    const tab = activeTab();
    const id = tab.selectedIds[0];
    if (!tab.session || id === undefined || !isTauri()) return;
    try {
      const tmp = await liveEditOpen(tab.session.sessionId, id);
      setBanner({
        tone: "info",
        text: tr(`Opened for live edit: ${tmp}`, `Открыто для правки: ${tmp}`),
      });
    } catch (e) {
      setBanner({ tone: "error", text: String(e) });
    }
  };

  const handleLiveEditCommit = async () => {
    const pending = pendingLiveEdit();
    if (!pending || !isTauri()) return;
    try {
      const updated = await liveEditCommit(pending.sessionId, pending.nodeId);
      const tab = tabs().find((t) => t.session?.sessionId === pending.sessionId);
      if (tab) {
        patchTab(tab.id, (t) => ({ ...t, session: updated }));
        await loadViewport(tab.id, tab.startRow, 120);
      }
      setPendingLiveEdit(null);
      setBanner({ tone: "ok", text: tr("Changes saved to archive", "Изменения сохранены в архив") });
    } catch (e) {
      setBanner({ tone: "error", text: String(e) });
    }
  };

  const handlePickArchive = async () => {
    if (!isTauri()) return;
    try {
      const picked = await pickArchiveFileDialog();
      if (picked) await openArchiveSource(picked);
    } catch (e) {
      setBanner({ tone: "error", text: String(e) });
    }
  };

  const toggleTree = () => {
    const next = !showTree();
    setShowTree(next);
    if (next && window.innerWidth / getUiScale() < 760) setShowInspector(false);
  };

  const toggleInspector = () => {
    const next = !showInspector();
    setShowInspector(next);
    if (next && window.innerWidth / getUiScale() < 760) setShowTree(false);
  };

  const dispatchAction = (id: string) => {
    if (id === "open") void handlePickArchive();
    else if (id === "test") void handleTestArchive();
    else if (id === "extract-here") void handleExtractHere();
    else setModal(id);
  };

  const onKeyDown = (e: KeyboardEvent) => {
    const mod = e.metaKey || e.ctrlKey;
    const key = e.key.toLowerCase();
    const isZoom = mod && (e.key === "=" || e.key === "+" || e.key === "-" || e.key === "0");
    if (modal() || quickLookRow() || pwPrompt() || quickExtractConflicts()) {
      if (isZoom) {
        e.preventDefault();
        stepUiScale(e.key === "0" ? 0 : e.key === "-" ? -1 : 1);
      }
      return;
    }
    if (mod && key === "o") {
      e.preventDefault();
      void handlePickArchive();
    } else if (mod && key === "t") {
      e.preventDefault();
      newTab();
    } else if (mod && key === "w") {
      e.preventDefault();
      closeTab(activeTabId());
    } else if (mod && key === "k") {
      e.preventDefault();
      setModal("palette");
    } else if (mod && key === "u") {
      e.preventDefault();
      setModal("remote");
    } else if (mod && key === "n") {
      e.preventDefault();
      setCreateSeedPaths([]);
      setCreateInitialFormat(null);
      setModal("create");
    } else if (mod && key === "e") {
      if (activeTab().session) {
        e.preventDefault();
        setModal("extract");
      }
    } else if (mod && key === "b") {
      e.preventDefault();
      toggleTree();
    } else if (mod && key === "i") {
      e.preventDefault();
      toggleInspector();
    } else if (mod && key === "j") {
      e.preventDefault();
      setShowQueue(!showQueue());
    } else if (mod && (e.key === "=" || e.key === "+")) {
      e.preventDefault();
      stepUiScale(1);
    } else if (mod && e.key === "-") {
      e.preventDefault();
      stepUiScale(-1);
    } else if (mod && e.key === "0") {
      e.preventDefault();
      stepUiScale(0);
    } else if (mod && key === ",") {
      e.preventDefault();
      setModal("settings");
    } else if (mod && key === "l") {
      e.preventDefault();
      setEditingPath(true);
      queueMicrotask(() => addressInputEl?.focus());
    } else if (mod && e.shiftKey && key === "f") {
      e.preventDefault();
      if (activeTab().session) setModal("search-content");
    } else if (mod && key === "f") {
      e.preventDefault();
      filterInputEl?.focus();
    } else if (e.key === "F4" && activeTab().session) {
      e.preventDefault();
      void handleLiveEdit();
    } else if (e.key === "Escape" && !editingPath()) {
      const tab = activeTab();
      if (tab.filterText) {
        clearFilterTimer(tab.id);
        patchTab(tab.id, (t) => ({ ...t, filterText: "" }));
        void loadViewport(tab.id, 0, 120);
      } else if (tab.selectedIds.length > 0) {
        patchTab(tab.id, (t) => ({ ...t, selectedIds: [], selectedRowSnapshot: null }));
      }
    }
  };

  onMount(() => {
    const isMacTauri = isTauri() && /mac/i.test(navigator.platform || navigator.userAgent);
    if (isMacTauri) {
      document.documentElement.classList.add("is-macos-tauri");
      onCleanup(() => document.documentElement.classList.remove("is-macos-tauri"));
    }
    try {
      const savedTheme = localStorage.getItem(THEME_KEY) as ThemeMode | null;
      const savedScale = Number(localStorage.getItem(SCALE_KEY));
      if (savedTheme === "dark" || savedTheme === "light" || savedTheme === "system") {
        setSettings((prev) => ({ ...prev, theme: savedTheme }));
        applyThemeMode(savedTheme);
      }
      if (Number.isFinite(savedScale) && savedScale >= 80 && savedScale <= 160) {
        setSettings((prev) => ({ ...prev, uiScale: savedScale }));
        applyUiScale(savedScale);
      }
    } catch {
      // Ignore storage errors.
    }
    const mq = window.matchMedia?.("(prefers-color-scheme: light)");
    const onScheme = () => {
      if (settings().theme === "system") applyThemeMode("system");
    };
    mq?.addEventListener?.("change", onScheme);
    onCleanup(() => mq?.removeEventListener?.("change", onScheme));
    applyThemeMode(settings().theme);
    applyUiScale(settings().uiScale);
    window.addEventListener("keydown", onKeyDown);
    if (isTauri()) {
      let disposed = false;
      const cleanups: Array<() => void> = [];
      const trackListen = (promise: Promise<() => void>) => {
        void promise.then((fn) => {
          if (disposed) fn();
          else cleanups.push(fn);
        });
      };
      onCleanup(() => {
        disposed = true;
        cleanups.forEach((fn) => fn());
      });
      void settingsGet()
        .then((loaded) => {
          if (disposed) return;
          const merged = { ...DEFAULT_APP_SETTINGS, ...loaded };
          setSettings(merged);
          applyVisualSettings(merged);
          setShowTree(merged.showTreeByDefault && window.innerWidth >= 980);
          setShowInspector(merged.showInspectorByDefault && window.innerWidth >= 820);
          if (merged.autoUpdate) {
            void appCheckUpdate()
              .then((u) => {
                if (!disposed && u.status === "available") {
                  setPendingUpdate(u);
                }
              })
              .catch(() => {});
          }
        })
        .catch(() => {});
      void subscribeQueueChannel((list) => setTasks(list));
      trackListen(
        listen<{ session_id: number; node_id: number; archive_path: string }>(
          "rsrar://live-edit-changed",
          (ev) => {
            setPendingLiveEdit({
              sessionId: ev.payload.session_id,
              nodeId: ev.payload.node_id,
              archivePath: ev.payload.archive_path,
            });
          },
        ),
      );
      trackListen(
        listen<string>("rsrar://tray-action", (ev) => {
          if (ev.payload === "create" || ev.payload === "convert") setModal(ev.payload);
        }),
      );
      trackListen(
        listen<string[]>("rsrar://open-paths", (ev) => {
          if (ev.payload?.length) void openArchivePaths(ev.payload);
        }),
      );
      trackListen(
        listen<PendingShellActionDto>("rsrar://shell-action", (ev) => {
          if (ev.payload) void handleShellAction(ev.payload);
        }),
      );
      void takePendingOpenPaths()
        .then((pending) => {
          if (disposed || pending.length === 0) return;
          void openArchivePaths(pending);
        })
        .catch(() => {});
      void takePendingShellAction()
        .then((action) => {
          if (disposed || !action) return;
          void handleShellAction(action);
        })
        .catch(() => {});
      const onEnterOver = () => setExternalDragOver(true);
      trackListen(listen(TauriEvent.DRAG_ENTER, onEnterOver));
      trackListen(listen(TauriEvent.DRAG_OVER, onEnterOver));
      trackListen(listen(TauriEvent.DRAG_LEAVE, () => setExternalDragOver(false)));
      trackListen(
        listen<{ paths: string[] }>(TauriEvent.DRAG_DROP, (ev) => {
          setExternalDragOver(false);
          const dropped = ev.payload.paths ?? [];
          if (dropped.length === 1 && ARCHIVE_DROP_RE.test(dropped[0])) {
            void openArchiveSource(dropped[0]);
          } else if (dropped.length > 0) {
            setCreateSeedPaths(dropped);
            setCreateInitialFormat(null);
            setModal("create");
          }
        }),
      );
    }
    onCleanup(() => {
      for (const t of filterTimers.values()) window.clearTimeout(t);
      filterTimers.clear();
      window.removeEventListener("keydown", onKeyDown);
    });
  });

  const activeTaskCount = () =>
    tasks().filter((t) => t.status !== "completed" && t.status !== "failed" && t.status !== "cancelled").length;
  const archiveName = () => {
    const src = activeTab().session?.source ?? "";
    return src ? basename(src) : "";
  };

  return (
    <div class="app-shell">
      <TitlebarTabs
        tabs={tabs()}
        activeTabId={activeTab().id}
        activeTaskCount={activeTaskCount()}
        onSelectTab={(id) => {
          if (id !== activeTabId()) setQuickLookRow(null);
          setActiveTabId(id);
        }}
        onCloseTab={closeTab}
        onNewTab={newTab}
        onOpenPalette={() => setModal("palette")}
      />

      <ActionToolbar
        hasSession={!!activeTab().session}
        hasSelection={activeTab().selectedIds.length > 0}
        showTree={showTree()}
        showInspector={showInspector()}
        showQueue={showQueue()}
        activeTaskCount={activeTaskCount()}
        onExtractHere={() => void handleExtractHere()}
        onExtractDialog={() => setModal("extract")}
        onCreate={() => {
          setCreateSeedPaths([]);
          setCreateInitialFormat(null);
          setModal("create");
        }}
        onPreview={() => {
          const row = selectedRow();
          if (row) setQuickLookRow(row);
        }}
        onTest={() => void handleTestArchive()}
        onLiveEdit={() => void handleLiveEdit()}
        onSearchContent={() => setModal("search-content")}
        onToolAction={dispatchAction}
        onToggleTree={toggleTree}
        onToggleInspector={toggleInspector}
        onToggleQueue={() => setShowQueue(!showQueue())}
      />

      <NavigationBar
        hasSession={!!activeTab().session}
        source={activeTab().session?.source ?? ""}
        breadcrumbs={activeTab().breadcrumbs}
        canGoBack={activeTab().historyPos > 0}
        canGoForward={activeTab().historyPos < activeTab().history.length - 1}
        canGoUp={activeTab().dirNode !== 0}
        filterText={activeTab().filterText}
        editingPath={editingPath()}
        onSetEditingPath={setEditingPath}
        onBack={() => goHistory(-1)}
        onForward={() => goHistory(1)}
        onUp={goUp}
        onNavigateDir={(nid) => navigateDir(nid)}
        onOpenPath={(p) => void openArchiveSource(p)}
        onFilterChange={(text) => {
          const tid = activeTab().id;
          patchTab(tid, (t) => ({ ...t, filterText: text }));
          clearFilterTimer(tid);
          if (!text) {
            void loadViewport(tid, 0, 120);
          } else {
            const handle = window.setTimeout(() => {
              filterTimers.delete(tid);
              void loadViewport(tid, 0, 120);
            }, 120);
            filterTimers.set(tid, handle);
          }
        }}
        filterInputRef={(el) => (filterInputEl = el)}
        addressInputRef={(el) => (addressInputEl = el)}
      />

      <Show when={pendingLiveEdit()}>
        {(le) => (
          <div class="banner" role="status" aria-live="polite">
            <span>{tr(`File modified: ${le().archivePath}`, `Файл изменён: ${le().archivePath}`)}</span>
            <div style={{ display: "flex", gap: "6px" }}>
              <Button variant="primary" size="sm" onClick={() => void handleLiveEditCommit()}>
                {tr("Commit to archive", "Обновить в архиве")}
              </Button>
              <Button size="sm" variant="ghost" onClick={() => setPendingLiveEdit(null)}>
                {tr("Dismiss", "Скрыть")}
              </Button>
            </div>
          </div>
        )}
      </Show>

      <Show when={pendingUpdate()}>
        {(upd) => (
          <div class="banner" role="status" aria-live="polite">
            <span>{upd().message}</span>
            <div style={{ display: "flex", gap: "6px" }}>
              <Button
                variant="primary"
                size="sm"
                disabled={installingUpdate()}
                onClick={() => {
                  if (upd().canInstall) {
                    if (installingUpdate()) return;
                    setInstallingUpdate(true);
                    void appInstallUpdate()
                      .then((ver) => {
                        setPendingUpdate(null);
                        setBanner({
                          tone: "ok",
                          text: tr(
                            `Update v${ver} installed. Restart rsrar.`,
                            `Обновление v${ver} установлено. Перезапустите rsrar.`,
                          ),
                        });
                      })
                      .catch((err) => setBanner({ tone: "error", text: String(err) }))
                      .finally(() => setInstallingUpdate(false));
                  } else if (upd().downloadUrl) {
                    void appOpenUrl(upd().downloadUrl!);
                  } else {
                    setModal("settings");
                  }
                }}
              >
                {installingUpdate()
                  ? tr("Installing…", "Установка…")
                  : upd().canInstall
                    ? tr(`Install v${upd().latestVersion}`, `Установить v${upd().latestVersion}`)
                    : tr("Open release", "Открыть релиз")}
              </Button>
              <Button size="sm" variant="ghost" onClick={() => setPendingUpdate(null)}>
                {tr("Dismiss", "Скрыть")}
              </Button>
            </div>
          </div>
        )}
      </Show>

      <Show when={banner()}>
        {(b) => (
          <div
            class={`banner ${b().tone === "error" ? "banner--error" : b().tone === "ok" ? "banner--ok" : ""}`}
            role={b().tone === "error" ? "alert" : "status"}
            aria-live={b().tone === "error" ? "assertive" : "polite"}
          >
            <span>{b().text}</span>
            <div style={{ display: "flex", gap: "6px" }}>
              <Button size="sm" variant="ghost" onClick={() => setBanner(null)}>
                {tr("Dismiss", "Скрыть")}
              </Button>
            </div>
          </div>
        )}
      </Show>

      <div class="main-split">
        <Show
          when={activeTab().session}
          fallback={
            <WelcomeDropzone
              recentPaths={recentPaths()}
              externalDragOver={externalDragOver()}
              onPickArchive={() => void handlePickArchive()}
              onCreate={() => {
                setCreateSeedPaths([]);
                setCreateInitialFormat(null);
                setModal("create");
              }}
              onRemote={() => setModal("remote")}
              onOpenPath={(p) => void openArchiveSource(p)}
            />
          }
        >
          {(sess) => (
            <>
              <Show when={showTree()}>
                <FolderTreeSidebar
                  sessionId={sess().sessionId}
                  nodes={activeTree()}
                  activeDir={activeDirNode()}
                  archiveName={archiveName()}
                  onSelectDir={(nid) => navigateDir(nid)}
                />
              </Show>

              <VirtualTable
                tabId={activeTab().id}
                dirNode={activeDirNode()}
                initialScrollTop={activeTab().scrollTop}
                rows={activeTab().rows}
                totalRows={activeTab().totalRows}
                startRow={activeTab().startRow}
                rowHeight={rowHeightForDensity(settings().rowDensity)}
                selectedIds={selectedSet()}
                showParentRow={activeTab().dirNode !== 0}
                sortField={activeTab().sortField}
                sortAsc={activeTab().sortAsc}
                filterText={activeTab().filterText}
                onResetFilter={() => {
                  const tid = activeTab().id;
                  clearFilterTimer(tid);
                  patchTab(tid, (t) => ({ ...t, filterText: "" }));
                  void loadViewport(tid, 0, 120);
                }}
                onSort={handleSort}
                onRangeChange={(off, lim) => void loadViewport(activeTab().id, off, lim)}
                onScrollTopChange={(st) => patchTab(activeTab().id, (t) => ({ ...t, scrollTop: st }))}
                onSelect={(ids) =>
                  patchTab(activeTab().id, (t) => {
                    const first = ids[0];
                    const snap =
                      first === undefined
                        ? null
                        : t.selectedRowSnapshot?.nodeId === first
                          ? t.selectedRowSnapshot
                          : t.rows.find((r) => r.nodeId === first) ?? null;
                    return { ...t, selectedIds: ids, selectedRowSnapshot: snap };
                  })
                }
                onOpenRow={handleOpenRow}
                onGoUp={goUp}
                onQuickLook={(row) => setQuickLookRow(row)}
                onExtractSelection={() => setModal("extract")}
                onLiveEditSelection={() => void handleLiveEdit()}
                onDragOut={(ids) => {
                  if (isTauri()) void startNativeDragOut(sess().sessionId, ids);
                }}
              />

              <Show when={showInspector()}>
                <InspectorPanel
                  session={sess()}
                  dirNode={activeDirNode()}
                  isTopSlice={activeTab().startRow === 0}
                  selectedRow={selectedRow()}
                  currentRows={activeTab().rows}
                  selectedCount={activeTab().selectedIds.length}
                  autoPreviewReadme={settings().autoPreviewReadme}
                  onEncodingChange={(lbl) => void handleEncodingChange(lbl)}
                  onPreview={(row) => setQuickLookRow(row)}
                  onExtractSelected={() => setModal("extract")}
                  onNavigateDir={(nid) => navigateDir(nid)}
                />
              </Show>
            </>
          )}
        </Show>
      </div>

      <Show when={showQueue()}>
        <QueueDrawer
          tasks={tasks()}
          powerAction={powerAction()}
          onPowerActionChange={setPowerAction}
          onClose={() => setShowQueue(false)}
        />
      </Show>

      <StatusBar
        session={activeTab().session}
        selectedCount={activeTab().selectedIds.length}
        filteredCount={activeTab().totalRows}
        totalUncompressedBytes={activeTab().totalUncompressedBytes}
        onEncodingChange={(lbl) => void handleEncodingChange(lbl)}
      />

      <Show when={modal() === "create"}>
        <CreateArchiveDialog
          settings={settings()}
          initialInputs={createSeedPaths()}
          initialFormat={createInitialFormat()}
          onClose={() => {
            setCreateSeedPaths([]);
            setCreateInitialFormat(null);
            setModal(null);
          }}
          onStarted={() => setShowQueue(true)}
        />
      </Show>
      <Show when={modal() === "extract" && activeTab().session}>
        {(s) => (
          <ExtractDialog
            sessionId={s().sessionId}
            archiveSource={s().source}
            selectedNodeIds={activeTab().selectedIds}
            settings={settings()}
            onClose={() => setModal(null)}
            onStarted={() => setShowQueue(true)}
          />
        )}
      </Show>
      <Show when={modal() === "palette"}>
        <CommandPaletteDialog
          hasSession={!!activeTab().session}
          onClose={() => setModal(null)}
          onAction={dispatchAction}
        />
      </Show>
      <Show when={modal() === "remote"}>
        <RemoteOpenDialog onClose={() => setModal(null)} onOpenUrl={(u) => void openArchiveSource(u)} />
      </Show>
      <Show when={modal() === "convert"}>
        <BatchConvertDialog onClose={() => setModal(null)} onStarted={() => setShowQueue(true)} />
      </Show>
      <Show when={modal() === "diff"}>
        <ArchiveDiffDialog onClose={() => setModal(null)} />
      </Show>
      <Show when={modal() === "search-content" && activeTab().session}>
        {(s) => (
          <ContentSearchDialog
            sessionId={s().sessionId}
            onSelectHit={(hit) => {
              navigateDir(hit.parent_dir_node, true, [hit.node_id], true);
            }}
            onClose={() => setModal(null)}
          />
        )}
      </Show>
      <Show when={modal() === "vault"}>
        <PasswordVaultDialog onClose={() => setModal(null)} />
      </Show>
      <Show when={modal() === "settings"}>
        <SettingsDialog
          settings={settings()}
          onUpdateSettings={updateSettings}
          onClearRecent={() => {
            setRecentPaths([]);
            try {
              localStorage.removeItem(RECENT_KEY);
            } catch {
              // Ignore storage errors.
            }
          }}
          onClose={() => setModal(null)}
        />
      </Show>
      <Show when={quickLookRow() && activeTab().session}>
        {(s) => {
          const curIdx = () => fileRows().findIndex((r) => r.nodeId === quickLookRow()!.nodeId);
          return (
            <QuickLookModal
              sessionId={s().sessionId}
              row={quickLookRow()!}
              onPrev={
                curIdx() > 0
                  ? () => setQuickLookRow(fileRows()[curIdx() - 1]!)
                  : undefined
              }
              onNext={
                curIdx() >= 0 && curIdx() < fileRows().length - 1
                  ? () => setQuickLookRow(fileRows()[curIdx() + 1]!)
                  : undefined
              }
              onClose={() => setQuickLookRow(null)}
            />
          );
        }}
      </Show>
      <Show when={quickExtractConflicts()}>
        {(pending) => (
          <ConflictDialog
            conflicts={pending().conflicts}
            onResolve={(policy) => {
              const p = pending();
              setQuickExtractConflicts(null);
              void enqueueQuickExtract(
                p.sessionId,
                p.nodeIds,
                p.dest,
                p.smartExtract,
                policy,
                p.preserveMotw,
              );
            }}
            onCancel={() => setQuickExtractConflicts(null)}
          />
        )}
      </Show>
      <Show when={pwPrompt()}>
        {(prompt) => (
          <PasswordPromptDialog
            source={prompt().source}
            invalidAttempt={prompt().invalid}
            onClose={() => setPwPrompt(null)}
            onSubmit={(pw, saveToVault) => {
              void openArchiveSource(prompt().source, prompt().tabId, pw, saveToVault);
            }}
          />
        )}
      </Show>
    </div>
  );
}
