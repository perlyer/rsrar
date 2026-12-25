#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation
)]

use std::io::Write;

use rsrar_core::{IoPriority, SmartExtractMode};
use rsrar_scheduler::{
    CompressionAdvice, TaskQueue, TaskStatus, TransactionalFile, analyze_for_compression,
    archive_stem, plan_smart_extract, shannon_entropy,
};

#[test]
fn smart_extract_handles_single_and_scattered_roots() {
    let td = tempfile::tempdir().unwrap();

    let single = plan_smart_extract(
        td.path(),
        std::path::Path::new("release.tar.zst"),
        &["proj/README.md", "proj/src/lib.rs", "__MACOSX/._README.md"],
        SmartExtractMode::Auto,
    );
    assert!(!single.created_subfolder);
    assert_eq!(single.destination, td.path());

    let scattered = plan_smart_extract(
        td.path(),
        std::path::Path::new("photos_2026.tar.zst"),
        &["a.jpg", "b.jpg", ".DS_Store"],
        SmartExtractMode::Auto,
    );
    assert!(scattered.created_subfolder);
    assert_eq!(scattered.destination, td.path().join("photos_2026"));

    assert_eq!(
        archive_stem(std::path::Path::new("dump.part01.rar")),
        "dump"
    );
    assert_eq!(
        archive_stem(std::path::Path::new("backup.7z.001")),
        "backup"
    );
}

#[test]
fn smart_compress_detects_media_executables_and_high_entropy() {
    let mut jpeg = vec![0xFFu8, 0xD8, 0xFF, 0xE0];
    jpeg.resize(256, 0x42);
    assert_eq!(
        analyze_for_compression(&jpeg, None),
        CompressionAdvice::Store
    );

    let mut elf = vec![0x7Fu8, b'E', b'L', b'F'];
    elf.resize(256, 0x00);
    assert_eq!(
        analyze_for_compression(&elf, None),
        CompressionAdvice::CompressWithBcjFilter
    );

    // Uniformly distributed bytes -> Shannon entropy ~8.0 > 7.92 -> Store!
    let high_ent: Vec<u8> = (0..4096u32).map(|i| (i % 256) as u8).collect();
    assert!(shannon_entropy(&high_ent) > 7.99);
    assert_eq!(
        analyze_for_compression(&high_ent, Some(&high_ent)),
        CompressionAdvice::Store
    );

    let text = b"fn main() { println!(\"hello\"); }\n".repeat(32);
    assert_eq!(
        analyze_for_compression(&text, None),
        CompressionAdvice::CompressNormal
    );
}

#[test]
fn transactional_file_cleans_up_on_drop_and_commits_atomically() {
    let td = tempfile::tempdir().unwrap();
    let target = td.path().join("out.zip");

    {
        let (mut f, tx) = TransactionalFile::create(&target).unwrap();
        let tmp = tx.temp_path().to_path_buf();
        f.write_all(b"partial").unwrap();
        assert!(tmp.exists());
        drop(f);
        drop(tx);
        assert!(!tmp.exists());
        assert!(!target.exists());
    }

    let (mut f, tx) = TransactionalFile::create(&target).unwrap();
    f.write_all(b"complete").unwrap();
    drop(f);
    tx.commit().unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"complete");
}

#[test]
fn task_queue_lifecycle() {
    let q = TaskQueue::new();
    let handle = q.register("extract demo.7z", 1000, IoPriority::Normal);
    q.pause(&handle.id);
    assert!(handle.cancel.is_paused());
    q.resume(&handle.id);
    assert!(!handle.cancel.is_paused());
    q.mark_completed(&handle.id);
    let snaps = q.snapshots();
    assert_eq!(snaps.len(), 1);
    assert_eq!(snaps[0].status, TaskStatus::Completed);
}
