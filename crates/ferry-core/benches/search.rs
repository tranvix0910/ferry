use criterion::{Criterion, criterion_group, criterion_main};
use ferry_core::inventory::search::{SearchIndex, fake_hosts};

fn bench(c: &mut Criterion) {
    for n in [5_000, 20_000] {
        let hosts = fake_hosts(n);
        let recent: Vec<_> = hosts.iter().step_by(97).take(20).map(|h| h.id.clone()).collect();
        let mut idx = SearchIndex::new(&hosts, &recent);
        for q in ["w", "dbprod", "10.0.1", "team-3 staging"] {
            c.bench_function(&format!("search {n} hosts {q:?}"), |b| {
                b.iter(|| idx.search(std::hint::black_box(q), 50))
            });
        }
    }
}

criterion_group!(benches, bench);
criterion_main!(benches);
