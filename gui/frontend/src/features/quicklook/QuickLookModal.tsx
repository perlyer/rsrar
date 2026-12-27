import { For, Show, createEffect, createMemo, createSignal, onCleanup, onMount } from "solid-js";
import type { ViewportRow } from "../../ipc/binaryViewport";
import {
  type BinaryHeaderInfo,
  type ExifTagDto,
  isTauri,
  previewHighlightCode,
  previewInspectExif,
  previewInspectHeader,
  previewProtocolUrl,
} from "../../ipc/client";
import {
  AUDIO_EXT_RE,
  CODE_EXT_RE,
  CSV_EXT_RE,
  IMAGE_EXT_RE,
  MARKDOWN_EXT_RE,
  VIDEO_EXT_RE,
} from "../../ipc/previewHelper";
import { tr } from "../../stores/i18n";
import { ArrowLeftIcon, ArrowRightIcon } from "../../ui/icons";
import { Badge, Button, Dialog, IconButton, SegmentedControl, type SegmentedOption } from "../../ui/primitives";
import { CsvTableView, formatHexDump, parseCsv } from "./HexAndCsvView";
import { JsonTreeView } from "./JsonTreeView";
import { SafeMarkdown } from "./SafeMarkdown";

export interface QuickLookModalProps {
  sessionId: number;
  row: ViewportRow;
  onPrev?: () => void;
  onNext?: () => void;
  onClose: () => void;
}

type PreviewMode = "code" | "markdown" | "json" | "csv" | "text" | "hex" | "image" | "audio" | "video";

