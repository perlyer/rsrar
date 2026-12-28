//! `xtask` automation: reproducible benchmark corpora `C1..C4` and release checks.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("prepare-corpora") => {
            let out_dir = args
                .get(1)
                .map_or_else(|| PathBuf::from("tests/benchmarks/corpora"), PathBuf::from);
            if let Err(e) = prepare_corpora(&out_dir) {
                eprintln!("prepare-corpora failed: {e}");
                std::process::exit(1);
            }
        }
        Some("checksums") => {
            let (Some(file), Some(target)) = (args.get(1), args.get(2)) else {
                eprintln!("Usage: cargo run -p xtask -- checksums <ASSET_FILE> <TARGET>");
                std::process::exit(2);
            };
            if let Err(e) = write_release_checksums(Path::new(file), target) {
                eprintln!("checksums failed: {e}");
                std::process::exit(1);
            }
        }
        Some("-h" | "--help") => {
            println!(
                "Usage: cargo run -p xtask -- <prepare-corpora [OUT_DIR] | checksums <FILE> <TARGET>>"
            );
        }
        _ => {
            eprintln!(
                "Usage: cargo run -p xtask -- <prepare-corpora [OUT_DIR] | checksums <FILE> <TARGET>>"
            );
            std::process::exit(2);
        }
    }
}

fn write_release_checksums(asset: &Path, target: &str) -> std::io::Result<()> {
    use sha2::{Digest, Sha256};
    use std::io::Read;

    let mut file = std::fs::File::open(asset)?;
    let name = asset
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("artifact");
    let mut sha = Sha256::new();
    let mut b3 = blake3::Hasher::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if let Some(chunk) = buf.get(..n) {
            sha.update(chunk);
            b3.update(chunk);
        }
    }
    let sha_hex: String = sha
        .finalize()
        .iter()
        .fold(String::with_capacity(64), |mut acc, b| {
            use std::fmt::Write;
            let _ = write!(acc, "{b:02x}");
            acc
        });
    let b3_hex = b3.finalize().to_hex();

    std::fs::write(
        format!("SHA256SUMS-{target}.txt"),
        format!("{sha_hex}  {name}\n"),
    )?;
    std::fs::write(
        format!("BLAKE3SUMS-{target}.txt"),
        format!("{b3_hex}  {name}\n"),
    )?;
    Ok(())
}

fn next_lcg(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state
}

fn prepare_corpora(out_dir: &Path) -> std::io::Result<()> {
    let mut seed = 0x2026_1225_u64;
    for (dir, count, size) in [
        ("C1-SourceCode-sample", 64usize, 4096usize),
        ("C2-MixedOffice-sample", 16, 8192),
        ("C3-CompressedMedia-sample", 12, 16_384),
        ("C4-TinyFiles-sample", 200, 512),
    ] {
        let p = out_dir.join(dir);
        std::fs::create_dir_all(&p)?;
        for i in 0..count {
            let mut buf = Vec::with_capacity(size);
            if dir.starts_with("C3") {
                buf.extend_from_slice(b"\xFF\xD8\xFF\xE0");
                while buf.len() < size {
                    buf.push(u8::try_from(next_lcg(&mut seed) & 0xFF).unwrap_or(0));
                }
            } else {
                let line = b"fn sample_item() { let x = 42; println!(\"{x}\"); }\n";
                while buf.len() < size {
                    buf.extend_from_slice(line);
                }
                buf.truncate(size);
            }
            std::fs::write(p.join(format!("item_{i:04}.dat")), buf)?;
        }
    }
    println!(
        "Prepared deterministic corpora samples in {}",
        out_dir.display()
    );
    Ok(())
}
