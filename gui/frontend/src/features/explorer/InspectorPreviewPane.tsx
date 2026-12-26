import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import {
  FLAG_DIR,
  FLAG_ENCRYPTED,
  type ViewportRow,
  decodeViewportPacket,
} from "../../ipc/binaryViewport";
import {
  type BinaryHeaderInfo,
  type ExifTagDto,
  type SessionMeta,
  isTauri,
  previewHighlightCode,
  previewInspectExif,
  previewInspectHeader,
  previewProtocolUrl,
  vfsGetViewport,
} from "../../ipc/client";
import { formatBytes } from "../../ipc/formatters";
import { tr } from "../../stores/i18n";
import { SystemFileIcon } from "../../ui/SystemFileIcon";
import { LockIcon, MaximizeIcon } from "../../ui/icons";
import { Badge, Button, IconButton } from "../../ui/primitives";
import { CsvTableView, formatHexDump, parseCsv } from "../quicklook/HexAndCsvView";
import { JsonTreeView } from "../quicklook/JsonTreeView";
import { CODE_EXT_RE as CODE_RE, IMAGE_EXT_RE as IMAGE_RE } from "../quicklook/QuickLookModal";
import { SafeMarkdown } from "../quicklook/SafeMarkdown";

export interface InspectorPreviewPaneProps {
  session: SessionMeta;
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
  | "encrypted"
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

const AUDIO_RE = /\.(mp3|wav|flac|ogg|m4a|aac)$/i;
const VIDEO_RE = /\.(mp4|webm|mov)$/i;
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
  const [forceNodeId, setForceNodeId] = createSignal<number | null>(null);

  let reqSeq = 0;
  let debounceTimer: number | undefined;
  let activeAbort: AbortController | null = null;

  onCleanup(() => {
    if (debounceTimer !== undefined) window.clearTimeout(debounceTimer);
    activeAbort?.abort();
  });

  const autoReadmeRow = createMemo<ViewportRow | null>(() => {
    if (props.selectedRow !== null || props.autoPreviewReadme === false) return null;
    return props.currentRows.find((r) => (r.flags & FLAG_DIR) === 0 && README_RE.test(r.name)) ?? null;
  });

  const targetFileRow = createMemo<ViewportRow | null>(() => {
    const sel = props.selectedRow;
    if (sel) return (sel.flags & FLAG_DIR) === 0 ? sel : null;
    return autoReadmeRow();
  });

  const isSelectedDir = createMemo(() => {
    const sel = props.selectedRow;
    return sel !== null && (sel.flags & FLAG_DIR) !== 0;
  });

  const previewUrl = (nodeId: number) => previewProtocolUrl(`/${props.session.sessionId}/${nodeId}`);

  createEffect(() => {
    const sessionId = props.session.sessionId;
    const isSolid = props.session.isSolid;
    const sel = props.selectedRow;
    const fileRow = targetFileRow();
    const forcedId = forceNodeId();
    const currentSnapshot = props.currentRows;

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
    if (sel !== null && (sel.flags & FLAG_DIR) !== 0) {
      setMode("folder");
      void vfsGetViewport(sessionId, sel.nodeId, "name", true, "", 0, 30)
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

    // Nothing selected and no README -> overview of current folder
    if (!fileRow) {
      setFolderItems(currentSnapshot.slice(0, 25));
      setMode("folder");
      return;
    }

    if ((fileRow.flags & FLAG_ENCRYPTED) !== 0) {
      setMode("encrypted");
      return;
    }

    const name = fileRow.name.toLowerCase();
    const isMedia = IMAGE_RE.test(name) || AUDIO_RE.test(name) || VIDEO_RE.test(name);
    const overLimit =
      forcedId !== fileRow.nodeId &&
      ((isSolid && fileRow.uncompressedSize > SOLID_AUTO_LIMIT) ||
        (isMedia && fileRow.uncompressedSize > MEDIA_AUTO_LIMIT));
    if (overLimit) {
      setMode("too-large");
      return;
    }

    setMode("loading");
    debounceTimer = window.setTimeout(() => {
      if (mySeq !== reqSeq) return;

      if (IMAGE_RE.test(name)) {
        setMode("image");
        void previewInspectExif(sessionId, fileRow.nodeId)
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

      void fetch(previewUrl(fileRow.nodeId), {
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

          if (buf.includes(0)) {
            setContent(formatHexDump(buf.slice(0, 1024)));
            setMode("hex");
            void previewInspectHeader(sessionId, fileRow.nodeId)
              .then((h) => {
                if (mySeq === reqSeq) setHeaderInfo(h);
              })
              .catch(() => {});
            return;
          }

          const text = new TextDecoder("utf-8").decode(buf);
          setContent(text);

          if (name.endsWith(".md") || name.endsWith(".markdown")) {
            setMode("markdown");
          } else if (name.endsWith(".json")) {
            try {
              setJsonData(JSON.parse(text));
              setMode("json");
            } catch {
              setMode("text");
            }
          } else if (name.endsWith(".csv") || name.endsWith(".tsv")) {
            setCsvRows(parseCsv(text, name.endsWith(".tsv") ? "\t" : ","));
            setMode("csv");
          } else if (CODE_RE.test(name)) {
            try {
              const hl = await previewHighlightCode(sessionId, fileRow.nodeId, dark, PREVIEW_RANGE_BYTES);
              if (mySeq !== reqSeq) return;
              setCodeHtml(hl.html);
              setCodeLang(hl.language);
              setMode("code");
            } catch {
              if (mySeq === reqSeq) setMode("text");
            }
          } else {
            setMode("text");
          }
        })
        .catch((err) => {
          if (err?.name === "AbortError" || mySeq !== reqSeq) return;
          setContent(String(err));
          setMode("error");
        });
    }, 110);
  });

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

      <Show when={mode() === "encrypted"}>
        <div class="insp-preview-placeholder">
          <LockIcon size={16} />
          <span>{tr("Encrypted file", "Зашифрованный файл")}</span>
        </div>
      </Show>

      <Show when={mode() === "too-large" && targetFileRow()}>
        {(row) => (
          <div class="insp-preview-placeholder">
            <span>{tr(`Large file (${formatBytes(row().uncompressedSize)})`, `Большой файл (${formatBytes(row().uncompressedSize)})`)}</span>
            <Button size="sm" onClick={() => setForceNodeId(row().nodeId)}>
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
          <div class="insp-preview-stage" onClick={() => props.onOpenFullPreview(row())} title={tr("Expand", "Открыть крупно")}>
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
          </div>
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
