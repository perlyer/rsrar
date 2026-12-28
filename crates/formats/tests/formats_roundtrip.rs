#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation
)]

use std::sync::Arc;

use bytes::Bytes;
use rsrar_core::{
    ArchiveFormatId, CancelToken, CompressionMethod, MemoryBackend, NullProgressSink,
    WriteEntryMeta,
};
use rsrar_crypto::{Argon2Params, KeyfileDigest, SecretPassword};
use rsrar_formats::{
    CreateArchiveParams, create_archive, open_archive, parse_cpio_newc, parse_wim_header,
};
use rsrar_security::{CapStdExtractionSink, ExtractionOptions};

fn roundtrip_format(
    format: ArchiveFormatId,
    password: Option<&SecretPassword>,
    keyfile: Option<&KeyfileDigest>,
) {
    let payload_a = b"hello rsrar pure rust format engine! ".repeat(120);
    let payload_b = b"binary\x00\x01\x02\x03\xFF\xFEdata".repeat(40);

    let mut archive_file = tempfile::tempfile().unwrap();
    let mut writer = create_archive(
        archive_file.try_clone().unwrap(),
        &CreateArchiveParams {
            format,
            method: None,
            level: Some(3),
            password,
            keyfile,
            encrypt_headers: password.is_some(),
            argon2: Argon2Params::fast_test(),
        },
    )
    .unwrap();

    let cancel = CancelToken::new();
    let progress = NullProgressSink;
    writer
        .add_entry(
            WriteEntryMeta {
                archive_path: "sub/alpha.txt".to_owned(),
                is_dir: false,
                size_hint: Some(payload_a.len() as u64),
                mtime_unix_sec: Some(1_766_654_000),
                unix_mode: Some(0o644),
                symlink_target: None,
                force_store: false,
            },
            &mut &payload_a[..],
            &progress,
            &cancel,
        )
        .unwrap();
    writer
        .add_entry(
            WriteEntryMeta {
                archive_path: "beta.bin".to_owned(),
                is_dir: false,
                size_hint: Some(payload_b.len() as u64),
                mtime_unix_sec: Some(1_766_654_000),
                unix_mode: Some(0o644),
                symlink_target: None,
                force_store: false,
            },
            &mut &payload_b[..],
            &progress,
            &cancel,
        )
        .unwrap();
    let summary = writer.finish(&cancel).unwrap();
    assert_eq!(summary.files_written, 2);

    let mut raw = Vec::new();
    std::io::Seek::seek(&mut archive_file, std::io::SeekFrom::Start(0)).unwrap();
    std::io::Read::read_to_end(&mut archive_file, &mut raw).unwrap();
    let backend = Arc::new(MemoryBackend::new(Bytes::from(raw)));
    let hint = format!("test.{}", format.default_extension());
    let reader = open_archive(
        backend,
        Some(std::path::Path::new(&hint)),
        password.cloned(),
        keyfile.cloned(),
    )
    .unwrap();

    let mut scanned = Vec::new();
    reader
        .scan_entries(
            &mut |e| {
                scanned.push(e);
                Ok(())
            },
            &cancel,
        )
        .unwrap();
    assert!(
        scanned.len() >= 2,
        "format {:?} scanned {} entries",
        format,
        scanned.len()
    );

    let td = tempfile::tempdir().unwrap();
    let sink = CapStdExtractionSink::new(td.path(), ExtractionOptions::default()).unwrap();
    reader
        .extract_entries(&[], &sink, &progress, &cancel)
        .unwrap();

    assert_eq!(
        blake3::hash(&std::fs::read(td.path().join("sub/alpha.txt")).unwrap()),
        blake3::hash(&payload_a)
    );
    assert_eq!(
        blake3::hash(&std::fs::read(td.path().join("beta.bin")).unwrap()),
        blake3::hash(&payload_b)
    );
}

