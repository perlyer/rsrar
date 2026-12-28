import { For, Show, createEffect, createMemo, createSignal, on, onCleanup, untrack } from "solid-js";
import {
  FLAG_DIR,
  type ViewportRow,
  decodeViewportPacket,
} from "../../ipc/binaryViewport";
import {
  AUDIO_EXT_RE as AUDIO_RE,
  IMAGE_EXT_RE as IMAGE_RE,
  VIDEO_EXT_RE as VIDEO_RE,
  classifyPreviewBuffer,
} from "../../ipc/previewHelper";
import {
  type BinaryHeaderInfo,
  type ExifTagDto,
  type SessionMeta,
  isTauri,
  previewInspectExif,
  previewInspectHeader,
  previewProtocolUrl,
  vfsGetViewport,
} from "../../ipc/client";
import { formatBytes } from "../../ipc/formatters";
import { tr } from "../../stores/i18n";
import { SystemFileIcon } from "../../ui/SystemFileIcon";
import { MaximizeIcon } from "../../ui/icons";
import { Badge, Button, IconButton } from "../../ui/primitives";
import { CsvTableView } from "../quicklook/HexAndCsvView";
import { JsonTreeView } from "../quicklook/JsonTreeView";
import { SafeMarkdown } from "../quicklook/SafeMarkdown";

export interface InspectorPreviewPaneProps {
  session: SessionMeta;
  dirNode: number;
  isTopSlice: boolean;
  selectedRow: ViewportRow | null;
  currentRows: ViewportRow[];
  autoPreviewReadme?: boolean;
  onOpenFullPreview: (row: ViewportRow) => void;
  onNavigateDir: (nodeId: number) => void;
}

type InlineMode =
  | "idle"
  | "loading"
  | "folder"
  | "too-large"
  | "image"
  | "audio"
  | "video"
  | "code"
  | "markdown"
  | "json"
  | "csv"
  | "text"
  | "hex"
  | "error";

const README_RE = /^readme(\.|$)/i;
const PREVIEW_RANGE_BYTES = 16_384;
const SOLID_AUTO_LIMIT = 8n * 1024n * 1024n;
const MEDIA_AUTO_LIMIT = 24n * 1024n * 1024n;

