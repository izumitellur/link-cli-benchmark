use link_cli::LinkStorage;
use std::{
    collections::BTreeSet,
    hint::black_box,
    io::{self, BufRead},
    time::Instant,
};

type Pair = [u32; 2];
#[cfg(feature = "graph3")]
use std::collections::{hash_map::Entry, HashMap};

#[cfg(feature = "graph3")]
enum PairIds {
    One(u32),
    Many(BTreeSet<u32>),
}

trait Store {
    fn put(&mut self, id: u32, pair: Pair);
    fn append(&mut self, id: u32, pair: Pair) {
        self.put(id, pair);
    }
    fn ids(&self, role: usize, endpoint: u32) -> Vec<u32>;
}
impl Store for LinkStorage {
    #[cfg(feature = "native-writes")]
    fn append(&mut self, id: u32, [s, t]: Pair) {
        assert_eq!(self.create(s, t), id);
    }
    fn put(&mut self, id: u32, [a, b]: Pair) {
        #[cfg(not(feature = "native-writes"))]
        self.ensure_created(id);
        self.update_raw(id, a, b).unwrap();
    }
    fn ids(&self, role: usize, endpoint: u32) -> Vec<u32> {
        let e = Some(endpoint);
        let s = if role == 0 { e } else { None };
        let t = if role == 1 { e } else { None };
        #[cfg(feature = "direct-ids")]
        return self.query_ids(None, s, t);
        #[cfg(not(feature = "direct-ids"))]
        self.query(None, s, t)
            .into_iter()
            .map(|row| row.index)
            .collect()
    }
}
struct Graph {
    pairs: Vec<Pair>,
    reverse: Vec<[BTreeSet<u32>; 2]>,
    #[cfg(feature = "graph3")]
    by_pair: HashMap<Pair, PairIds>,
}
impl Graph {
    #[cfg(not(feature = "graph3"))]
    fn new(n: usize) -> Self {
        Self {
            pairs: vec![[0, 0]],
            reverse: (0..=n).map(|_| Default::default()).collect(),
        }
    }
    #[cfg(feature = "graph3")]
    fn new(n: usize) -> Self {
        let (rows, endpoints) = if cfg!(feature = "reserve") {
            (n, n + 1)
        } else {
            (0, 0)
        };
        Self {
            pairs: Vec::with_capacity(rows),
            reverse: Vec::with_capacity(endpoints),
            by_pair: HashMap::with_capacity(rows),
        }
    }
}
impl Store for Graph {
    #[cfg(not(feature = "graph3"))]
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
    #[cfg(feature = "graph3")]
    fn put(&mut self, id: u32, pair: Pair) {
        let i = (id - 1) as usize;
        let max_ep = pair[0].max(pair[1]) as usize;
        if max_ep >= self.reverse.len() {
            self.reverse.resize_with(max_ep + 1, Default::default);
        }
        if i == self.pairs.len() {
            self.pairs.push(pair);
            for (role, ep) in pair.into_iter().enumerate() {
                self.reverse[ep as usize][role].insert(id);
            }
        } else {
            let old = self.pairs[i];
            if old == pair {
                return;
            }
            self.pairs[i] = pair;
            for role in 0..2 {
                if old[role] != pair[role] {
                    self.reverse[old[role] as usize][role].remove(&id);
                    self.reverse[pair[role] as usize][role].insert(id);
                }
            }
            let Entry::Occupied(mut entry) = self.by_pair.entry(old) else {
                unreachable!("missing old pair");
            };
            match entry.get_mut() {
                PairIds::One(_) => {
                    entry.remove();
                }
                PairIds::Many(ids) => {
                    ids.remove(&id);
                    if ids.len() == 1 {
                        *entry.get_mut() = PairIds::One(*ids.first().unwrap());
                    }
                }
            }
        }
        self.by_pair
            .entry(pair)
            .and_modify(|bucket| match bucket {
                PairIds::One(first) => *bucket = PairIds::Many(BTreeSet::from([*first, id])),
                PairIds::Many(ids) => {
                    ids.insert(id);
                }
            })
            .or_insert(PairIds::One(id));
    }
    fn ids(&self, role: usize, endpoint: u32) -> Vec<u32> {
        #[cfg(feature = "graph3")]
        if endpoint as usize >= self.reverse.len() {
            return Vec::new();
        }
        self.reverse[endpoint as usize][role]
            .iter()
            .copied()
            .collect()
    }
}
fn build<S: Store>(mut store: S, rows: &[Pair]) -> S {
    for (i, &p) in rows.iter().enumerate() {
        store.append(i as u32 + 1, p);
    }
    store
}
fn verify(a: &LinkStorage, b: &Graph, rows: &[Pair]) {
    #[cfg(feature = "graph3")]
    {
        let mut oracle = HashMap::<Pair, Vec<u32>>::new();
        for (i, &pair) in rows.iter().enumerate() {
            oracle.entry(pair).or_default().push(i as u32 + 1);
        }
        assert_eq!(b.by_pair.len(), oracle.len(), "distinct pair count");
        for (pair, expected) in oracle {
            let got: Vec<_> = a
                .query(None, Some(pair[0]), Some(pair[1]))
                .into_iter()
                .map(|r| r.index)
                .collect();
            assert_eq!(got, expected);
            match &b.by_pair[&pair] {
                PairIds::One(id) => assert_eq!(expected.as_slice(), &[*id], "pair={pair:?}"),
                PairIds::Many(ids) => assert!(ids.iter().eq(&expected), "pair={pair:?}"),
            }
        }
    }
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
#[cfg(feature = "counters")]
fn read_counters() -> (u64, u64) {
    extern "C" {
        fn counters(i: *mut u64, c: *mut u64) -> i32;
    }
    let (mut i, mut c) = (0, 0);
    assert_eq!(unsafe { counters(&mut i, &mut c) }, 0);
    assert!(i > 0);
    (i, c)
}
#[cfg(not(feature = "counters"))]
fn read_counters() -> (u64, u64) {
    (0, 0)
}

type Samples = [[f64; 3]; 9];
fn measure<T>(f: impl FnOnce() -> T) -> (T, [f64; 3]) {
    let (i, c) = read_counters();
    let t = Instant::now();
    let out = black_box(f());
    let ms = t.elapsed().as_secs_f64() * 1000.;
    let (end_i, end_c) = read_counters();
    (out, [ms, (end_i - i) as f64, (end_c - c) as f64])
}
fn median_per_op(samples: &Samples, field: usize, ops: usize) -> String {
    if cfg!(feature = "counters") {
        let mut counts = samples.map(|s| s[field]);
        counts.sort_by(f64::total_cmp);
        format!("{:.2}", counts[4] / ops as f64)
    } else {
        "NA".into()
    }
}
fn report(name: &str, samples: &Samples, ops: usize) {
    let mut time = samples.map(|s| s[0]);
    time.sort_by(f64::total_cmp);
    let counter = median_per_op(samples, 1, ops);
    println!(
        "{name},{:.4},{:.4},{:.4},{counter}",
        time[4], time[0], time[8]
    );
}
fn endpoint_sum(store: &dyn Store, role: usize, ep: u32) -> u64 {
    store.ids(role, ep).iter().map(|&id| id as u64).sum()
}
fn report_latency(label: &str, mut ns: Vec<u64>) {
    ns.sort_unstable();
    let percentile = |p: usize| ns[(ns.len() * p).div_ceil(100) - 1];
    println!(
        "{label},samples={},p50_ns={},p95_ns={},p99_ns={}",
        ns.len(),
        percentile(50),
        percentile(95),
        percentile(99)
    );
}
fn endpoint_latencies(
    stores: [&dyn Store; 2],
    names: [&str; 2],
    queries: &[(usize, u32)],
    expected: u64,
) {
    let mut samples: [_; 2] = std::array::from_fn(|_| Vec::with_capacity(queries.len()));
    let mut sums = [0; 2];
    let mut floor = Vec::with_capacity(queries.len());
    for (i, &(role, ep)) in queries.iter().enumerate() {
        let start = Instant::now();
        let end = Instant::now();
        floor.push((end - start).as_nanos() as u64);
        // Alternate the leading backend across complete four-query workload blocks.
        let first = (i / 4) % 2;
        for k in [first, 1 - first] {
            let store = stores[k];
            let start = Instant::now();
            let sum = black_box(endpoint_sum(store, role, ep));
            let end = Instant::now();
            samples[k].push((end - start).as_nanos() as u64);
            sums[k] += sum;
        }
    }
    assert_eq!(sums, [expected; 2]);
    report_latency("clock_floor", floor);
    for (name, sample) in names.into_iter().zip(samples) {
        report_latency(&format!("endpoint_enumeration_latency,{name}"), sample);
    }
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
    let cli = || {
        let store = LinkStorage::in_memory(false).with_indexed_lookups();
        #[cfg(feature = "reserve")]
        let store = {
            let mut store = store;
            store.reserve_links(size);
            store
        };
        store
    };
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
            .map(|&(role, ep)| endpoint_sum(store, role, ep))
            .sum::<u64>()
    };
    let edits_run = |store: &mut dyn Store| {
        for &(id, p) in &edits {
            store.put(id, p);
        }
    };
    let expected = query(&a);
    assert_eq!(expected, query(&b));
    let mut q = [[[0.; 3]; 9]; 2];
    let mut w = q;
    let mut builds = q;
    for rep in 0..9 {
        for offset in 0..2 {
            let k = (rep + offset) % 2;
            q[k][rep] =
                measure(|| assert_eq!(expected, black_box(query(if k == 0 { &a } else { &b })))).1;
            if k == 0 {
                let (fresh, stats) = measure(|| build(cli(), &rows));
                builds[k][rep] = stats;
                a = fresh;
                w[k][rep] = measure(|| edits_run(&mut a)).1;
            } else {
                let (fresh, stats) = measure(|| build(graph(), &rows));
                builds[k][rep] = stats;
                b = fresh;
                w[k][rep] = measure(|| edits_run(&mut b)).1;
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
    println!("backend,workload,median_ms,min_ms,max_ms,instructions_per_op");
    let graph_name = if cfg!(feature = "graph3") {
        "indexed-graph3"
    } else {
        "indexed-graph"
    };
    let names = ["link-cli", graph_name];
    let mut cycles = Vec::new();
    let build_name = format!("build_{size}");
    for (k, name) in names.iter().enumerate() {
        for (workload, samples, ops) in [
            (build_name.as_str(), &builds[k], size),
            ("enumerate_100000", &q[k], queries.len()),
            ("update_10000", &w[k], edits.len()),
        ] {
            report(&format!("{name},{workload}"), samples, ops);
            cycles.push(format!(
                "median_cycles_per_op,{name},{workload},{}",
                median_per_op(samples, 2, ops)
            ));
        }
    }
    for line in cycles {
        println!("{line}");
    }
    endpoint_latencies([&a, &b], names, &queries, expected);
}
