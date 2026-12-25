//! Zero-JSON `"RSRQ"` (`0x52535251`) binary telemetry frame encoder and decoder.

use rsrar_core::{IoPriority, OperationPhase};

use super::{TaskSnapshot, TaskStatus};

/// Magic bytes for binary queue telemetry frames (`"RSRQ"` LE = `0x5253_5251`).
pub const RSRQ_MAGIC: u32 = 0x5253_5251;
/// Fixed header size per frame: `[magic: u32, count: u16, reserved: u16]`.
pub const RSRQ_HEADER_LEN: usize = 8;
/// Fixed descriptor size per task record inside an `"RSRQ"` packet.
pub const RSRQ_TASK_FIXED_LEN: usize = 72;

fn status_to_u8(s: TaskStatus) -> u8 {
    match s {
        TaskStatus::Queued => 0,
        TaskStatus::Running => 1,
        TaskStatus::Paused => 2,
        TaskStatus::Completed => 3,
        TaskStatus::Failed => 4,
        TaskStatus::Cancelled => 5,
    }
}

fn u8_to_status(b: u8) -> TaskStatus {
    match b {
        0 => TaskStatus::Queued,
        1 => TaskStatus::Running,
        2 => TaskStatus::Paused,
        3 => TaskStatus::Completed,
        4 => TaskStatus::Failed,
        _ => TaskStatus::Cancelled,
    }
}

fn priority_to_u8(p: IoPriority) -> u8 {
    match p {
        IoPriority::Idle => 0,
        IoPriority::Low => 1,
        IoPriority::Normal => 2,
        IoPriority::High => 3,
    }
}

fn u8_to_priority(b: u8) -> IoPriority {
    match b {
        0 => IoPriority::Idle,
        1 => IoPriority::Low,
        3 => IoPriority::High,
        _ => IoPriority::Normal,
    }
}

fn phase_to_label(p: OperationPhase) -> &'static str {
    match p {
        OperationPhase::Preparing => "preparing",
        OperationPhase::Scanning => "scanning",
        OperationPhase::Extracting => "extracting",
        OperationPhase::Compressing => "compressing",
        OperationPhase::Verifying => "verifying",
        OperationPhase::FinalizingLinks => "finalizing_links",
        OperationPhase::Committing => "committing",
        OperationPhase::Completed => "completed",
    }
}

fn label_to_phase(s: &str) -> OperationPhase {
    match s {
        "scanning" => OperationPhase::Scanning,
        "extracting" => OperationPhase::Extracting,
        "compressing" => OperationPhase::Compressing,
        "verifying" => OperationPhase::Verifying,
        "finalizing_links" => OperationPhase::FinalizingLinks,
        "committing" => OperationPhase::Committing,
        "completed" => OperationPhase::Completed,
        _ => OperationPhase::Preparing,
    }
}