#[test]
fn roundtrip_all_rw_formats() {
    for fmt in [
        ArchiveFormatId::Zip,
        ArchiveFormatId::SevenZ,
        ArchiveFormatId::Tar,
        ArchiveFormatId::TarGzip,
        ArchiveFormatId::TarZstd,
        ArchiveFormatId::TarXz,
        ArchiveFormatId::TarBzip2,
        ArchiveFormatId::TarLz4,
        ArchiveFormatId::TarBrotli,
    ] {
        roundtrip_format(fmt, None, None);
    }
}

#[test]
fn roundtrip_encrypted_zip_7z_and_rsrar_vault() {
    let pw = SecretPassword::from_bytes(b"ultra-strong-passphrase".to_vec());
    let kf = KeyfileDigest::from_bytes(b"hardware-keyfile-bytes");

    roundtrip_format(ArchiveFormatId::Zip, Some(&pw), None);
    roundtrip_format(ArchiveFormatId::SevenZ, Some(&pw), None);
    roundtrip_format(ArchiveFormatId::TarZstdRsrar, Some(&pw), Some(&kf));
    roundtrip_format(ArchiveFormatId::TarGzipRsrar, Some(&pw), None);
}

#[test]
fn create_archive_refuses_rar_without_external_engine() {
    let err = create_archive(
        tempfile::tempfile().unwrap(),
        &CreateArchiveParams {
            format: ArchiveFormatId::Rar5,
            method: Some(CompressionMethod::Rar),
            level: Some(3),
            password: None,
            keyfile: None,
            encrypt_headers: false,
            argon2: Argon2Params::fast_test(),
        },
    )
    .err()
    .unwrap();
    assert!(matches!(
        err,
        rsrar_core::CoreError::ExternalEngineMissing(_)
    ));
}

#[test]
fn zip_overlapping_extent_bomb_blocked() {
    // Build a synthetic two-entry ZIP whose Central Directory entries both point to offset 0!
    let mut z = Vec::new();
    // Minimal local file header + 4-byte stored payload "ABCD"
    z.extend_from_slice(b"PK\x03\x04");
    z.extend_from_slice(&20u16.to_le_bytes()); // version needed
    z.extend_from_slice(&0u16.to_le_bytes()); // flags
    z.extend_from_slice(&0u16.to_le_bytes()); // method = store
    z.extend_from_slice(&0u16.to_le_bytes()); // time
    z.extend_from_slice(&0u16.to_le_bytes()); // date
    z.extend_from_slice(&crc32fast::hash(b"ABCD").to_le_bytes());
    z.extend_from_slice(&4u32.to_le_bytes()); // comp size
    z.extend_from_slice(&4u32.to_le_bytes()); // uncomp size
    z.extend_from_slice(&5u16.to_le_bytes()); // name len
    z.extend_from_slice(&0u16.to_le_bytes()); // extra len
    z.extend_from_slice(b"a.txt");
    z.extend_from_slice(b"ABCD");

    let cd_start = z.len() as u32;
    for name in [b"a.txt", b"b.txt"] {
        z.extend_from_slice(b"PK\x01\x02");
        z.extend_from_slice(&20u16.to_le_bytes()); // ver made
        z.extend_from_slice(&20u16.to_le_bytes()); // ver need
        z.extend_from_slice(&0u16.to_le_bytes()); // flags
        z.extend_from_slice(&0u16.to_le_bytes()); // method
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&crc32fast::hash(b"ABCD").to_le_bytes());
        z.extend_from_slice(&4u32.to_le_bytes());
        z.extend_from_slice(&4u32.to_le_bytes());
        z.extend_from_slice(&5u16.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&0u32.to_le_bytes());
        z.extend_from_slice(&0u32.to_le_bytes()); // BOTH point to local header at offset 0!
        z.extend_from_slice(name);
    }
    let cd_size = z.len() as u32 - cd_start;
    z.extend_from_slice(b"PK\x05\x06");
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(&2u16.to_le_bytes());
    z.extend_from_slice(&2u16.to_le_bytes());
    z.extend_from_slice(&cd_size.to_le_bytes());
    z.extend_from_slice(&cd_start.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());

    let backend = Arc::new(MemoryBackend::new(Bytes::from(z)));
    let err = rsrar_formats::ZipArchiveReader::open(backend, None).unwrap_err();
    assert!(matches!(
        err,
        rsrar_core::CoreError::Security(
            rsrar_core::SecurityViolation::OverlappingExtentsZipBomb { .. }
        )
    ));
}

