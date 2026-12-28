import { describe, expect, it } from "vitest";
import {
  RSRQ_HEADER_LEN,
  RSRQ_MAGIC,
  RSRQ_TASK_FIXED_LEN,
  decodeQueuePacket,
} from "../ipc/binaryQueue";
import {
  MAX_SAFE_SCROLL_PX,
  RSRV_HEADER_LEN,
  RSRV_MAGIC,
  RSRV_ROW_FIXED_LEN,
  computeScrollMetrics,
  decodeViewportPacket,
  rowToScrollTop,
  scrollTopToRow,
} from "../ipc/binaryViewport";

function buildRsrqPacket(): ArrayBuffer {
  const enc = new TextEncoder();
  const id = enc.encode("t1");
  const label = enc.encode("Распаковка");
  const phase = enc.encode("extracting");
  const entry = enc.encode("a/b.txt");
  const total = RSRQ_HEADER_LEN + RSRQ_TASK_FIXED_LEN + id.length + label.length + phase.length + entry.length + 12;
  const buf = new ArrayBuffer(total);
  const v = new DataView(buf);
  const bytes = new Uint8Array(buf);
  v.setUint32(0, RSRQ_MAGIC, true);
  v.setUint16(4, 1, true);
  let pos = RSRQ_HEADER_LEN;
  v.setUint8(pos, 1); // running
  v.setUint8(pos + 1, 3); // high
  v.setUint8(pos + 2, 2); // 2 speed samples
  v.setUint8(pos + 3, 1); // 1 ratio sample
  v.setUint16(pos + 4, id.length, true);
  v.setUint16(pos + 6, label.length, true);
  v.setUint16(pos + 8, entry.length, true);
  v.setUint16(pos + 10, 0, true);
  v.setUint16(pos + 12, phase.length, true);
  v.setBigUint64(pos + 16, 500n, true);
  v.setBigUint64(pos + 24, 1000n, true);
  v.setBigUint64(pos + 32, 250n, true);
  v.setBigUint64(pos + 40, 2n, true);
  v.setBigUint64(pos + 48, 2048n, true);
  v.setBigUint64(pos + 56, 3000n, true);
  v.setFloat32(pos + 64, 50.0, true);
  pos += RSRQ_TASK_FIXED_LEN;
  bytes.set(id, pos); pos += id.length;
  bytes.set(label, pos); pos += label.length;
  bytes.set(phase, pos); pos += phase.length;
  bytes.set(entry, pos); pos += entry.length;
  v.setFloat32(pos, 12.5, true); pos += 4;
  v.setFloat32(pos, 25.0, true); pos += 4;
  v.setFloat32(pos, 50.0, true);
  return buf;
}

function buildRsrvPacket(name: string): ArrayBuffer {
  const nameBytes = new TextEncoder().encode(name);
  const buf = new ArrayBuffer(RSRV_HEADER_LEN + RSRV_ROW_FIXED_LEN + nameBytes.length);
  const v = new DataView(buf);
  v.setUint32(0, RSRV_MAGIC, true);
  v.setUint32(4, 2_000_000, true);
  v.setBigUint64(8, 123_456n, true);
  v.setBigUint64(16, 65_432n, true);

  v.setUint32(24, 42, true);
  v.setUint16(28, 4, true); // encrypted
  v.setUint16(30, 6, true); // Zstd
  v.setBigUint64(32, 4096n, true);
  v.setBigUint64(40, 1024n, true);
  v.setBigInt64(48, 1_766_654_000n, true);
  v.setBigInt64(56, 1_766_650_000n, true);
  v.setUint32(64, 0xdeadbeef, true);
  v.setUint32(68, 7, true);
  v.setUint16(72, 0o644, true);
  v.setUint16(74, nameBytes.length, true);
  new Uint8Array(buf, 76).set(nameBytes);
  return buf;
}

import { IS_MAC, modKey, previewProtocolUrl, splitKeyCombo } from "../ipc/client";
import { ENCODINGS, basename, describeFileType } from "../ipc/formatters";
import { ARCHIVE_DROP_RE, classifyPreviewBuffer } from "../ipc/previewHelper";
import { parseCsv } from "../features/quicklook/HexAndCsvView";
import { applyLanguageMode, languageMode, locale, tr } from "../stores/i18n";

describe("RSRV binary viewport protocol", () => {
  it("decodes header and UTF-8 row record without JSON", () => {
    const packet = decodeViewportPacket(buildRsrvPacket("отчёт_2026.txt"));
    expect(packet.totalFilteredRows).toBe(2_000_000);
    expect(packet.totalUncompressedBytes).toBe(123_456n);
    expect(packet.rows).toHaveLength(1);
    expect(packet.rows[0].nodeId).toBe(42);
    expect(packet.rows[0].name).toBe("отчёт_2026.txt");
    expect(packet.rows[0].mtimeUnixSec).toBe(1_766_654_000n);
    expect(packet.rows[0].ctimeUnixSec).toBe(1_766_650_000n);
    expect(packet.rows[0].childCount).toBe(7);
    expect(packet.rows[0].crc32).toBe(0xdeadbeef);
  });

  it("scales 2,000,000 rows safely below Blink/WebKit 33.5M px ceiling", () => {
    const total = 2_000_000;
    const rh = 28;
    const vh = 600;
    const m = computeScrollMetrics(total, rh, vh);
    expect(m.scrollHeight).toBe(MAX_SAFE_SCROLL_PX);
    expect(m.scale).toBeGreaterThan(3.0);

    expect(scrollTopToRow(0, rh, m, total)).toBe(0);
    const midTop = rowToScrollTop(1_000_000, rh, m);
    expect(Math.abs(scrollTopToRow(midTop, rh, m, total) - 1_000_000)).toBeLessThanOrEqual(2);
    const endTop = rowToScrollTop(total - 1, rh, m);
    expect(Math.abs(scrollTopToRow(endTop, rh, m, total) - (total - 1))).toBeLessThanOrEqual(2);
  });
});

