#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use rsrar_worker_sandbox::{WorkerClient, WorkerRequest, WorkerResponse};

#[test]
fn worker_sandbox_blocks_write_and_network() {
    let td = tempfile::tempdir().unwrap();
    let forbidden = td.path().join("escaped.txt");

    let mut client =
        WorkerClient::spawn_with_bin(Path::new(env!("CARGO_BIN_EXE_rsrar-worker")), None).unwrap();
    let pong = client.call(&WorkerRequest::Ping).unwrap();
    match pong {
        WorkerResponse::Pong {
            sandbox_active,
            platform,
        } => {
            #[cfg(target_os = "macos")]
            assert!(sandbox_active, "macOS Seatbelt should be active");
            #[cfg(not(target_os = "macos"))]
            let _ = sandbox_active;
            assert_eq!(platform, std::env::consts::OS);
        }
        other => panic!("unexpected ping response: {other:?}"),
    }

    let (write_blocked, network_blocked) = client.verify_sandbox_isolation(&forbidden).unwrap();
    #[cfg(target_os = "macos")]
    {
        assert!(write_blocked, "Seatbelt must block arbitrary file writes");
        assert!(network_blocked, "Seatbelt must block outbound TCP");
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (write_blocked, network_blocked);

    assert!(!forbidden.exists());
    client.shutdown();
}
