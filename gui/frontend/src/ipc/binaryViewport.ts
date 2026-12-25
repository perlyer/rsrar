// Zero-copy binary "RSRV" (0x52535256) viewport decoder & 2M+ row scroll coordinate scaler.
export {
  RSRQ_HEADER_LEN,
  RSRQ_MAGIC,
  RSRQ_TASK_FIXED_LEN,
  decodeQueuePacket,
  type DecodedTaskSnapshot,
} from "./binaryQueue";
export {
  describeFileType,
  formatBytes,
  formatDateShort,
  formatDateTime,
  formatPermissions,
  methodLabel,
} from "./formatters";

export const RSRV_MAGIC = 0x52535256;
export const RSRV_HEADER_LEN = 24;
export const RSRV_ROW_FIXED_LEN = 52;

/** Safe CSS scroll height staying well below Blink/WebKit's 33,554,431 px ceiling. */
export const MAX_SAFE_SCROLL_PX = 16_000_000;

export const FLAG_DIR = 1 << 0;
export const FLAG_SYMLINK = 1 << 1;
export const FLAG_ENCRYPTED = 1 << 2;
export const FLAG_SOLID = 1 << 3;

export interface ViewportRow {
  nodeId: number;
  flags: number;
  methodCode: number;
  uncompressedSize: bigint;
  compressedSize: bigint;
  mtimeUnixSec: bigint;
  ctimeUnixSec: bigint;
  crc32: number;
  childCount: number;
  modeShort: number;
  name: string;
}

export interface ViewportPacket {
  totalFilteredRows: number;
  totalUncompressedBytes: bigint;
  totalCompressedBytes: bigint;
  rows: ViewportRow[];
}

const textDecoder = new TextDecoder("utf-8");

export function decodeViewportPacket(buffer: ArrayBuffer): ViewportPacket {
  if (buffer.byteLength < RSRV_HEADER_LEN) {
    throw new Error(`RSRV buffer too short: ${buffer.byteLength}`);
  }
  const view = new DataView(buffer);
  const magic = view.getUint32(0, true);
  if (magic !== RSRV_MAGIC) {
    throw new Error(`Invalid RSRV magic: 0x${magic.toString(16)}`);
  }
  const totalFilteredRows = view.getUint32(4, true);
  const totalUncompressedBytes = view.getBigUint64(8, true);
  const totalCompressedBytes = view.getBigUint64(16, true);

  const bytes = new Uint8Array(buffer);
  const rows: ViewportRow[] = [];
  let pos = RSRV_HEADER_LEN;
  while (pos + RSRV_ROW_FIXED_LEN <= buffer.byteLength) {
    const nameLen = view.getUint16(pos + 50, true);
    const nameStart = pos + RSRV_ROW_FIXED_LEN;
    if (nameStart + nameLen > buffer.byteLength) break;
    const name = textDecoder.decode(bytes.subarray(nameStart, nameStart + nameLen));
    rows.push({
      nodeId: view.getUint32(pos, true),
      flags: view.getUint16(pos + 4, true),
      methodCode: view.getUint16(pos + 6, true),
      uncompressedSize: view.getBigUint64(pos + 8, true),
      compressedSize: view.getBigUint64(pos + 16, true),
      mtimeUnixSec: view.getBigInt64(pos + 24, true),
      ctimeUnixSec: view.getBigInt64(pos + 32, true),
      crc32: view.getUint32(pos + 40, true),
      childCount: view.getUint32(pos + 44, true),
      modeShort: view.getUint16(pos + 48, true),
      name,
    });
    pos = nameStart + nameLen;
  }

  return { totalFilteredRows, totalUncompressedBytes, totalCompressedBytes, rows };
}

export interface ScrollMetrics {
  rawHeight: number;
  scrollHeight: number;
  scale: number;
}

export function computeScrollMetrics(
  totalRows: number,
  rowHeight: number,
  viewportHeight: number,
): ScrollMetrics {
  const rawHeight = totalRows * rowHeight;
  if (rawHeight <= MAX_SAFE_SCROLL_PX) {
    return { rawHeight, scrollHeight: rawHeight, scale: 1 };
  }
  const denom = Math.max(1, MAX_SAFE_SCROLL_PX - viewportHeight);
  const scale = (rawHeight - viewportHeight) / denom;
  return { rawHeight, scrollHeight: MAX_SAFE_SCROLL_PX, scale };
}

export function scrollTopToRow(
  scrollTop: number,
  rowHeight: number,
  metrics: ScrollMetrics,
  totalRows: number,
): number {
  if (totalRows <= 0) return 0;
  const virtualTop = scrollTop * metrics.scale;
  const row = Math.floor(virtualTop / Math.max(1, rowHeight));
  return Math.max(0, Math.min(totalRows - 1, row));
}

export function rowToScrollTop(
  rowIndex: number,
  rowHeight: number,
  metrics: ScrollMetrics,
): number {
  return (rowIndex * rowHeight) / Math.max(0.0001, metrics.scale);
}