#[test]
fn parses_cpio_newc_and_wim_header() {
    let mut cpio = Vec::new();
    let name = b"hello.txt\0";
    let body = b"cpio!";
    let hdr = format!(
        "070701{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}",
        1,
        0o100_644,
        0,
        0,
        1,
        0,
        body.len(),
        0,
        0,
        0,
        0,
        name.len(),
        0
    );
    cpio.extend_from_slice(hdr.as_bytes());
    cpio.extend_from_slice(name);
    while cpio.len() % 4 != 0 {
        cpio.push(0);
    }
    cpio.extend_from_slice(body);
    while cpio.len() % 4 != 0 {
        cpio.push(0);
    }
    let tr_name = b"TRAILER!!!\0";
    let tr_hdr = format!(
        "070701{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}",
        0,
        0,
        0,
        0,
        1,
        0,
        0,
        0,
        0,
        0,
        0,
        tr_name.len(),
        0
    );
    cpio.extend_from_slice(tr_hdr.as_bytes());
    cpio.extend_from_slice(tr_name);
    while cpio.len() % 4 != 0 {
        cpio.push(0);
    }
    let entries = parse_cpio_newc(&cpio).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].path, "hello.txt");
    assert_eq!(entries[0].data, b"cpio!");

    let mut wim = vec![0u8; 208];
    wim[0..8].copy_from_slice(b"MSWIM\x00\x00\x00");
    wim[12..16].copy_from_slice(&0x0001_0D00u32.to_le_bytes());
    wim[44..48].copy_from_slice(&2u32.to_le_bytes());
    let info = parse_wim_header(&wim).unwrap();
    assert_eq!(info.version, 0x0001_0D00);
    assert_eq!(info.image_count, 2);
}