export function InspectorPreviewPane(props: InspectorPreviewPaneProps) {
  const [mode, setMode] = createSignal<InlineMode>("idle");
  const [content, setContent] = createSignal("");
  const [codeHtml, setCodeHtml] = createSignal<string | null>(null);
  const [codeLang, setCodeLang] = createSignal("");
  const [jsonData, setJsonData] = createSignal<unknown>(undefined);
  const [csvRows, setCsvRows] = createSignal<string[][]>([]);
  const [exifTags, setExifTags] = createSignal<ExifTagDto[]>([]);
  const [headerInfo, setHeaderInfo] = createSignal<BinaryHeaderInfo | null>(null);
  const [folderItems, setFolderItems] = createSignal<ViewportRow[]>([]);
  const [forceKey, setForceKey] = createSignal<string | null>(null);

  let reqSeq = 0;
  let debounceTimer: number | undefined;
  let activeAbort: AbortController | null = null;
  let overviewKey = "";

  onCleanup(() => {
    if (debounceTimer !== undefined) window.clearTimeout(debounceTimer);
    activeAbort?.abort();
  });

  let prevReadmeDirKey = "";
  const autoReadmeRow = createMemo<ViewportRow | null>((prev) => {
    const dk = `${props.session.sessionId}:${props.dirNode}`;
    const sameDir = dk === prevReadmeDirKey;
    prevReadmeDirKey = dk;
    if (props.selectedRow !== null || props.autoPreviewReadme === false) return null;
    const found = props.currentRows.find((r) => (r.flags & FLAG_DIR) === 0 && README_RE.test(r.name)) ?? null;
    if (sameDir && !props.isTopSlice && !found && prev) return prev;
    if (sameDir && prev && found && prev.nodeId === found.nodeId && prev.name === found.name && prev.uncompressedSize === found.uncompressedSize) {
      return prev;
    }
    return found;
  }, null);

  const targetFileRow = createMemo<ViewportRow | null>(() => {
    const sel = props.selectedRow;
    if (sel) return (sel.flags & FLAG_DIR) === 0 ? sel : null;
    return autoReadmeRow();
  });

  const isSelectedDir = createMemo(() => {
    const sel = props.selectedRow;
    return sel !== null && (sel.flags & FLAG_DIR) !== 0;
  });

  const overviewSig = () => {
    if (isSelectedDir() || targetFileRow() !== null) return null;
    const rows = props.currentRows;
    return `${props.session.sessionId}:${props.dirNode}:${props.isTopSlice ? `${rows.length}:${rows[0]?.nodeId ?? -1}` : "s"}`;
  };

  const previewUrl = (nodeId: number) => previewProtocolUrl(`/${props.session.sessionId}/${nodeId}`);

  createEffect(
    on(
      () => [
        props.session.sessionId,
        props.session.isSolid,
        props.dirNode,
        isSelectedDir(),
        props.selectedRow?.nodeId ?? null,
        targetFileRow()?.nodeId ?? null,
        targetFileRow()?.name ?? "",
        targetFileRow()?.uncompressedSize ?? 0n,
        forceKey(),
        overviewSig(),
      ] as const,
      ([sessionId, isSolid, _dirNode, selIsDir, selNodeId, fileNodeId, fileName, fileSize, forced]) => {
        if (debounceTimer !== undefined) window.clearTimeout(debounceTimer);
        activeAbort?.abort();
        const mySeq = ++reqSeq;

        setCodeHtml(null);
        setCodeLang("");
        setJsonData(undefined);
        setCsvRows([]);
        setExifTags([]);
        setHeaderInfo(null);
        setContent("");

        if (!isTauri()) {
          setMode("idle");
          return;
        }

        // Selected directory -> instant in-memory VFS listing
        if (selIsDir && selNodeId !== null) {
          overviewKey = "";
          setMode("folder");
          void vfsGetViewport(sessionId, selNodeId, "name", true, "", 0, 30)
            .then((buf) => {
              if (mySeq !== reqSeq) return;
              setFolderItems(decodeViewportPacket(buf).rows);
            })
            .catch(() => {
              if (mySeq !== reqSeq) return;
              setFolderItems([]);
            });
          return;
        }

        // Nothing selected and no README -> overview of current folder (keep top slice across scrolls)
        if (fileNodeId === null) {
          const dk = `${sessionId}:${_dirNode}`;
          if (untrack(() => props.isTopSlice) || overviewKey !== dk) {
            overviewKey = dk;
            setFolderItems(untrack(() => props.currentRows.slice(0, 25)));
          }
          setMode("folder");
          return;
        }
        overviewKey = "";

        const name = fileName.toLowerCase();
        const isMedia = IMAGE_RE.test(name) || AUDIO_RE.test(name) || VIDEO_RE.test(name);
        const overLimit =
          forced !== `${sessionId}:${fileNodeId}` &&
          ((isSolid && fileSize > SOLID_AUTO_LIMIT) ||
            (isMedia && fileSize > MEDIA_AUTO_LIMIT));
        if (overLimit) {
          setMode("too-large");
          return;
        }

        setMode("loading");
        debounceTimer = window.setTimeout(() => {
          if (mySeq !== reqSeq) return;

          if (IMAGE_RE.test(name)) {
            setMode("image");
            void previewInspectExif(sessionId, fileNodeId)
              .then((tags) => {
                if (mySeq === reqSeq) setExifTags(tags);
              })
              .catch(() => {});
            return;
          }
          if (AUDIO_RE.test(name)) {
            setMode("audio");
            return;
          }
          if (VIDEO_RE.test(name)) {
            setMode("video");
            return;
          }

          const controller = new AbortController();
          activeAbort = controller;
          const dark = document.documentElement.getAttribute("data-theme") !== "light";

          void fetch(previewUrl(fileNodeId), {
            headers: { Range: `bytes=0-${PREVIEW_RANGE_BYTES - 1}` },
            signal: controller.signal,
          })
            .then(async (res) => {
              if (mySeq !== reqSeq) return;
              if (!res.ok) {
                throw new Error((await res.text()) || `HTTP ${res.status}`);
              }
              const buf = new Uint8Array(await res.arrayBuffer());
              if (mySeq !== reqSeq) return;

              const resClassified = await classifyPreviewBuffer(buf, name, {
                sessionId,
                nodeId: fileNodeId,
                darkMode: dark,
                maxHighlightBytes: PREVIEW_RANGE_BYTES,
                hexSliceBytes: 1024,
              });
              if (mySeq !== reqSeq) return;

              if (resClassified.mode === "hex") {
                setContent(resClassified.hexText ?? "");
                setMode("hex");
                void previewInspectHeader(sessionId, fileNodeId)
                  .then((h) => {
                    if (mySeq === reqSeq) setHeaderInfo(h);
                  })
                  .catch(() => {});
                return;
              }

              setContent(resClassified.text);
              if (resClassified.mode === "json") setJsonData(resClassified.jsonData);
              if (resClassified.mode === "csv") setCsvRows(resClassified.csvRows ?? []);
              if (resClassified.mode === "code") {
                setCodeHtml(resClassified.codeHtml ?? null);
                setCodeLang(resClassified.codeLang ?? "");
              }
              setMode(resClassified.mode);
            })
            .catch((err) => {
              if (err?.name === "AbortError" || mySeq !== reqSeq) return;
              setContent(String(err));
              setMode("error");
            });
        }, 110);
      },
    ),
  );

  const heading = () => {
    if (isSelectedDir()) return tr("Folder Contents", "Содержимое папки");
    if (!props.selectedRow && autoReadmeRow()) return autoReadmeRow()!.name;
    if (!props.selectedRow) return tr("Folder Overview", "Обзор папки");
    return tr("Preview", "Предпросмотр");
  };

  const statusBadge = () => {
    if (mode() === "code" && codeLang()) return codeLang();
    const h = headerInfo();
    if (mode() === "hex" && h && h.kind !== "Data") return `${h.kind} · ${h.arch}`;
    if (mode() === "markdown") return "MD";
    if (mode() === "json") return "JSON";
    if (mode() === "csv") return "CSV";
    if (mode() === "hex") return "HEX";
    return null;
  };

  const isTruncated = () => {
    const f = targetFileRow();
    return f !== null && f.uncompressedSize > BigInt(PREVIEW_RANGE_BYTES);
  };

  return (
    <section class="insp-preview" aria-label={tr("Preview", "Предпросмотр")}>
      <div class="insp-preview-head">
        <span class="insp-preview-title">{heading()}</span>
        <div style={{ display: "inline-flex", "align-items": "center", gap: "4px", "flex-shrink": 0 }}>
          <Show when={statusBadge()}>{(b) => <Badge>{b()}</Badge>}</Show>
          <Show when={targetFileRow()}>
            {(row) => (
              <IconButton
                label={tr("Open Quick Look (Space)", "Открыть в большом окне (Space)")}
                size="sm"
                onClick={() => props.onOpenFullPreview(row())}
              >
                <MaximizeIcon size={12} />
              </IconButton>
            )}
          </Show>
        </div>
      </div>

      <Show when={mode() === "loading"}>
        <div class="insp-skeleton" aria-label={tr("Loading preview", "Загрузка предпросмотра")}>
          <div class="insp-skeleton-bar" style={{ width: "68%" }} />
          <div class="insp-skeleton-bar" style={{ width: "92%" }} />
          <div class="insp-skeleton-bar" style={{ width: "54%" }} />
        </div>
      </Show>

      <Show when={mode() === "too-large" && targetFileRow()}>
        {(row) => (
          <div class="insp-preview-placeholder">
            <span>{tr(`Large file (${formatBytes(row().uncompressedSize)})`, `Большой файл (${formatBytes(row().uncompressedSize)})`)}</span>
            <Button size="sm" onClick={() => setForceKey(`${props.session.sessionId}:${row().nodeId}`)}>
              {tr("Load Preview", "Показать превью")}
            </Button>
          </div>
        )}
      </Show>

      <Show when={mode() === "error"}>
        <div class="insp-preview-placeholder">{tr("Preview error:", "Ошибка превью:")} {content()}</div>
      </Show>

      <Show when={mode() === "folder"}>
        <div class="insp-preview-list">
          <Show
            when={folderItems().length > 0}
            fallback={<div class="insp-preview-placeholder">{tr("Folder is empty", "Папка пуста")}</div>}
          >
            <For each={folderItems()}>
              {(item) => {
                const isDir = () => (item.flags & FLAG_DIR) !== 0;
                return (
                  <button
                    type="button"
                    class="insp-preview-item"
                    onDblClick={() => {
                      if (isDir()) props.onNavigateDir(item.nodeId);
                      else props.onOpenFullPreview(item);
                    }}
                  >
                    <SystemFileIcon name={item.name} isDir={isDir()} size={14} />
                    <span class="insp-preview-item-name">{item.name}</span>
                    <span class="insp-preview-item-meta tabular">
                      {isDir() ? (item.childCount > 0 ? `${item.childCount}` : "") : formatBytes(item.uncompressedSize)}
                    </span>
                  </button>
                );
              }}
            </For>
          </Show>
        </div>
      </Show>

      <Show when={mode() === "image" && targetFileRow()}>
        {(row) => (
          <button
            type="button"
            class="insp-preview-stage"
            onClick={() => props.onOpenFullPreview(row())}
            title={tr("Expand", "Открыть крупно")}
            aria-label={tr(`Open full preview of ${row().name}`, `Открыть крупный просмотр ${row().name}`)}
          >
            <img
              src={previewUrl(row().nodeId)}
              alt={row().name}
              loading="lazy"
              decoding="async"
              draggable={false}
              class="insp-preview-img"
            />
            <Show when={exifTags().length > 0}>
              <div class="insp-preview-tags">
                <For each={exifTags().slice(0, 4)}>
                  {(t) => <Badge>{t.tag}: {t.value}</Badge>}
                </For>
              </div>
            </Show>
          </button>
        )}
      </Show>

      <Show when={mode() === "audio" && targetFileRow()}>
        {(row) => (
          <div class="insp-preview-stage" style={{ cursor: "default" }}>
            <audio controls preload="metadata" src={previewUrl(row().nodeId)} style={{ width: "100%" }} />
          </div>
        )}
      </Show>

      <Show when={mode() === "video" && targetFileRow()}>
        {(row) => (
          <div class="insp-preview-stage" style={{ cursor: "default" }}>
            <video
              controls
              preload="metadata"
              src={previewUrl(row().nodeId)}
              style={{ "max-width": "100%", "max-height": "100%", "border-radius": "4px" }}
            />
          </div>
        )}
      </Show>

      <Show when={mode() === "code" && codeHtml()}>
        <div class="insp-preview-body insp-preview-code insp-preview-reveal" innerHTML={codeHtml()!} />
      </Show>

      <Show when={mode() === "markdown"}>
        <div class="insp-preview-body md-view insp-preview-reveal">
          <SafeMarkdown text={content()} />
        </div>
      </Show>

      <Show when={mode() === "json"}>
        <JsonTreeView value={jsonData()} compact />
      </Show>

      <Show when={mode() === "csv"}>
        <div class="insp-preview-body insp-preview-reveal">
          <CsvTableView rows={csvRows()} />
        </div>
      </Show>

      <Show when={mode() === "text" || mode() === "hex"}>
        <pre class="insp-preview-body insp-preview-pre insp-preview-reveal">{content()}</pre>
      </Show>

      <Show when={isTruncated() && (mode() === "code" || mode() === "text" || mode() === "markdown" || mode() === "hex")}>
        <div class="insp-preview-foot">
          <span>{tr("First 16 KiB", "Первые 16 КиБ")}</span>
          <button type="button" class="insp-preview-link" onClick={() => targetFileRow() && props.onOpenFullPreview(targetFileRow()!)}>
            {tr("Expand", "Развернуть")}
          </button>
        </div>
      </Show>
    </section>
  );
}