/// Encodes task queue snapshots as a zero-JSON binary `"RSRQ"` packet for `tauri::ipc::Channel`.
pub fn encode_queue_binary_frame(snapshots: &[TaskSnapshot]) -> Vec<u8> {
    let count = u16::try_from(snapshots.len().min(usize::from(u16::MAX))).unwrap_or(u16::MAX);
    let mut out = Vec::with_capacity(RSRQ_HEADER_LEN + usize::from(count) * 192);
    out.extend_from_slice(&RSRQ_MAGIC.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    for t in snapshots.iter().take(usize::from(count)) {
        let id_b = t.id.as_bytes();
        let label_b = t.label.as_bytes();
        let phase_b = phase_to_label(t.phase).as_bytes();
        let entry_b = t.current_entry.as_bytes();
        let err_b = t.error.as_deref().unwrap_or("").as_bytes();

        let id_len = u16::try_from(id_b.len().min(usize::from(u16::MAX))).unwrap_or(u16::MAX);
        let label_len = u16::try_from(label_b.len().min(usize::from(u16::MAX))).unwrap_or(u16::MAX);
        let entry_len = u16::try_from(entry_b.len().min(usize::from(u16::MAX))).unwrap_or(u16::MAX);
        let err_len = u16::try_from(err_b.len().min(usize::from(u16::MAX))).unwrap_or(u16::MAX);
        let phase_len = u16::try_from(phase_b.len().min(usize::from(u16::MAX))).unwrap_or(u16::MAX);
        let speed_len = u8::try_from(t.speed_history.len().min(120)).unwrap_or(120);
        let ratio_len = u8::try_from(t.ratio_history.len().min(120)).unwrap_or(120);

        // Fixed 72 bytes LE
        out.push(status_to_u8(t.status));
        out.push(priority_to_u8(t.priority));
        out.push(speed_len);
        out.push(ratio_len);
        out.extend_from_slice(&id_len.to_le_bytes());
        out.extend_from_slice(&label_len.to_le_bytes());
        out.extend_from_slice(&entry_len.to_le_bytes());
        out.extend_from_slice(&err_len.to_le_bytes());
        out.extend_from_slice(&phase_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // pad (total 16)
        out.extend_from_slice(&t.bytes_done.to_le_bytes()); // 24
        out.extend_from_slice(&t.bytes_total.to_le_bytes()); // 32
        out.extend_from_slice(&t.packed_bytes.to_le_bytes()); // 40
        out.extend_from_slice(&t.files_done.to_le_bytes()); // 48
        out.extend_from_slice(&t.speed_bps.to_le_bytes()); // 56
        out.extend_from_slice(&t.eta_ms.unwrap_or(u64::MAX).to_le_bytes()); // 64
        #[allow(clippy::cast_possible_truncation)]
        let ratio_f32 = t.ratio_pct as f32;
        out.extend_from_slice(&ratio_f32.to_le_bytes()); // 68
        out.extend_from_slice(&0u32.to_le_bytes()); // 72

        out.extend_from_slice(id_b.get(..usize::from(id_len)).unwrap_or(&[]));
        out.extend_from_slice(label_b.get(..usize::from(label_len)).unwrap_or(&[]));
        out.extend_from_slice(phase_b.get(..usize::from(phase_len)).unwrap_or(&[]));
        out.extend_from_slice(entry_b.get(..usize::from(entry_len)).unwrap_or(&[]));
        out.extend_from_slice(err_b.get(..usize::from(err_len)).unwrap_or(&[]));

        let sp_skip = t.speed_history.len().saturating_sub(usize::from(speed_len));
        for &v in t.speed_history.iter().skip(sp_skip) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        let rt_skip = t.ratio_history.len().saturating_sub(usize::from(ratio_len));
        for &v in t.ratio_history.iter().skip(rt_skip) {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out
}

/// Decodes a binary `"RSRQ"` packet produced by [`encode_queue_binary_frame`].
pub fn decode_queue_binary_frame(bytes: &[u8]) -> Result<Vec<TaskSnapshot>, rsrar_core::CoreError> {
    if bytes.len() < RSRQ_HEADER_LEN {
        return Err(rsrar_core::CoreError::CorruptData(
            "truncated RSRQ header".to_owned(),
        ));
    }
    let magic_b: [u8; 4] = bytes
        .get(0..4)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| rsrar_core::CoreError::CorruptData("missing RSRQ magic".to_owned()))?;
    if u32::from_le_bytes(magic_b) != RSRQ_MAGIC {
        return Err(rsrar_core::CoreError::CorruptData(
            "invalid RSRQ magic".to_owned(),
        ));
    }
    let count_b: [u8; 2] = bytes
        .get(4..6)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| rsrar_core::CoreError::CorruptData("missing RSRQ count".to_owned()))?;
    let count = usize::from(u16::from_le_bytes(count_b));

    let mut pos = RSRQ_HEADER_LEN;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let hdr = bytes
            .get(pos..pos + RSRQ_TASK_FIXED_LEN)
            .ok_or_else(|| rsrar_core::CoreError::CorruptData("truncated RSRQ task".to_owned()))?;
        let status = u8_to_status(hdr.first().copied().unwrap_or(0));
        let priority = u8_to_priority(hdr.get(1).copied().unwrap_or(2));
        let speed_len = usize::from(hdr.get(2).copied().unwrap_or(0));
        let ratio_len = usize::from(hdr.get(3).copied().unwrap_or(0));
        let read_u16 = |o: usize| -> u16 {
            let b: [u8; 2] = hdr
                .get(o..o + 2)
                .and_then(|s| s.try_into().ok())
                .unwrap_or([0; 2]);
            u16::from_le_bytes(b)
        };
        let read_u64 = |o: usize| -> u64 {
            let b: [u8; 8] = hdr
                .get(o..o + 8)
                .and_then(|s| s.try_into().ok())
                .unwrap_or([0; 8]);
            u64::from_le_bytes(b)
        };
        let id_len = usize::from(read_u16(4));
        let label_len = usize::from(read_u16(6));
        let entry_len = usize::from(read_u16(8));
        let err_len = usize::from(read_u16(10));
        let phase_len = usize::from(read_u16(12));
        let bytes_done = read_u64(16);
        let bytes_total = read_u64(24);
        let packed_bytes = read_u64(32);
        let files_done = read_u64(40);
        let speed_bps = read_u64(48);
        let eta_raw = read_u64(56);
        let ratio_b: [u8; 4] = hdr
            .get(64..68)
            .and_then(|s| s.try_into().ok())
            .unwrap_or([0; 4]);
        let ratio_pct = f64::from(f32::from_le_bytes(ratio_b));
        pos += RSRQ_TASK_FIXED_LEN;

        let take_str = |p: &mut usize, len: usize| -> Result<String, rsrar_core::CoreError> {
            let slice = bytes.get(*p..*p + len).ok_or_else(|| {
                rsrar_core::CoreError::CorruptData("truncated RSRQ string".to_owned())
            })?;
            *p += len;
            Ok(String::from_utf8_lossy(slice).into_owned())
        };
        let id = take_str(&mut pos, id_len)?;
        let label = take_str(&mut pos, label_len)?;
        let phase_str = take_str(&mut pos, phase_len)?;
        let current_entry = take_str(&mut pos, entry_len)?;
        let err_str = take_str(&mut pos, err_len)?;

        let take_f32s = |p: &mut usize, n: usize| -> Result<Vec<f32>, rsrar_core::CoreError> {
            let mut vals = Vec::with_capacity(n);
            for _ in 0..n {
                let b: [u8; 4] = bytes
                    .get(*p..*p + 4)
                    .and_then(|s| s.try_into().ok())
                    .ok_or_else(|| {
                        rsrar_core::CoreError::CorruptData("truncated RSRQ sample".to_owned())
                    })?;
                *p += 4;
                vals.push(f32::from_le_bytes(b));
            }
            Ok(vals)
        };
        let speed_history = take_f32s(&mut pos, speed_len)?;
        let ratio_history = take_f32s(&mut pos, ratio_len)?;

        out.push(TaskSnapshot {
            id,
            label,
            status,
            phase: label_to_phase(&phase_str),
            priority,
            bytes_done,
            bytes_total,
            packed_bytes,
            files_done,
            speed_bps,
            ratio_pct,
            eta_ms: (eta_raw != u64::MAX).then_some(eta_raw),
            current_entry,
            error: (!err_str.is_empty()).then_some(err_str),
            speed_history,
            ratio_history,
        });
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn rsrq_binary_queue_frame_roundtrips() {
        let sample = vec![TaskSnapshot {
            id: "task-1".to_owned(),
            label: "Извлечение release.tar.zst".to_owned(),
            status: TaskStatus::Running,
            phase: OperationPhase::Extracting,
            priority: IoPriority::High,
            bytes_done: 1024,
            bytes_total: 4096,
            packed_bytes: 512,
            files_done: 3,
            speed_bps: 100_000_000,
            ratio_pct: 50.0,
            eta_ms: Some(1500),
            current_entry: "src/main.rs".to_owned(),
            error: None,
            speed_history: vec![12.5, 45.0, 95.25],
            ratio_history: vec![48.0, 50.0],
        }];
        let buf = encode_queue_binary_frame(&sample);
        assert_eq!(
            u32::from_le_bytes(buf[0..4].try_into().unwrap()),
            RSRQ_MAGIC
        );
        let decoded = decode_queue_binary_frame(&buf).unwrap();
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].id, "task-1");
        assert_eq!(decoded[0].label, "Извлечение release.tar.zst");
        assert_eq!(decoded[0].status, TaskStatus::Running);
        assert_eq!(decoded[0].priority, IoPriority::High);
        assert_eq!(decoded[0].eta_ms, Some(1500));
        assert_eq!(decoded[0].speed_history, vec![12.5, 45.0, 95.25]);
        assert_eq!(decoded[0].ratio_history, vec![48.0, 50.0]);
    }
}