#[test]
fn wim_extracts_xpress_compressed_and_raw_entries_with_xml_manifest() {
    use rsrar_core::ArchiveReader;
    use rsrar_formats::{
        RES_FLAG_COMPRESSED, WIM_FLAG_COMPRESSION, WIM_FLAG_XPRESS, WimResHdrShort,
        encode_xpress_chunk_simple,
    };

    let raw_payload = b"raw-wim-file-content-12345".to_vec();
    // Genuine XPRESS Huffman-compressed chunk: 600 × 'A' encodes with 1-bit symbol for 'A' (65)
    // and 1-bit EOF (256), totaling 256 + 76 = 332 bytes (< 600 bytes original_size!).
    let xpress_plain = vec![b'A'; 600];
    let mut xpress_comp = vec![0u8; 256];
    // Symbol 65 ('A') -> nibble 65 (byte 32 high nibble) = length 1
    xpress_comp[32] = 0x10;
    // Symbol 256 (EOF) -> nibble 256 (byte 128 low nibble) = length 1
    xpress_comp[128] = 0x01;
    // Canonical codes: 'A' = 0 (1 bit), EOF = 1 (1 bit). 600 zero bits = 37 zero u16 words (74 bytes),
    // then 8 zero bits + 1 EOF bit = 0x0080 (LE: [0x80, 0x00]).
    xpress_comp.extend(std::iter::repeat_n(0u8, 74));
    xpress_comp.extend_from_slice(&[0x80, 0x00]);
    assert!(xpress_comp.len() < xpress_plain.len());
    let simple_plain = b"hello xpress huffman world! repeated!".to_vec();
    let simple_comp = encode_xpress_chunk_simple(&simple_plain);
    let mut simple_out = Vec::new();
    rsrar_formats::decompress_xpress_chunk(&simple_comp, simple_plain.len(), &mut simple_out)
        .unwrap();
    assert_eq!(simple_out, simple_plain);
    let xml_utf16: Vec<u8> = "<WIM><IMAGE INDEX=\"1\"/></WIM>"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();

    let sha_raw = [0x11u8; 20];
    let sha_xpr = [0x22u8; 20];
    let sha_meta = [0x33u8; 20];

    let mut blob = vec![0u8; 208];

    // Resource 1: raw uncompressed file
    let raw_off = blob.len() as u64;
    blob.extend_from_slice(&raw_payload);
    let raw_res = WimResHdrShort {
        size_in_wim: raw_payload.len() as u64,
        flags: 0,
        offset: raw_off,
        original_size: raw_payload.len() as u64,
    };

    // Resource 2: XPRESS compressed file (1 chunk => no offset table prefix)
    let xpr_off = blob.len() as u64;
    blob.extend_from_slice(&xpress_comp);
    let xpr_res = WimResHdrShort {
        size_in_wim: xpress_comp.len() as u64,
        flags: RES_FLAG_COMPRESSED,
        offset: xpr_off,
        original_size: xpress_plain.len() as u64,
    };

    // Resource 3: UTF-16LE XML manifest
    let xml_off = blob.len() as u64;
    blob.extend_from_slice(&xml_utf16);
    let xml_res = WimResHdrShort {
        size_in_wim: xml_utf16.len() as u64,
        flags: 0,
        offset: xml_off,
        original_size: xml_utf16.len() as u64,
    };

    // Metadata resource: 8-byte empty SECURITYBLOCK + 2 DIRENTRY rows + 8-byte terminator
    let build_direntry = |name: &str, sha: [u8; 20]| -> Vec<u8> {
        let name_u16: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let total = (102 + name_u16.len() + 7) & !7;
        let mut rec = vec![0u8; total];
        rec[0..8].copy_from_slice(&(total as u64).to_le_bytes());
        rec[8..12].copy_from_slice(&0x20u32.to_le_bytes()); // FILE_ATTRIBUTE_ARCHIVE
        rec[64..84].copy_from_slice(&sha);
        rec[100..102].copy_from_slice(&(name_u16.len() as u16).to_le_bytes());
        rec[102..102 + name_u16.len()].copy_from_slice(&name_u16);
        rec
    };

    let mut meta = Vec::new();
    meta.extend_from_slice(&8u32.to_le_bytes()); // security block total_length = 8
    meta.extend_from_slice(&0u32.to_le_bytes()); // num_entries = 0
    meta.extend_from_slice(&build_direntry("raw.txt", sha_raw));
    meta.extend_from_slice(&build_direntry("xpress.txt", sha_xpr));
    meta.extend_from_slice(&0u64.to_le_bytes()); // terminator

    let meta_off = blob.len() as u64;
    blob.extend_from_slice(&meta);
    let meta_res = WimResHdrShort {
        size_in_wim: meta.len() as u64,
        flags: 0x02, // METADATA
        offset: meta_off,
        original_size: meta.len() as u64,
    };

    // Lookup table (3 * 50 bytes)
    let mut tbl = Vec::new();
    for (res, sha) in [(raw_res, sha_raw), (xpr_res, sha_xpr), (meta_res, sha_meta)] {
        tbl.extend_from_slice(&res.encode());
        tbl.extend_from_slice(&1u16.to_le_bytes()); // part_number
        tbl.extend_from_slice(&1u32.to_le_bytes()); // ref_count
        tbl.extend_from_slice(&sha);
    }
    let tbl_off = blob.len() as u64;
    blob.extend_from_slice(&tbl);
    let tbl_res = WimResHdrShort {
        size_in_wim: tbl.len() as u64,
        flags: 0,
        offset: tbl_off,
        original_size: tbl.len() as u64,
    };

    // Populate 208-byte MSWIM header
    blob[0..8].copy_from_slice(b"MSWIM\x00\x00\x00");
    blob[12..16].copy_from_slice(&0x0001_0D00u32.to_le_bytes());
    blob[16..20].copy_from_slice(&(WIM_FLAG_COMPRESSION | WIM_FLAG_XPRESS).to_le_bytes());
    blob[20..24].copy_from_slice(&32_768u32.to_le_bytes());
    blob[44..48].copy_from_slice(&1u32.to_le_bytes());
    blob[72..96].copy_from_slice(&tbl_res.encode());
    blob[96..120].copy_from_slice(&xml_res.encode());

    // Note: if xpress_comp.len() >= xpress_plain.len() we also verify direct decompress_xpress_chunk.
    let mut direct_out = Vec::new();
    rsrar_formats::decompress_xpress_chunk(&xpress_comp, xpress_plain.len(), &mut direct_out)
        .unwrap();
    assert_eq!(direct_out, xpress_plain);

    let reader =
        rsrar_formats::WimArchiveReader::open(Arc::new(MemoryBackend::new(Bytes::from(blob))))
            .unwrap();
    let td = tempfile::tempdir().unwrap();
    let sink = CapStdExtractionSink::new(td.path(), ExtractionOptions::default()).unwrap();
    reader
        .extract_entries(&[], &sink, &NullProgressSink, &CancelToken::new())
        .unwrap();
    assert_eq!(
        std::fs::read(td.path().join("raw.txt")).unwrap(),
        raw_payload
    );
    assert_eq!(
        std::fs::read(td.path().join("xpress.txt")).unwrap(),
        xpress_plain
    );
    let manifest = std::fs::read_to_string(td.path().join("wim_manifest.xml")).unwrap();
    assert!(manifest.contains("<WIM>"));
}

