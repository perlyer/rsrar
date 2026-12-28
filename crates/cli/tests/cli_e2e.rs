#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::process::Command;

use clap::Parser;
use proptest::prelude::*;
use rsrar_cli::{Cli, serialize_plan_to_string, serialize_plan_to_tokens};
use rsrar_core::{
    ArchiveFormatId, CompressOpts, CompressionMethod, ExtractOpts, IoPriority, OperationKind,
    OperationPlan, OverwritePolicy, SandboxMode, SecretSource, ShellDialect, SmartExtractMode,
};

fn cli_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_rsrar"))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]
    #[test]
    fn extract_plan_roundtrips_through_cli_serializer(
        strip in 0u32..5,
        threads in 0u32..16,
        smart in prop_oneof![Just(SmartExtractMode::Auto), Just(SmartExtractMode::Always), Just(SmartExtractMode::Never)],
        overwrite in prop_oneof![
            Just(OverwritePolicy::Prompt),
            Just(OverwritePolicy::Always),
            Just(OverwritePolicy::Skip),
            Just(OverwritePolicy::Rename),
            Just(OverwritePolicy::Newer),
            Just(OverwritePolicy::Fail),
        ],
        sandbox in prop_oneof![Just(SandboxMode::Auto), Just(SandboxMode::Always), Just(SandboxMode::Strict)],
        prio in prop_oneof![Just(IoPriority::Idle), Just(IoPriority::Low), Just(IoPriority::Normal), Just(IoPriority::High)],
        trash in any::<bool>(),
        motw in any::<bool>(),
        skip_junk in any::<bool>(),
        unsafe_links in any::<bool>(),
    ) {
        let plan = OperationPlan {
            operation: OperationKind::Extract {
                archives: vec![PathBuf::from("archive.tar.zst")],
                inner_paths: vec!["src/**/*.rs".to_owned()],
                options: ExtractOpts {
                    output_dir: PathBuf::from("./out"),
                    smart_extract: smart,
                    strip_components: strip,
                    overwrite,
                    include_globs: vec!["*.rs".to_owned()],
                    exclude_globs: vec!["*.tmp".to_owned()],
                    threads,
                    limit_mem_bytes: Some(512 * 1024 * 1024),
                    limit_io_bps: Some(50 * 1024 * 1024),
                    encoding: Some("cp866".to_owned()),
                    secret_source: SecretSource::Stdin,
                    keyfile: Some(PathBuf::from("k.key")),
                    sandbox,
                    preserve_motw: motw,
                    trash_source: trash,
                    skip_os_junk: skip_junk,
                    allow_unsafe_links: unsafe_links,
                    io_priority: prio,
                },
            },
        };
        let tokens = serialize_plan_to_tokens(&plan);
        let parsed = Cli::try_parse_from(&tokens).unwrap();
        assert_eq!(parsed.into_operation_plan().unwrap(), plan);

        let rendered_posix = serialize_plan_to_string(&plan, ShellDialect::Posix);
        assert!(!rendered_posix.contains("--password "));
        assert!(rendered_posix.contains("--password-stdin"));
    }

    #[test]
    fn compress_plan_roundtrips_through_cli_serializer(
        level in 0u8..=22,
        threads in 0u32..16,
        smart_compress in any::<bool>(),
        gitignore in any::<bool>(),
        include_hidden in any::<bool>(),
        encrypt in any::<bool>(),
        encrypt_headers in any::<bool>(),
        preserve_symlinks in any::<bool>(),
        preserve_permissions in any::<bool>(),
        trash_source in any::<bool>(),
        fmt in prop_oneof![
            Just(ArchiveFormatId::Zip),
            Just(ArchiveFormatId::SevenZ),
            Just(ArchiveFormatId::Tar),
            Just(ArchiveFormatId::Gzip),
            Just(ArchiveFormatId::Zstd),
            Just(ArchiveFormatId::Xz),
            Just(ArchiveFormatId::Bzip2),
            Just(ArchiveFormatId::Lz4),
            Just(ArchiveFormatId::Brotli),
            Just(ArchiveFormatId::TarGzip),
            Just(ArchiveFormatId::TarZstd),
            Just(ArchiveFormatId::TarXz),
            Just(ArchiveFormatId::TarBzip2),
            Just(ArchiveFormatId::TarLz4),
            Just(ArchiveFormatId::TarBrotli),
            Just(ArchiveFormatId::RsrarVault),
            Just(ArchiveFormatId::TarZstdRsrar),
            Just(ArchiveFormatId::TarGzipRsrar),
        ],
        method in prop_oneof![Just(None), Just(Some(CompressionMethod::Zstd)), Just(Some(CompressionMethod::Lzma2)), Just(Some(CompressionMethod::Store))],
    ) {
        let plan = OperationPlan {
            operation: OperationKind::Compress {
                inputs: vec![PathBuf::from("src")],
                output: PathBuf::from("out.archive"),
                options: CompressOpts {
                    format: Some(fmt),
                    level: Some(level),
                    method,
                    dict_bytes: Some(64 * 1024 * 1024),
                    solid_bytes: Some(128 * 1024 * 1024),
                    split_bytes: Some(100 * 1024 * 1024),
                    smart_compress,
                    respect_gitignore: gitignore,
                    include_hidden,
                    include_globs: vec!["*.rs".to_owned()],
                    exclude_globs: vec!["target/**".to_owned()],
                    threads,
                    limit_mem_bytes: Some(512 * 1024 * 1024),
                    limit_io_bps: Some(64 * 1024 * 1024),
                    encrypt,
                    encrypt_headers,
                    secret_source: if encrypt { SecretSource::Stdin } else { SecretSource::None },
                    keyfile: Some(PathBuf::from("key.bin")),
                    preserve_symlinks,
                    preserve_permissions,
                    trash_source,
                    comment: Some("backup snapshot".to_owned()),
                    io_priority: IoPriority::Low,
                },
            },
        };
        let tokens = serialize_plan_to_tokens(&plan);
        let parsed = Cli::try_parse_from(&tokens).unwrap();
        assert_eq!(parsed.into_operation_plan().unwrap(), plan);
    }
}

