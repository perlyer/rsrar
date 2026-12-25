use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use rsrar_vfs::{ArchiveIndex, FilterMode, SortField, SortSpec, encode_viewport_packet};
use std::hint::black_box;

fn bench_arena(c: &mut Criterion) {
    let mut group = c.benchmark_group("archive_index_250k");
    group.throughput(Throughput::Elements(250_000));
    let index = ArchiveIndex::generate_synthetic(250_000);
    let view = index.query_view(
        1,
        &FilterMode::None,
        SortSpec {
            field: SortField::Name,
            ascending: true,
        },
    );

    group.bench_function("encode_viewport_120_rows", |b| {
        b.iter(|| black_box(encode_viewport_packet(&index, &view, 0, 120)));
    });
    group.bench_function("parallel_fuzzy_filter", |b| {
        b.iter(|| black_box(index.filter_fuzzy_parallel("file_01234")));
    });
    group.finish();
}

criterion_group!(benches, bench_arena);
criterion_main!(benches);