#[test]
fn multivolume_split_writer_and_repack_roundtrip() {
    use rsrar_core::LocalFileBackend;
    use rsrar_formats::{SplitVolumeWriter, repack_archive_with_updates, try_open_multivolume};
    use std::collections::{HashMap, HashSet};

    let td = tempfile::tempdir().unwrap();
    let base = td.path().join("multi.tar.zst");
    let (split_w, commit) = SplitVolumeWriter::create(&base, 2048).unwrap();
    let mut split_archive = create_archive(
        split_w,
        &CreateArchiveParams {
            format: ArchiveFormatId::TarZstd,
            method: None,
            level: Some(1),
            password: None,
            keyfile: None,
            encrypt_headers: false,
            argon2: Argon2Params::default(),
        },
    )
    .unwrap();
    // Generate high-entropy incompressible bytes using splitmix64 so Zstd spans multiple 2 KiB volumes.
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut noise = Vec::with_capacity(10_000);
    for _ in 0..1250 {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        noise.extend_from_slice(&z.to_le_bytes());
    }
    split_archive
        .add_entry(
            WriteEntryMeta {
                archive_path: "noise.bin".to_owned(),
                is_dir: false,
                size_hint: Some(noise.len() as u64),
                mtime_unix_sec: None,
                unix_mode: Some(0o644),
                symlink_target: None,
                force_store: false,
            },
            &mut &noise[..],
            &NullProgressSink,
            &CancelToken::new(),
        )
        .unwrap();
    split_archive.finish(&CancelToken::new()).unwrap();
    let parts = commit.commit().unwrap();
    assert!(parts.len() >= 2);

    let (mv, hint) = try_open_multivolume(&parts[0]).unwrap().unwrap();
    assert_eq!(mv.volume_count(), parts.len());
    let reader = open_archive(Arc::new(mv), Some(&hint), None, None).unwrap();
    let out_dir = td.path().join("mv_out");
    let sink = CapStdExtractionSink::new(&out_dir, ExtractionOptions::default()).unwrap();
    reader
        .extract_entries(&[], &sink, &NullProgressSink, &CancelToken::new())
        .unwrap();
    assert_eq!(std::fs::read(out_dir.join("noise.bin")).unwrap(), noise);

    // Repack test across .zip, .7z, and .tar.zst
    for (ext, fmt) in [
        ("zip", ArchiveFormatId::Zip),
        ("7z", ArchiveFormatId::SevenZ),
        ("tar.zst", ArchiveFormatId::TarZstd),
    ] {
        let arc_path = td.path().join(format!("live.{ext}"));
        let arc_file = std::fs::File::create(&arc_path).unwrap();
        let mut arc_writer = create_archive(
            arc_file,
            &CreateArchiveParams {
                format: fmt,
                method: None,
                level: Some(1),
                password: None,
                keyfile: None,
                encrypt_headers: false,
                argon2: Argon2Params::default(),
            },
        )
        .unwrap();
        arc_writer
            .add_entry(
                WriteEntryMeta {
                    archive_path: "note.txt".to_owned(),
                    is_dir: false,
                    size_hint: Some(3),
                    mtime_unix_sec: None,
                    unix_mode: Some(0o644),
                    symlink_target: None,
                    force_store: false,
                },
                &mut &b"old"[..],
                &NullProgressSink,
                &CancelToken::new(),
            )
            .unwrap();
        arc_writer
            .add_entry(
                WriteEntryMeta {
                    archive_path: "keep.txt".to_owned(),
                    is_dir: false,
                    size_hint: Some(4),
                    mtime_unix_sec: None,
                    unix_mode: Some(0o644),
                    symlink_target: None,
                    force_store: false,
                },
                &mut &b"stay"[..],
                &NullProgressSink,
                &CancelToken::new(),
            )
            .unwrap();
        arc_writer.finish(&CancelToken::new()).unwrap();

        let mut repl = HashMap::new();
        repl.insert("note.txt".to_owned(), b"updated-live!".to_vec());
        repack_archive_with_updates(
            &arc_path,
            &repl,
            &HashSet::new(),
            None,
            None,
            &CancelToken::new(),
        )
        .unwrap();

        let reopened = open_archive(
            Arc::new(LocalFileBackend::open(&arc_path).unwrap()),
            Some(&arc_path),
            None,
            None,
        )
        .unwrap();
        let dest = td.path().join(format!("repacked_{ext}"));
        let dest_sink = CapStdExtractionSink::new(&dest, ExtractionOptions::default()).unwrap();
        reopened
            .extract_entries(&[], &dest_sink, &NullProgressSink, &CancelToken::new())
            .unwrap();
        assert_eq!(
            std::fs::read(dest.join("note.txt")).unwrap(),
            b"updated-live!"
        );
        assert_eq!(std::fs::read(dest.join("keep.txt")).unwrap(), b"stay");
    }
}