#[test]
fn cli_rejects_plaintext_password_flag() {
    let out = Command::new(cli_bin())
        .args(["list", "--password", "secret123", "foo.zip"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn cli_e2e_compress_list_cat_test_extract_diff_ndjson() {
    let td = tempfile::tempdir().unwrap();
    let src_dir = td.path().join("proj");
    std::fs::create_dir_all(&src_dir).unwrap();
    std::fs::write(src_dir.join("hello.txt"), b"hello rsrar cli!\n").unwrap();
    std::fs::write(src_dir.join("second.txt"), b"data line\n").unwrap();

    let arc_zst = td.path().join("backup.tar.zst");
    let st = Command::new(cli_bin())
        .args([
            "compress",
            "-q",
            arc_zst.to_str().unwrap(),
            src_dir.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(st.success());

    // List JSON
    let list_out = Command::new(cli_bin())
        .args(["--json", "list", arc_zst.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(list_out.status.success());
    let listed: serde_json::Value = serde_json::from_slice(&list_out.stdout).unwrap();
    assert!(listed.as_array().unwrap().len() >= 2);

    // Test integrity
    let t_out = Command::new(cli_bin())
        .args(["test", "-q", arc_zst.to_str().unwrap()])
        .status()
        .unwrap();
    assert!(t_out.success());

    // Extract with NDJSON
    let ext_dir = td.path().join("ext");
    let x_out = Command::new(cli_bin())
        .args([
            "--ndjson",
            "extract",
            "-d",
            ext_dir.to_str().unwrap(),
            arc_zst.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(x_out.status.success());
    let ndjson_str = String::from_utf8_lossy(&x_out.stdout);
    let lines: Vec<&str> = ndjson_str.lines().collect();
    assert!(lines.len() >= 2);
    for l in lines {
        let _: serde_json::Value = serde_json::from_str(l).unwrap();
    }
    assert_eq!(
        std::fs::read(ext_dir.join("proj/hello.txt")).unwrap(),
        b"hello rsrar cli!\n"
    );

    // Diff identical archives -> exit 0
    let arc_zst2 = td.path().join("backup2.tar.zst");
    std::fs::copy(&arc_zst, &arc_zst2).unwrap();
    let d_out = Command::new(cli_bin())
        .args([
            "diff",
            arc_zst.to_str().unwrap(),
            arc_zst2.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(d_out.status.code(), Some(0));

    // Completions
    let c_out = Command::new(cli_bin())
        .args(["completions", "zsh", "--alias", "rr"])
        .output()
        .unwrap();
    assert!(c_out.status.success());
    assert_ne!(c_out.stdout.len(), 0);

    // Config & distro-packaged update gate (ADR 0006)
    let cfg_out = Command::new(cli_bin())
        .args(["--json", "config", "show"])
        .output()
        .unwrap();
    assert!(cfg_out.status.success());
    let cfg_json: serde_json::Value = serde_json::from_slice(&cfg_out.stdout).unwrap();
    assert_eq!(cfg_json["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(cfg_json["repository"], "https://github.com/perlyer/rsrar");

    let distro_upd = Command::new(cli_bin())
        .env("RSRAR_PACKAGED_BY_DISTRO", "1")
        .args(["--json", "update"])
        .output()
        .unwrap();
    assert!(distro_upd.status.success());
    let upd_json: serde_json::Value = serde_json::from_slice(&distro_upd.stdout).unwrap();
    assert_eq!(upd_json["status"], "managed_by_distro");
}

#[test]
fn cli_split_multivolume_roundtrip() {
    let td = tempfile::tempdir().unwrap();
    let src_file = td.path().join("big.bin");
    // Generate high-entropy incompressible bytes using splitmix64 so Zstd spans multiple 4 KiB volumes.
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut noise = Vec::with_capacity(16_384);
    for _ in 0..2048 {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        noise.extend_from_slice(&z.to_le_bytes());
    }
    std::fs::write(&src_file, &noise).unwrap();

    let base = td.path().join("split.tar.zst");
    let st = Command::new(cli_bin())
        .args([
            "compress",
            "-q",
            "--split",
            "4K",
            base.to_str().unwrap(),
            src_file.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(st.success());
    let part1 = td.path().join("split.tar.zst.001");
    let part2 = td.path().join("split.tar.zst.002");
    assert!(part1.is_file());
    assert!(part2.is_file());

    let out_dir = td.path().join("split_out");
    let ex = Command::new(cli_bin())
        .args([
            "extract",
            "-q",
            "-d",
            out_dir.to_str().unwrap(),
            part1.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(ex.success());
    assert_eq!(std::fs::read(out_dir.join("big.bin")).unwrap(), noise);
}

#[test]
fn serializer_guards_leading_dash_extract_and_cmd_quoting() {
    use rsrar_cli::quote_arg;

    let plan = OperationPlan {
        operation: OperationKind::Extract {
            archives: vec![PathBuf::from("-weird.zip")],
            inner_paths: vec!["a.txt".to_owned()],
            options: ExtractOpts::default(),
        },
    };
    let tokens = serialize_plan_to_tokens(&plan);
    assert!(tokens.contains(&"./-weird.zip".to_owned()));
    let parsed = Cli::try_parse_from(&tokens).unwrap();
    assert_eq!(
        parsed.into_operation_plan().unwrap(),
        OperationPlan {
            operation: OperationKind::Extract {
                archives: vec![PathBuf::from("./-weird.zip")],
                inner_paths: vec!["a.txt".to_owned()],
                options: ExtractOpts::default(),
            },
        }
    );

    // Windows Cmd quoting: quote '=', double '%', double trailing backslashes & escape '"'
    assert_eq!(quote_arg("a=b", ShellDialect::Cmd), "\"a=b\"");
    assert_eq!(quote_arg("100%", ShellDialect::Cmd), "\"100%%\"");
    assert_eq!(
        quote_arg(r"C:\dir with space\", ShellDialect::Cmd),
        r#""C:\dir with space\\""#
    );
    assert_eq!(
        quote_arg(r#"say \"hi\""#, ShellDialect::Cmd),
        r#""say \\\"hi\\\"""#
    );

    // Clap rejects invalid size/format/method flags at parse time
    assert!(Cli::try_parse_from(["rsrar", "extract", "--limit-mem", "bogus", "a.zip"]).is_err());
    assert!(Cli::try_parse_from(["rsrar", "compress", "-f", "nope", "a.zip", "src"]).is_err());
    assert!(Cli::try_parse_from(["rsrar", "compress", "-m", "bogus", "a.zip", "src"]).is_err());
}
