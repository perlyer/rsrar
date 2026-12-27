// Zero-JSON binary "RSRQ" (0x52535251) queue telemetry frame decoder.

export const RSRQ_MAGIC = 0x52535251;
export const RSRQ_HEADER_LEN = 8;
export const RSRQ_TASK_FIXED_LEN = 72;

export interface DecodedTaskSnapshot {
  id: string;
  label: string;
  status: "queued" | "running" | "paused" | "completed" | "failed" | "cancelled";
  phase: string;
  priority: "idle" | "low" | "normal" | "high";
  bytes_done: number;
  bytes_total: number;
  packed_bytes: number;
  files_done: number;
  speed_bps: number;
  ratio_pct: number;
  eta_ms: number | null;
  current_entry: string;
  error: string | null;
  speed_history: number[];
  ratio_history: number[];
}

const STATUS_MAP: DecodedTaskSnapshot["status"][] = [
  "queued",
  "running",
  "paused",
  "completed",
  "failed",
  "cancelled",
];

const PRIO_MAP: DecodedTaskSnapshot["priority"][] = ["idle", "low", "normal", "high"];
const textDecoder = new TextDecoder("utf-8");

export function decodeQueuePacket(buffer: ArrayBuffer): DecodedTaskSnapshot[] {
  if (buffer.byteLength < RSRQ_HEADER_LEN) {
    throw new Error(`RSRQ buffer too short: ${buffer.byteLength}`);
  }
  const view = new DataView(buffer);
  const magic = view.getUint32(0, true);
  if (magic !== RSRQ_MAGIC) {
    throw new Error(`Invalid RSRQ magic: 0x${magic.toString(16)}`);
  }
  const count = view.getUint16(4, true);
  const bytes = new Uint8Array(buffer);
  const out: DecodedTaskSnapshot[] = [];
  let pos = RSRQ_HEADER_LEN;

  for (let i = 0; i < count; i++) {
    if (pos + RSRQ_TASK_FIXED_LEN > buffer.byteLength) break;
    const statusCode = view.getUint8(pos);
    const prioCode = view.getUint8(pos + 1);
    const speedLen = view.getUint8(pos + 2);
    const ratioLen = view.getUint8(pos + 3);
    const idLen = view.getUint16(pos + 4, true);
    const labelLen = view.getUint16(pos + 6, true);
    const entryLen = view.getUint16(pos + 8, true);
    const errLen = view.getUint16(pos + 10, true);
    const phaseLen = view.getUint16(pos + 12, true);
    const bytesDone = Number(view.getBigUint64(pos + 16, true));
    const bytesTotal = Number(view.getBigUint64(pos + 24, true));
    const packedBytes = Number(view.getBigUint64(pos + 32, true));
    const filesDone = Number(view.getBigUint64(pos + 40, true));
    const speedBps = Number(view.getBigUint64(pos + 48, true));
    const etaRaw = view.getBigUint64(pos + 56, true);
    const ratioPct = view.getFloat32(pos + 64, true);
    pos += RSRQ_TASK_FIXED_LEN;

    const takeStr = (len: number) => {
      const end = Math.min(buffer.byteLength, pos + len);
      const s = textDecoder.decode(bytes.subarray(pos, end));
      pos = end;
      return s;
    };
    const needMeta = idLen + labelLen + phaseLen + entryLen + errLen;
    if (pos + needMeta > buffer.byteLength) break;
    const id = takeStr(idLen);
    const label = takeStr(labelLen);
    const phase = takeStr(phaseLen);
    const current_entry = takeStr(entryLen);
    const errStr = takeStr(errLen);

    const speed_history: number[] = [];
    for (let s = 0; s < speedLen && pos + 4 <= buffer.byteLength; s++) {
      speed_history.push(view.getFloat32(pos, true));
      pos += 4;
    }
    const ratio_history: number[] = [];
    for (let r = 0; r < ratioLen && pos + 4 <= buffer.byteLength; r++) {
      ratio_history.push(view.getFloat32(pos, true));
      pos += 4;
    }

    out.push({
      id,
      label,
      status: STATUS_MAP[statusCode] ?? "cancelled",
      phase,
      priority: PRIO_MAP[prioCode] ?? "normal",
      bytes_done: bytesDone,
      bytes_total: bytesTotal,
      packed_bytes: packedBytes,
      files_done: filesDone,
      speed_bps: speedBps,
      ratio_pct: ratioPct,
      eta_ms: etaRaw === 0xffff_ffff_ffff_ffffn ? null : Number(etaRaw),
      current_entry,
      error: errStr.length > 0 ? errStr : null,
      speed_history,
      ratio_history,
    });
  }
  return out;
}