struct CancellingReader {
    token: CancelToken,
}

impl std::io::Read for CancellingReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.token.cancel();
        buf[0] = 0;
        Ok(1)
    }
}

#[test]
fn sevenz_roundtrips_symlinks_force_store_and_cancellation() {
    use rsrar_core::{EntryKind, LocalFileBackend};

    let td = tempfile::tempdir().unwrap();
    let arc_path = td.path().join("sym_store.7z");
    let cancel = CancelToken::new();

    // High-entropy payload for `force_store = true` (stored via COPY instead of LZMA2).
    let mut state = 0x1234_5678_9ABC_DEF0u64;
    let mut media = Vec::with_capacity(4096);
    for _ in 0..512 {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z ^= z >> 31;
        media.extend_from_slice(&z.to_le_bytes());
    }

    {
        let file = std::fs::File::create(&arc_path).unwrap();
        let mut writer = create_archive(
            file,
            &CreateArchiveParams {
                format: ArchiveFormatId::SevenZ,
                method: None,
                level: Some(5),
                password: None,
                keyfile: None,
                encrypt_headers: false,
                argon2: Argon2Params::default(),
            },
        )
        .unwrap();
        writer
            .add_entry(
                WriteEntryMeta {
                    archive_path: "dir/target.txt".to_owned(),
                    is_dir: false,
                    size_hint: Some(11),
                    mtime_unix_sec: None,
                    unix_mode: Some(0o644),
                    symlink_target: None,
                    force_store: false,
                },
                &mut &b"hello world"[..],
                &NullProgressSink,
                &cancel,
            )
            .unwrap();
        writer
            .add_entry(
                WriteEntryMeta {
                    archive_path: "dir/media.bin".to_owned(),
                    is_dir: false,
                    size_hint: Some(media.len() as u64),
                    mtime_unix_sec: None,
                    unix_mode: Some(0o644),
                    symlink_target: None,
                    force_store: true,
                },
                &mut &media[..],
                &NullProgressSink,
                &cancel,
            )
            .unwrap();
        writer
            .add_entry(
                WriteEntryMeta {
                    archive_path: "dir/link.txt".to_owned(),
                    is_dir: false,
                    size_hint: Some(0),
                    mtime_unix_sec: None,
                    unix_mode: Some(0o120_777),
                    symlink_target: Some("target.txt".to_owned()),
                    force_store: false,
                },
                &mut &[][..],
                &NullProgressSink,
                &cancel,
            )
            .unwrap();
        writer.finish(&cancel).unwrap();
    }

    let backend = Arc::new(LocalFileBackend::open(&arc_path).unwrap());
    let reader = open_archive(backend, Some(&arc_path), None, None).unwrap();
    let mut scanned = Vec::new();
    reader
        .scan_entries(
            &mut |e| {
                scanned.push(e);
                Ok(())
            },
            &cancel,
        )
        .unwrap();
    assert!(
        scanned
            .iter()
            .any(|e| e.raw_path.as_ref() == b"dir/link.txt"
                && matches!(e.kind, EntryKind::Symlink { .. }))
    );

    let out_dir = td.path().join("extracted");
    let sink = CapStdExtractionSink::new(&out_dir, ExtractionOptions::default()).unwrap();
    let report = reader
        .extract_entries(&[], &sink, &NullProgressSink, &cancel)
        .unwrap();
    assert_eq!(report.files_extracted, 2);
    assert_eq!(
        std::fs::read(out_dir.join("dir/target.txt")).unwrap(),
        b"hello world"
    );
    assert_eq!(std::fs::read(out_dir.join("dir/media.bin")).unwrap(), media);
    #[cfg(unix)]
    {
        let link_path = out_dir.join("dir/link.txt");
        assert!(std::fs::symlink_metadata(&link_path).unwrap().is_symlink());
        assert_eq!(
            std::fs::read_link(&link_path).unwrap(),
            std::path::PathBuf::from("target.txt")
        );
    }

    // Mid-stream cancellation during 7z creation must return CoreError::Cancelled.
    let cancel_token = CancelToken::new();
    let cancel_path = td.path().join("cancelled.7z");
    let mut cancel_writer = create_archive(
        std::fs::File::create(&cancel_path).unwrap(),
        &CreateArchiveParams {
            format: ArchiveFormatId::SevenZ,
            method: None,
            level: Some(1),
            password: None,
            keyfile: None,
            encrypt_headers: false,
            argon2: Argon2Params::default(),
        },
    )
    .unwrap();
    let err = cancel_writer
        .add_entry(
            WriteEntryMeta {
                archive_path: "abort.bin".to_owned(),
                is_dir: false,
                size_hint: Some(64),
                mtime_unix_sec: None,
                unix_mode: Some(0o644),
                symlink_target: None,
                force_store: false,
            },
            &mut CancellingReader {
                token: cancel_token.clone(),
            },
            &NullProgressSink,
            &cancel_token,
        )
        .unwrap_err();
    assert!(matches!(err, rsrar_core::CoreError::Cancelled));
}