export function QuickLookModal(props: QuickLookModalProps) {
  const [mode, setMode] = createSignal<PreviewMode>("text");
  const [content, setContent] = createSignal(tr("Loading preview…", "Загрузка превью…"));
  const [rawBytes, setRawBytes] = createSignal<Uint8Array | null>(null);
  const [codeHtml, setCodeHtml] = createSignal<string | null>(null);
  const [codeLang, setCodeLang] = createSignal("");
  const [jsonData, setJsonData] = createSignal<unknown>(undefined);
  const [csvRows, setCsvRows] = createSignal<string[][]>([]);
  const [exifTags, setExifTags] = createSignal<ExifTagDto[]>([]);
  const [zoom, setZoom] = createSignal(1);
  const [headerInfo, setHeaderInfo] = createSignal<BinaryHeaderInfo | null>(null);
  let reqSeq = 0;

  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
      if (e.key === "ArrowLeft" && props.onPrev) {
        e.preventDefault();
        props.onPrev();
      } else if (e.key === "ArrowRight" && props.onNext) {
        e.preventDefault();
        props.onNext();
      }
    };
    window.addEventListener("keydown", onKey);
    onCleanup(() => window.removeEventListener("keydown", onKey));
  });

  const hexDump = createMemo(() => {
    const buf = rawBytes();
    return buf ? formatHexDump(buf.slice(0, 2048)) : content();
  });

  const previewUrl = () => previewProtocolUrl(`/${props.sessionId}/${props.row.nodeId}`);

  createEffect(() => {
    const seq = ++reqSeq;
    const ac = new AbortController();
    onCleanup(() => ac.abort());

    const sid = props.sessionId;
    const nodeId = props.row.nodeId;
    const name = props.row.name.toLowerCase();
    const url = previewProtocolUrl(`/${sid}/${nodeId}`);
    setZoom(1);
    setRawBytes(null);
    setCodeHtml(null);
    setCodeLang("");
    setJsonData(undefined);
    setCsvRows([]);
    setExifTags([]);
    setHeaderInfo(null);

    if (IMAGE_EXT_RE.test(name)) {
      setMode("image");
      if (isTauri()) {
        void previewInspectExif(sid, nodeId)
          .then((tags) => {
            if (reqSeq === seq) setExifTags(tags);
          })
          .catch(() => {
            if (reqSeq === seq) setExifTags([]);
          });
      }
      return;
    }
    if (AUDIO_EXT_RE.test(name)) {
      setMode("audio");
      return;
    }
    if (VIDEO_EXT_RE.test(name)) {
      setMode("video");
      return;
    }
    if (!isTauri()) {
      setContent(tr("Preview is available inside the desktop app.", "Предпросмотр доступен внутри приложения."));
      setMode("text");
      return;
    }
    void previewInspectHeader(sid, nodeId)
      .then((info) => {
        if (reqSeq === seq) setHeaderInfo(info);
      })
      .catch(() => {
        if (reqSeq === seq) setHeaderInfo(null);
      });

    const dark = document.documentElement.getAttribute("data-theme") !== "light";
    void fetch(url, { headers: { Range: "bytes=0-65535" }, signal: ac.signal })
      .then(async (res) => {
        if (!res.ok) {
          throw new Error((await res.text()) || `HTTP ${res.status}`);
        }
        const buf = new Uint8Array(await res.arrayBuffer());
        if (reqSeq !== seq) return;
        setRawBytes(buf);
        const text = new TextDecoder("utf-8").decode(buf);
        setContent(text);
        if (buf.includes(0)) {
          setMode("hex");
          return;
        }
        if (MARKDOWN_EXT_RE.test(name)) {
          setMode("markdown");
        } else if (name.endsWith(".json")) {
          try {
            setJsonData(JSON.parse(text));
            setMode("json");
          } catch {
            setMode("text");
          }
        } else if (CSV_EXT_RE.test(name)) {
          setCsvRows(parseCsv(text, name.endsWith(".tsv") ? "\t" : ","));
          setMode("csv");
        } else if (CODE_EXT_RE.test(name)) {
          try {
            const hl = await previewHighlightCode(sid, nodeId, dark);
            if (reqSeq !== seq) return;
            setCodeHtml(hl.html);
            setCodeLang(hl.language);
            setMode("code");
          } catch {
            if (reqSeq === seq) setMode("text");
          }
        } else {
          setMode("text");
        }
      })
      .catch((e) => {
        if (reqSeq !== seq || (e instanceof DOMException && e.name === "AbortError")) return;
        setContent(`${tr("Preview error", "Ошибка предпросмотра")}: ${String(e)}`);
      });
  });

  const modeOptions = createMemo<SegmentedOption<PreviewMode>[]>(() => {
    const m = mode();
    if (m === "image" || m === "audio" || m === "video") return [];
    const list: SegmentedOption<PreviewMode>[] = [];
    if (codeHtml()) list.push({ value: "code", label: tr("Code", "Код") });
    if (MARKDOWN_EXT_RE.test(props.row.name)) {
      list.push({ value: "markdown", label: "Markdown" });
    }
    if (jsonData() !== undefined) list.push({ value: "json", label: "JSON" });
    if (csvRows().length > 0) list.push({ value: "csv", label: tr("Table", "Таблица") });
    list.push({ value: "text", label: tr("Text", "Текст") });
    list.push({ value: "hex", label: "Hex" });
    return list;
  });

  const showBinaryBadge = () => {
    const h = headerInfo();
    return h !== null && h.kind !== "Data";
  };

  return (
    <Dialog
      title={props.row.name}
      width="min(940px, 95vw)"
      onClose={() => props.onClose()}
      headerExtra={
        <>
          <Show when={props.onPrev || props.onNext}>
            <div style={{ display: "inline-flex", "align-items": "center", gap: "2px" }}>
              <IconButton
                label={tr("Previous file (←)", "Предыдущий файл (←)")}
                size="sm"
                disabled={!props.onPrev}
                onClick={() => props.onPrev?.()}
              >
                <ArrowLeftIcon size={13} />
              </IconButton>
              <IconButton
                label={tr("Next file (→)", "Следующий файл (→)")}
                size="sm"
                disabled={!props.onNext}
                onClick={() => props.onNext?.()}
              >
                <ArrowRightIcon size={13} />
              </IconButton>
            </div>
          </Show>
          <Show when={codeLang() && mode() === "code"}><Badge>{codeLang()}</Badge></Show>
          <Show when={showBinaryBadge()}>
            <Badge>{headerInfo()!.kind} · {headerInfo()!.arch}</Badge>
          </Show>
          <Show when={modeOptions().length > 0}>
            <SegmentedControl
              ariaLabel={tr("Preview mode", "Режим просмотра")}
              value={mode()}
              onChange={(m) => setMode(m)}
              options={modeOptions()}
            />
          </Show>
          <Show when={mode() === "image"}>
            <div style={{ display: "inline-flex", "align-items": "center", gap: "4px" }}>
              <Button size="sm" onClick={() => setZoom((z) => Math.max(0.25, z - 0.25))}>−</Button>
              <span class="tabular" style={{ "min-width": "42px", "text-align": "center", "font-size": "11.5px", color: "var(--text-secondary)" }}>
                {Math.round(zoom() * 100)}%
              </span>
              <Button size="sm" onClick={() => setZoom((z) => Math.min(4, z + 0.25))}>+</Button>
            </div>
          </Show>
        </>
      }
    >
      <div class="ql-viewport">
        <Show when={mode() === "image"}>
          <div style={{ display: "grid", "grid-template-columns": exifTags().length > 0 ? "1fr 220px" : "1fr", gap: "10px", height: "100%", "min-height": 0 }}>
            <div
              class="ql-stage"
              title={tr("Double-click to toggle 100% / 200% zoom", "Двойной клик для масштаба 100% / 200%")}
              onDblClick={() => setZoom((z) => (z > 1.05 ? 1 : 2))}
              onWheel={(e) => {
                if (e.ctrlKey || e.metaKey) {
                  e.preventDefault();
                  setZoom((z) => Math.max(0.25, Math.min(4, z + (e.deltaY < 0 ? 0.15 : -0.15))));
                }
              }}
            >
              <img
                src={previewUrl()}
                alt={props.row.name}
                style={{
                  "max-width": "96%",
                  "max-height": "96%",
                  "object-fit": "contain",
                  transform: `scale(${zoom()})`,
                  "transform-origin": "center center",
                  transition: "transform 130ms var(--ease-spring)",
                }}
              />
            </div>
            <Show when={exifTags().length > 0}>
              <div class="ql-scroll" style={{ padding: "10px" }}>
                <strong style={{ "font-size": "12px" }}>{tr("Metadata", "Метаданные")}</strong>
                <table class="exif-table" style={{ "margin-top": "6px" }}>
                  <tbody>
                    <For each={exifTags()}>
                      {(t) => <tr><td style={{ color: "var(--text-secondary)" }}>{t.tag}</td><td class="tabular">{t.value}</td></tr>}
                    </For>
                  </tbody>
                </table>
              </div>
            </Show>
          </div>
        </Show>

        <Show when={mode() === "audio"}>
          <div class="ql-stage">
            <audio controls src={previewUrl()} style={{ width: "min(520px, 90%)" }} />
          </div>
        </Show>

        <Show when={mode() === "video"}>
          <div class="ql-stage">
            <video controls src={previewUrl()} style={{ "max-width": "100%", "max-height": "100%" }} />
          </div>
        </Show>

        <Show when={mode() === "code" && codeHtml()}>
          <div class="ql-scroll syntect-wrap" innerHTML={codeHtml()!} />
        </Show>

        <Show when={mode() === "markdown"}>
          <div class="code-block md-view ql-scroll" style={{ "white-space": "normal" }}>
            <SafeMarkdown text={content()} />
          </div>
        </Show>

        <Show when={mode() === "json"}>
          <div class="ql-scroll">
            <JsonTreeView value={jsonData()} />
          </div>
        </Show>

        <Show when={mode() === "csv"}>
          <div class="ql-scroll">
            <CsvTableView rows={csvRows()} />
          </div>
        </Show>

        <Show when={mode() === "text"}>
          <pre class="code-block ql-scroll">{content()}</pre>
        </Show>

        <Show when={mode() === "hex"}>
          <pre class="code-block ql-scroll">{hexDump()}</pre>
        </Show>
      </div>
    </Dialog>
  );
}
