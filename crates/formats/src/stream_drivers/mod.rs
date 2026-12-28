//! Pure-Rust streaming codecs (Gzip/`zlib-rs`, Zstd `mzstd`/`ruzstd`, XZ/LZMA, BZip2, LZ4,
//! Brotli `mbrotli`) and single-pass chained `.tar.*` / `.rsrar` pipelines.

pub(crate) mod adapters;
mod codecs;
mod single_stream;
mod tar_chain;

pub use adapters::{BackendReadSeek, ChannelPipeWriter};
pub use codecs::{format_outer_codec, open_brotli_decoder, open_stream_decoder, open_zstd_decoder};
pub use single_stream::{SingleStreamReader, SingleStreamWriter};
pub use tar_chain::{TarChainReader, create_tar_chain_writer};