describe("RSRQ binary queue telemetry protocol", () => {
  it("decodes task telemetry frame and sparkline rings without JSON", () => {
    const tasks = decodeQueuePacket(buildRsrqPacket());
    expect(tasks).toHaveLength(1);
    expect(tasks[0].id).toBe("t1");
    expect(tasks[0].label).toBe("Распаковка");
    expect(tasks[0].status).toBe("running");
    expect(tasks[0].priority).toBe("high");
    expect(tasks[0].phase).toBe("extracting");
    expect(tasks[0].current_entry).toBe("a/b.txt");
    expect(tasks[0].eta_ms).toBe(3000);
    expect(tasks[0].speed_history).toEqual([12.5, 25.0]);
    expect(tasks[0].ratio_history).toEqual([50.0]);
  });
});

describe("EN/RU reactive localization store", () => {
  it("switches active locale between English and Russian cleanly", () => {
    applyLanguageMode("en");
    expect(languageMode()).toBe("en");
    expect(locale()).toBe("en");
    expect(tr("Extract Archive", "Извлечь архив")).toBe("Extract Archive");

    applyLanguageMode("ru");
    expect(languageMode()).toBe("ru");
    expect(locale()).toBe("ru");
    expect(tr("Extract Archive", "Извлечь архив")).toBe("Извлечь архив");

    applyLanguageMode("auto");
    expect(languageMode()).toBe("auto");
    expect(["en", "ru"]).toContain(locale());
  });
});

describe("Platform shortcuts & custom URI protocol helpers", () => {
  it("splits Windows/Linux and macOS shortcut combos into tactile keycaps", () => {
    expect(splitKeyCombo("Ctrl+Shift+F")).toEqual(["Ctrl", "Shift", "F"]);
    expect(splitKeyCombo("Ctrl+K")).toEqual(["Ctrl", "K"]);
    expect(splitKeyCombo("⌘⇧F")).toEqual(["⌘", "⇧", "F"]);
    expect(splitKeyCombo("⌘K")).toEqual(["⌘", "K"]);
    expect(splitKeyCombo("Space")).toEqual(["Space"]);
    expect(modKey("K", true)).toBe(IS_MAC ? "⌘⇧K" : "Ctrl+Shift+K");
  });

  it("normalizes rsrar-preview custom protocol paths cleanly", () => {
    expect(previewProtocolUrl("/icon/app")).toMatch(
      /^(rsrar-preview:\/\/localhost|http:\/\/rsrar-preview\.localhost)\/icon\/app$/,
    );
    expect(previewProtocolUrl("1/42")).toMatch(/\/1\/42$/);
  });
});

describe("Shared helpers and CSV parsing", () => {
  it("handles RFC 4180 doubled quotes inside quoted CSV fields", () => {
    const rows = parseCsv('name,note\n"a""b","hello, ""world"""', ",");
    expect(rows).toEqual([
      ["name", "note"],
      ['a"b', 'hello, "world"'],
    ]);
  });

  it("extracts basename across POSIX and Windows paths with trailing slashes", () => {
    expect(basename("/tmp/demo/bundle.tar.zst")).toBe("bundle.tar.zst");
    expect(basename("C:\\Users\\demo\\folder\\")).toBe("folder");
  });

  it("stops safely on truncated RSRQ packets without emitting partial rows", () => {
    const full = buildRsrqPacket();
    const truncated = full.slice(0, RSRQ_HEADER_LEN + RSRQ_TASK_FIXED_LEN + 2);
    expect(decodeQueuePacket(truncated)).toEqual([]);
  });

  it("exposes all 11 VFS encodings and unified archive/code extension catalogs", () => {
    const ids = ENCODINGS.map(([id]) => id);
    expect(ids).toEqual(
      expect.arrayContaining(["utf-8", "cp866", "windows-1251", "windows-1252", "cp437", "cp850", "cp852", "shift-jis", "gbk", "big5", "euc-kr"]),
    );
    for (const sample of ["a.esd", "b.tbz", "c.lzma", "d.cbz", "e.cbr", "f.tar.zst.rsrar"]) {
      expect(ARCHIVE_DROP_RE.test(sample)).toBe(true);
    }
    expect(describeFileType("main.rs", false, false)).toBe("Rust Source");
    expect(describeFileType("Cargo.toml", false, false)).toBe("TOML Config");
  });

  it("classifies preview buffers consistently across hex, markdown, json, csv, and text", async () => {
    const enc = new TextEncoder();
    const ctx = { sessionId: 1, nodeId: 1, darkMode: true };
    const hexRes = await classifyPreviewBuffer(new Uint8Array([0x7f, 0x45, 0x4c, 0x46, 0x00]), "bin.elf", ctx);
    expect(hexRes.mode).toBe("hex");
    expect(hexRes.hexText).toContain("7f 45 4c 46 00");

    const jsonRes = await classifyPreviewBuffer(enc.encode('{"ok":true}'), "data.json", ctx);
    expect(jsonRes.mode).toBe("json");
    expect(jsonRes.jsonData).toEqual({ ok: true });

    const csvRes = await classifyPreviewBuffer(enc.encode("a,b\n1,2"), "table.csv", ctx);
    expect(csvRes.mode).toBe("csv");
    expect(csvRes.csvRows).toEqual([["a", "b"], ["1", "2"]]);

    const mdRes = await classifyPreviewBuffer(enc.encode("# Hi"), "readme.md", ctx);
    expect(mdRes.mode).toBe("markdown");
  });
});
