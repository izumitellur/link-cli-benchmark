use link_cli::LinkStorage;
use std::{
    collections::BTreeSet,
    hint::black_box,
    io::{self, BufRead},
    time::Instant,
};

type Pair = [u32; 2];
trait Store {
    fn put(&mut self, id: u32, pair: Pair);
    fn ids(&self, role: usize, endpoint: u32) -> Vec<u32>;
}
impl Store for LinkStorage {
    fn put(&mut self, id: u32, [a, b]: Pair) {
        self.ensure_created(id);
        self.update_raw(id, a, b).unwrap();
    }
    fn ids(&self, role: usize, endpoint: u32) -> Vec<u32> {
        let e = Some(endpoint);
        self.query(
            None,
            if role == 0 { e } else { None },
            if role == 1 { e } else { None },
        )
        .into_iter()
        .map(|row| row.index)
        .collect()
    }
}
struct Graph {
    pairs: Vec<Pair>,
    reverse: Vec<[BTreeSet<u32>; 2]>,
}
impl Graph {
    fn new(n: usize) -> Self {
        Self {
            pairs: vec![[0, 0]],
            reverse: (0..=n).map(|_| Default::default()).collect(),
        }
    }
}
impl Store for Graph {
    fn put(&mut self, id: u32, pair: Pair) {
        let i = id as usize;
        if i == self.pairs.len() {
            self.pairs.push(pair);
        } else {
            for role in 0..2 {
                self.reverse[self.pairs[i][role] as usize][role].remove(&id);
            }
            self.pairs[i] = pair;
        }
        for role in 0..2 {
            self.reverse[pair[role] as usize][role].insert(id);
        }
    }
    fn ids(&self, role: usize, endpoint: u32) -> Vec<u32> {
        self.reverse[endpoint as usize][role]
            .iter()
            .copied()
            .collect()
    }
}
fn build<S: Store>(mut store: S, rows: &[Pair]) -> S {
    for (i, &p) in rows.iter().enumerate() {
        store.put(i as u32 + 1, p);
    }
    store
}
fn verify(a: &impl Store, b: &impl Store, rows: &[Pair]) {
    for role in 0..2 {
        let mut oracle = vec![Vec::new(); rows.len() + 1];
        for (i, p) in rows.iter().enumerate() {
            oracle[p[role] as usize].push(i as u32 + 1);
        }
        for (ep, expected) in oracle.into_iter().enumerate().skip(1) {
            for mut ids in [a.ids(role, ep as u32), b.ids(role, ep as u32)] {
                ids.sort_unstable();
                assert_eq!(ids, expected, "role={role}, endpoint={ep}");
            }
        }
    }
}
fn elapsed(f: impl FnOnce()) -> f64 {
    let t = Instant::now();
    f();
    t.elapsed().as_secs_f64() * 1000.
}
fn report(name: &str, samples: &mut [f64]) {
    samples.sort_by(f64::total_cmp);
    println!(
        "{name},{:.4},{:.4},{:.4}",
        samples[samples.len() / 2],
        samples[0],
        samples[samples.len() - 1]
    );
}
fn main() {
    let mut edges = Vec::new();
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let mut f = line.split_whitespace();
        edges.push([
            f.next().unwrap().parse::<u32>().unwrap() + 1,
            f.next().unwrap().parse::<u32>().unwrap() + 1,
        ]);
    }
    let n = edges.iter().flatten().copied().max().unwrap();
    let m = edges.len() as u32;
    let mut rows: Vec<_> = (1..=n).map(|i| [i, i]).collect();
    rows.extend(edges);
    // Add a distinct metadata link referencing each original edge and its source.
    for i in 0..m {
        rows.push([n + i + 1, rows[(n + i) as usize][0]]);
    }
    let size = rows.len();
    let cli = || LinkStorage::in_memory(false).with_indexed_lookups();
    let graph = || Graph::new(size);
    let mut a = build(cli(), &rows);
    let mut b = build(graph(), &rows);
    verify(&a, &b, &rows);
    let mut seed = 733u64;
    let mut rand = |max: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % max as u64) as u32 + 1
    };
    let queries: Vec<_> = (0..100_000)
        .map(|i| (i % 2, rand(if i % 4 < 2 { n } else { n + m })))
        .collect();
    let edits: Vec<_> = (0..10_000)
        .map(|_| (n + rand(m), [rand(n), rand(n)]))
        .collect();
    let query = |store: &dyn Store| {
        queries
            .iter()
            .map(|&(role, ep)| store.ids(role, ep).iter().map(|&id| id as u64).sum::<u64>())
            .sum::<u64>()
    };
    let edits_run = |store: &mut dyn Store| {
        for &(id, p) in &edits {
            store.put(id, p);
        }
    };
    let expected = query(&a);
    assert_eq!(expected, query(&b));
    let mut q = [[0.; 9]; 2];
    let mut w = q;
    let mut builds = q;
    for rep in 0..9 {
        for offset in 0..2 {
            let k = (rep + offset) % 2;
            q[k][rep] =
                elapsed(|| assert_eq!(expected, black_box(query(if k == 0 { &a } else { &b }))));
            if k == 0 {
                let t = Instant::now();
                let fresh = black_box(build(cli(), &rows));
                builds[k][rep] = t.elapsed().as_secs_f64() * 1000.;
                a = fresh;
                w[k][rep] = elapsed(|| edits_run(&mut a));
            } else {
                let t = Instant::now();
                let fresh = black_box(build(graph(), &rows));
                builds[k][rep] = t.elapsed().as_secs_f64() * 1000.;
                b = fresh;
                w[k][rep] = elapsed(|| edits_run(&mut b));
            }
        }
        if rep == 0 {
            let mut changed = rows.clone();
            for &(id, p) in &edits {
                changed[id as usize - 1] = p;
            }
            verify(&a, &b, &changed);
        }
        a = build(cli(), &rows);
        b = build(graph(), &rows);
    }
    println!(
        "nodes_with_placeholders={n},original_edges={m},metadata_links={m},checksum={expected}"
    );
    println!("backend,workload,median_ms,min_ms,max_ms");
    for (k, name) in ["link-cli", "indexed-graph"].iter().enumerate() {
        report(&format!("{name},build_{size}"), &mut builds[k]);
        report(&format!("{name},enumerate_100000"), &mut q[k]);
        report(&format!("{name},update_10000"), &mut w[k]);
    }
}
