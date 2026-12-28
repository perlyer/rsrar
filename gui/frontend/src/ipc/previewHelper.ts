// Shared extension sets, preview media regexes, and preview buffer classifier.
import { formatHexDump, parseCsv } from "../features/quicklook/HexAndCsvView";
import { previewHighlightCode } from "./client";
import {
  ARCHIVE_EXTS,
  AUDIO_EXTS,
  CODE_EXTS,
  EXEC_EXTS,
  IMAGE_EXTS,
  SHEET_EXTS,
  VIDEO_EXTS,
} from "./formatters";
export {
  ARCHIVE_EXTS,
  AUDIO_EXTS,
  CODE_EXTS,
  EXEC_EXTS,
  IMAGE_EXTS,
  SHEET_EXTS,
  VIDEO_EXTS,
};

const extRe = (set: Set<string>, extra = "") =>
  new RegExp(`\\.(${Array.from(set).join("|")}${extra})$`, "i");

export const ARCHIVE_DROP_RE = extRe(ARCHIVE_EXTS, "|\\d{3}");
export const IMAGE_EXT_RE = /\.(png|jpe?g|webp|gif|svg|bmp|ico|avif)$/i;
export const AUDIO_EXT_RE = /\.(mp3|wav|flac|ogg|m4a|aac)$/i;
export const VIDEO_EXT_RE = /\.(mp4|webm|mov)$/i;
export const CODE_EXT_RE = extRe(CODE_EXTS);
export const MARKDOWN_EXT_RE = /\.(md|markdown)$/i;
export const CSV_EXT_RE = /\.(csv|tsv)$/i;

export interface ClassifiedPreview {
  mode: "hex" | "markdown" | "json" | "csv" | "code" | "text";
  text: string;
  hexText?: string;
  jsonData?: unknown;
  csvRows?: string[][];
  codeHtml?: string;
  codeLang?: string;
}

const utf8Decoder = new TextDecoder("utf-8");

export async function classifyPreviewBuffer(
  buf: Uint8Array,
  lowerName: string,
  opts: {
    sessionId: number;
    nodeId: number;
    darkMode: boolean;
    maxHighlightBytes?: number;
    hexSliceBytes?: number;
  },
): Promise<ClassifiedPreview> {
  const text = utf8Decoder.decode(buf);
  if (buf.includes(0)) {
    return {
      mode: "hex",
      text,
      hexText: formatHexDump(buf.slice(0, opts.hexSliceBytes ?? 2048)),
    };
  }
  if (MARKDOWN_EXT_RE.test(lowerName)) {
    return { mode: "markdown", text };
  }
  if (lowerName.endsWith(".json")) {
    try {
      return { mode: "json", text, jsonData: JSON.parse(text) };
    } catch {
      return { mode: "text", text };
    }
  }
  if (CSV_EXT_RE.test(lowerName)) {
    return {
      mode: "csv",
      text,
      csvRows: parseCsv(text, lowerName.endsWith(".tsv") ? "\t" : ","),
    };
  }
  if (CODE_EXT_RE.test(lowerName)) {
    try {
      const hl = await previewHighlightCode(
        opts.sessionId,
        opts.nodeId,
        opts.darkMode,
        opts.maxHighlightBytes,
      );
      return { mode: "code", text, codeHtml: hl.html, codeLang: hl.language };
    } catch {
      return { mode: "text", text };
    }
  }
  return { mode: "text", text };
}
