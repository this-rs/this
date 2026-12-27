//! Exercise the wire format independently of the read-only preview.
use super::*;
use crate::{Job, Preview, preview_eight, tick_observe};
use std::io::{self, BufWriter, Write};

fn independent(n: u16, horizon: u8, suffix: &str) -> Spec {
    let name = |kind, i| format!("{kind}{i}{suffix}");
    Spec {
        revision: 0,
        horizon,
        capacities: (0..n).map(|p| (name('p', p), 1)).collect(),
        jobs: (0..n)
            .map(|j| Job {
                id: name('j', j),
                port: name('p', j),
                arrival: 0,
                duration: 1,
                reward: j + 1,
            })
            .collect(),
    }
}

fn store(s: &Spec) -> AtomicUnit {
    AtomicUnit {
        revision: s.revision,
        receipts: vec![],
    }
}

// The commit path of #608. Use the same binary and the same observer on both sides.
fn baseline(s: &Spec, p: &CompactPlan, store: &mut AtomicUnit) -> Result<Receipt, Refusal> {
    check_origin(s, store, p.revision, &p.before)?;
    let candidate = p
        .selected
        .and_then(|i| p.candidate(i))
        .ok_or(Refusal::NoAction)?;
    finish_commit(s, &p.before, p, candidate, store, tick_observe)
}

// Compare the entire stream to the public wire representation. Only the reference
// needs a full byte buffer. This also catches incorrect order or trailing bytes.
struct Compare<'a>(&'a [u8]);
impl Write for Compare<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0 = self.0.strip_prefix(data).expect("JSON streams differ");
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn compare(s: &Spec, p: &CompactPlan) -> usize {
    let reference = serde_json::to_vec(p).unwrap();
    let mut output = BufWriter::new(Compare(&reference));
    p.write_json(&mut output).unwrap();
    assert!(output.get_ref().0.is_empty());
    let mut before = store(s);
    let mut after = store(s);
    assert_eq!(
        baseline(s, p, &mut before),
        commit_compact_with(s, p, &mut after, tick_observe)
    );
    assert_eq!(before.receipts, after.receipts);
    assert_eq!(before.revision, after.revision);
    reference.len()
}

#[test]
fn json_threshold_and_short_writes() {
    for h in [6, 7, 8] {
        let s = independent(3, h, "\t\n\\\"🌱");
        let p = generate_compact(&s).unwrap();
        assert_eq!(p.len(), (h as usize + 1).pow(3));
        compare(&s, &p);
        // A fixed-size sink must not report a successful partial write.
        let mut bytes = [0u8; 511];
        assert!(p.write_json(&mut bytes[..]).unwrap_err().is_io());
    }
}

#[test]
fn adjacent_plan_sizes_preserve_json_and_choice() {
    // At horizon 9, jobs A and B share a port and cannot start together.
    // C is independent. Count abstention as an option for each job.
    for (arrivals, count) in [([2, 0, 3], 511), ([3, 0, 2], 512), ([3, 1, 1], 513)] {
        let mut s = independent(3, 9, "");
        s.jobs[1].port = s.jobs[0].port.clone();
        for (job, arrival) in s.jobs.iter_mut().zip(arrivals) {
            job.arrival = arrival;
        }
        let plan = generate_compact(&s).unwrap();
        assert_eq!(plan.len(), count);
        compare(&s, &plan);
        let preview = preview_eight(&s).unwrap();
        assert_eq!(preview.total, count);
        assert_eq!(preview.candidates, plan.iter().take(8).collect::<Vec<_>>());
        assert_eq!(plan.selected(), Some(0));
    }
}

#[test]
fn json_reports_deferred_write_failures() {
    for s in [independent(1, 1, ""), independent(3, 8, "")] {
        let plan = generate_compact(&s).unwrap();
        // Keep the entire document buffered. Only draining the buffer
        // attempts a write to the empty slice, which has no space.
        let capacity = serde_json::to_vec(&plan).unwrap().len() + 1;
        let mut sink = [];
        let writer = BufWriter::with_capacity(capacity, &mut sink[..]);
        let error = plan.write_json(writer).unwrap_err();
        assert_eq!(error.io_error_kind(), Some(io::ErrorKind::WriteZero));
    }
}

#[test]
fn json_reports_flush_failures_after_writing_all_bytes() {
    struct FailsOnFlush(Vec<u8>);
    impl Write for FailsOnFlush {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.0.extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }

    for s in [independent(1, 1, ""), independent(3, 8, "")] {
        let plan = generate_compact(&s).unwrap();
        let mut writer = FailsOnFlush(Vec::new());
        let error = plan.write_json(&mut writer).unwrap_err();
        assert_eq!(error.io_error_kind(), Some(io::ErrorKind::BrokenPipe));
        assert_eq!(writer.0, serde_json::to_vec(&plan).unwrap());
    }
}

fn shared() -> Spec {
    let mut s = independent(4, 4, "");
    s.capacities = [("a".into(), 3), ("z".into(), 3), ("unused".into(), 2)].into();
    s.jobs = [
        "é".repeat(32),
        "β".into(),
        "α".into(),
        "q\n".into(),
        "a\0".into(),
        "e\u{301}".into(),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, id)| Job {
        id,
        port: if i < 3 { "a" } else { "z" }.into(),
        arrival: 0,
        duration: 1,
        reward: u16::MAX,
    })
    .collect();
    s
}

#[test]
fn equally_ranked_subsets_and_different_peaks() {
    let mut s = shared();
    let p = generate_compact(&s).unwrap();
    assert_eq!(p.len(), 15625);
    s.jobs.reverse();
    compare(&s, &p);
    for j in &mut s.jobs {
        j.reward = 0;
    }
    let p = generate_compact(&s).unwrap();
    assert_eq!(p.selected(), None);
    compare(&s, &p);
}

