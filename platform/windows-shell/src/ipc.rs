//! Named-pipe command frame codec and multi-volume archive path deduplication.

use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipeCommandFrame {
    pub verb: String,
    pub paths: Vec<String>,
}

/// Encodes a [`PipeCommandFrame`] as `[len_le: u32][verb_len_le: u16][verb_utf8][count_le: u32]([path_len_le: u32][path_utf8])*`.
pub fn encode_pipe_frame(frame: &PipeCommandFrame) -> Vec<u8> {
    let mut body = Vec::new();
    let verb_bytes = frame.verb.as_bytes();
    let vlen = u16::try_from(verb_bytes.len()).unwrap_or(u16::MAX);
    body.extend_from_slice(&vlen.to_le_bytes());
    body.extend_from_slice(&verb_bytes[..usize::from(vlen)]);
    let count = u32::try_from(frame.paths.len()).unwrap_or(u32::MAX);
    body.extend_from_slice(&count.to_le_bytes());
    for p in frame.paths.iter().take(count as usize) {
        let pb = p.as_bytes();
        let plen = u32::try_from(pb.len()).unwrap_or(u32::MAX);
        body.extend_from_slice(&plen.to_le_bytes());
        body.extend_from_slice(&pb[..plen as usize]);
    }
    let total = u32::try_from(body.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// Decodes a [`PipeCommandFrame`] previously encoded by [`encode_pipe_frame`].
pub fn decode_pipe_frame(buf: &[u8]) -> Option<PipeCommandFrame> {
    let len_bytes: [u8; 4] = buf.get(0..4)?.try_into().ok()?;
    let body_len = u32::from_le_bytes(len_bytes) as usize;
    let body = buf.get(4..4usize.checked_add(body_len)?)?;
    let vlen_bytes: [u8; 2] = body.get(0..2)?.try_into().ok()?;
    let vlen = u16::from_le_bytes(vlen_bytes) as usize;
    let verb = std::str::from_utf8(body.get(2..2 + vlen)?).ok()?.to_owned();
    let mut pos = 2 + vlen;
    let count_bytes: [u8; 4] = body.get(pos..pos + 4)?.try_into().ok()?;
    let count = u32::from_le_bytes(count_bytes) as usize;
    pos += 4;
    let mut paths = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let plen_bytes: [u8; 4] = body.get(pos..pos + 4)?.try_into().ok()?;
        let plen = u32::from_le_bytes(plen_bytes) as usize;
        pos += 4;
        let path = std::str::from_utf8(body.get(pos..pos + plen)?)
            .ok()?
            .to_owned();
        pos += plen;
        paths.push(path);
    }
    Some(PipeCommandFrame { verb, paths })
}

/// Deduplicates multi-volume selections (`.part01.rar`, `.7z.001`..`.999`, `.z01`..`.z99`)
/// so Explorer commands invoke extraction once per archive set.
pub fn deduplicate_multivolume_paths(paths: &[String]) -> Vec<String> {
    let mut seen_sets = HashSet::new();
    let mut out = Vec::new();
    for p in paths {
        let lower = p.to_ascii_lowercase();
        let canonical = canonicalize_volume_key(&lower);
        if seen_sets.insert(canonical) {
            out.push(p.clone());
        }
    }
    out
}

fn canonicalize_volume_key(lower: &str) -> String {
    // Pattern 1: archive.part01.rar -> archive.rar
    if let Some(idx) = lower.rfind(".part")
        && let Some(rest) = lower.get(idx + 5..)
        && let Some(dot) = rest.find('.')
    {
        let digits = rest.get(..dot).unwrap_or("");
        if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
            let prefix = lower.get(..idx).unwrap_or("");
            let ext = rest.get(dot..).unwrap_or("");
            return format!("{prefix}{ext}");
        }
    }
    // Pattern 2: archive.7z.001 / archive.zip.002 -> archive.7z / archive.zip
    if let Some((base, ext)) = lower.rsplit_once('.') {
        if ext.len() == 3 && ext.chars().all(|c| c.is_ascii_digit()) {
            return base.to_owned();
        }
        // Pattern 3: archive.z01 .. archive.z99 -> archive.zip
        if ext.len() == 3
            && ext.starts_with('z')
            && ext
                .get(1..)
                .is_some_and(|d| d.chars().all(|c| c.is_ascii_digit()))
        {
            return format!("{base}.zip");
        }
    }
    lower.to_owned()
}

/// Named pipe endpoint for sending selected Explorer items to a running `rsrar-gui` instance.
pub fn ipc_pipe_name(user_sid: &str) -> String {
    format!(r"\\.\pipe\rsrar-ipc-{user_sid}")
}
