//! Virtual filesystem crate: 48-byte SoA `ArchiveIndex` (2M+ entries), `"RSRV"` binary IPC,
//! cascade encoding detector, HTTP/S3 Range backend, in-archive content search, and Linux FUSE hook.

#![deny(unsafe_code)]

pub mod arena;
pub mod encoding;
pub mod fuse_mount;
pub mod remote;
pub mod search;
pub mod viewport;

pub use arena::{
    ArchiveIndex, BreadcrumbNode, FLAG_DIR, FLAG_ENCRYPTED, FLAG_SOLID, FLAG_SYMLINK,
    FLAG_SYNTHETIC, FLAG_UTF8, FilterMode, FolderTreeNode, NONE_NODE, NodeRecord, SortField,
    SortSpec,
};
pub use encoding::{
    EncodingId, EncodingPreviewItem, build_encoding_previews, decode_name, detect_encoding,
};
pub use fuse_mount::{
    FuseGraceTracker, FuseMountConfig, VirtualDragEntry, build_uri_list, is_fuse_available,
};
pub use remote::{
    COALESCE_GAP_BYTES, CachedRangeBackend, DEFAULT_CACHE_PAGES, REMOTE_PAGE_SIZE, S3Credentials,
    SparseDiskPageCache, coalesce_ranges, parse_s3_uri, sign_s3_v4_request,
};
pub use search::{ContentSearchHit, ContentSearchQuery, search_archive_contents};
pub use viewport::{
    DecodedViewportPacket, DecodedViewportRow, RSRV_HEADER_LEN, RSRV_MAGIC, RSRV_ROW_FIXED_LEN,
    compute_view_totals, decode_viewport_packet, encode_viewport_packet,
    encode_viewport_packet_with_totals,
};