// Deterministic corpus including port contention, unused keys, escaped strings,
// high rewards, no action and revision exhaustion. Never requires an external generator.
#[test]
fn json_corpus() {
    let mut state = 27_122_026u64;
    let mut pick = |limit: u8| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((state >> 32) % u64::from(limit)) as u8
    };
    let mut cached = 0;
    let mut bytes = 0;
    for i in 0..400 {
        let mut s = independent(4, 3 + pick(4), if i % 2 == 0 { "\"\\\r\n\0é" } else { "" });
        s.revision = if i % 17 == 0 { u64::MAX } else { i };
        for cap in s.capacities.values_mut() {
            *cap = 1 + pick(3);
        }
        let ports: Vec<_> = s.capacities.keys().cloned().collect();
        for j in &mut s.jobs {
            j.port = ports[pick(4) as usize].clone();
            j.reward = if i % 11 == 0 { 0 } else { u16::from(pick(3)) };
            if i % 3 != 0 {
                j.arrival = pick(s.horizon + 1);
                j.duration = 1 + pick(3);
            }
        }
        let p = generate_compact(&s).unwrap();
        cached += usize::from(p.len() >= json::REUSE_FROM);
        if i % 2 == 0 {
            s.jobs.reverse();
        }
        bytes += compare(&s, &p);
    }
    assert!(cached >= 50);
    println!("corpus 400, large {cached}, bytes {bytes}");
}

fn page(s: &Spec, fast: bool) -> Preview {
    if fast {
        return preview_eight(s).unwrap();
    }
    let p = generate_compact(s).unwrap();
    Preview {
        total: p.len(),
        candidates: p.iter().take(8).collect(),
    }
}

fn commit(s: &Spec, fast: bool) -> Receipt {
    let p = generate_compact(s).unwrap();
    let mut unit = store(s);
    if fast {
        commit_compact_with(s, &p, &mut unit, tick_observe)
    } else {
        baseline(s, &p, &mut unit)
    }
    .unwrap()
}

fn measure<T>(op: impl Fn(bool) -> T, fast: bool, repeats: u32) -> u128 {
    let start = std::time::Instant::now();
    for _ in 0..repeats {
        std::hint::black_box(op(std::hint::black_box(fast)));
    }
    start.elapsed().as_nanos() / u128::from(repeats)
}

fn paired<T: PartialEq + std::fmt::Debug>(
    name: &str,
    op: impl Fn(bool) -> T,
    repeats: u32,
    count: usize,
    bytes: usize,
) {
    // One warm-up pair. Alternate the order and retain all timings.
    assert_eq!(op(false), op(true));
    let mut normal = [0; 15];
    let mut fast = [0; 15];
    for i in 0..normal.len() {
        for mode in [i % 2 == 1, i % 2 == 0] {
            let time = measure(&op, mode, repeats);
            if mode {
                fast[i] = time;
            } else {
                normal[i] = time;
            }
        }
    }
    let wins = normal.iter().zip(&fast).filter(|(l, r)| r < l).count();
    println!("RAW {name} {count} {bytes} {repeats} {normal:?} {fast:?}");
    normal.sort_unstable();
    fast.sort_unstable();
    println!(
        "MEDIAN {name} {count} {bytes} {} {} {wins}",
        normal[7], fast[7]
    );
}

#[test]
fn preview_and_committed_choice_match_across_the_reuse_threshold() {
    for (horizon, count) in [(6, 343), (7, 512), (8, 729)] {
        let mut s = independent(3, horizon, "\n\"é");
        s.jobs.reverse();
        s.revision = u64::MAX - 1;
        let preview = page(&s, true);
        assert_eq!(preview, page(&s, false));
        assert_eq!(preview.total, count);
        let receipt = commit(&s, true);
        assert_eq!(receipt, commit(&s, false));
        assert_eq!(receipt.selected, preview.candidates[0]);
        assert_eq!(receipt.after_revision, u64::MAX);
    }
}

#[test]
fn paired_samples_alternate_complete_batches_after_one_warmup() {
    // Verify the measurement protocol without asserting any wall-clock timing.
    let order = std::cell::RefCell::new(Vec::new());
    paired("protocol", |fast| order.borrow_mut().push(fast), 2, 0, 0);
    let order = order.into_inner();
    assert_eq!(order.len(), 2 + 15 * 4);
    assert_eq!(&order[..2], &[false, true]);
    let (batches, remainder) = order[2..].as_chunks::<4>();
    assert!(remainder.is_empty());
    for (i, &pair) in batches.iter().enumerate() {
        let first = i % 2 == 1;
        assert_eq!(pair, [first, first, !first, !first]);
    }
}

#[test]
#[ignore = "release performance measurements only"]
fn time_ports() {
    let long = format!("\"\\{}", "é".repeat(30));
    for (name, s) in [
        ("small", independent(4, 1, "")),
        ("below", independent(3, 6, "")),
        ("edge", independent(3, 7, "")),
        ("medium", independent(4, 4, "")),
        ("contention", shared()),
        ("short", independent(4, 16, "")),
        ("long", independent(4, 16, &long)),
    ] {
        let p = generate_compact(&s).unwrap();
        let count = p.len();
        let bytes = compare(&s, &p);
        drop(p);
        let batch = (16384 / count).clamp(1, 128) as u32;
        paired(
            &format!("page-{name}"),
            |mode| page(&s, mode),
            batch,
            count,
            bytes,
        );
        paired(
            &format!("commit-{name}"),
            |mode| commit(&s, mode),
            batch,
            count,
            bytes,
        );
    }
}
