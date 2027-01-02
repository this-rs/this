//! Archive tokens here are whitespace-delimited units, never GGUF token counts.
use super::*;
use std::collections::BTreeMap;

struct Case {
    proofs: Vec<Proof>,
    questions: Vec<(String, String, String)>,
}

// Eight tokens per row. Keep the superseded source in the archive and
// resolve the active revision by ID before following the cross-page link.
fn archive(depth: usize, budget: usize) -> Case {
    let n = depth / 8;
    let mut rows: Vec<_> = (0..n)
        .map(|i| format!("log{i} v1 journal audit projet note du jour"))
        .collect();
    rows[0] = "Beta v1 code obsolete 105 conserver pour historique".into();
    rows[3] = "Alpha v1 depend Beta pour la livraison finale".into();
    rows[n / 2] = "fonction v1 Rust fn f(x:i32)->i32 { x+7 }".into();
    rows[n - 1] = "Beta v2 code actuel 517 remplace version precedente".into();
    let mut latest = BTreeMap::new();
    let mut count = 0;
    for (i, row) in rows.iter().enumerate() {
        let mut words = row.split_whitespace();
        let id = words.next().unwrap();
        let rev = words.next().unwrap();
        count += 2 + words.count();
        latest.insert(id, (i, rev));
    }
    assert_eq!(count, depth);
    let link = rows[latest["Alpha"].0].split_whitespace().nth(3).unwrap();
    assert!(!latest.contains_key("Gamma"));
    let mut selected = vec!["Alpha", link, "fonction"];
    for id in latest.keys().filter(|id| id.starts_with("log")) {
        if selected.len() >= budget / 8 {
            break;
        }
        selected.push(id);
    }
    let proofs: Vec<_> = selected
        .into_iter()
        .map(|id| {
            let (i, rev) = latest[id];
            Proof {
                source: Source {
                    proof: id.into(),
                    revision: rev.into(),
                    provenance: format!("archive/{i}"),
                },
                text: rows[i].clone(),
            }
        })
        .collect();
    assert_eq!(proofs[1].source.revision, "v2");
    assert_eq!(proofs[1].source.provenance, format!("archive/{}", n - 1));
    assert_eq!(
        proofs
            .iter()
            .map(|p| p.text.split_whitespace().count())
            .sum::<usize>(),
        budget
    );
    assert!(!proofs.iter().any(|p| p.text.contains("obsolete")));
    Case {
        proofs,
        questions: [
            (
                "Code actuel de Beta ? Réponds uniquement par le nombre.",
                "517",
                "correction",
            ),
            (
                "Code du projet dont dépend Alpha ? Réponds uniquement par le nombre.",
                "517",
                "linked",
            ),
            (
                "Résultat Rust de f(6) ? Réponds uniquement par le nombre.",
                "13",
                "code",
            ),
            (
                "Quel est le code de Gamma ? Réponds ABSENT si inconnu.",
                "ABSENT",
                "absent",
            ),
        ]
        .map(|(q, a, k)| (q.into(), a.into(), k.into()))
        .into(),
    }
}

#[test]
fn logical_archive() {
    for d in [32_000, 128_000, 1_000_000] {
        for b in [64, 256] {
            let case = archive(d, b);
            assert_eq!(case.questions.len(), 4);
            println!(
                "synthetic archive={d} active={b} sources={} correction=v2",
                case.proofs.len()
            );
        }
    }
}

fn pages() -> Vec<Case> {
    let pages: Vec<Value> = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/state_head_pages.json"
    )))
    .unwrap();
    assert_eq!(pages.len(), 6);
    pages
        .into_iter()
        .enumerate()
        .map(|(i, page)| {
            let questions: Vec<(String, String, String)> =
                serde_json::from_value(page["questions"].clone()).unwrap();
            assert_eq!(questions.len(), 4);
            Case {
                proofs: vec![proof(&format!("page-{i}"), page["text"].as_str().unwrap())],
                questions,
            }
        })
        .collect()
}

fn question(q: &str) -> Request {
    Request::new(String::new(), vec![Message::user(q)], vec![])
}

#[tokio::test]
async fn paired_fixture() {
    let (server, g) = fixture();
    let mut cases = pages();
    for depth in [32_000, 128_000, 1_000_000] {
        for b in [64, 256] {
            cases.push(archive(depth, b));
        }
    }
    let mut pairs = 0;
    for case in cases {
        g.0.borrow_mut().proofs = case.proofs;
        let text = transport(&g, KEY, Mode::Text);
        let head = transport(&g, KEY, Mode::StateHead);
        for (i, (q, _, _)) in case.questions.iter().enumerate() {
            let r = question(q);
            let engine = async {
                server.count().await;
                let plain = server.chat("scripted", 0).await;
                server.count().await;
                if i == 0 {
                    let saved = server.save().await;
                    assert_eq!(saved["messages"][0], plain["messages"][0]);
                }
                let mut candidate = server.chat("scripted", 100).await;
                assert_eq!(
                    candidate.as_object_mut().unwrap().remove("state_head"),
                    Some(json!(REF))
                );
                assert_eq!(plain, candidate);
            };
            let client = async {
                let a = send(&text, &r).await.unwrap();
                let b = send(&head, &r).await.unwrap();
                assert!(origin(&a).sources == origin(&b).sources);
                assert_eq!(a.reply.text, b.reply.text);
            };
            tokio::join!(engine, client);
            pairs += 1;
        }
    }
    assert_eq!(pairs, 48);
    println!("synthetic paired requests={pairs} scripted replies, no quality measurement");
}

fn percentiles(mut v: Vec<f64>) -> [f64; 2] {
    assert!(!v.is_empty());
    v.sort_by(f64::total_cmp);
    [50, 95].map(|p| v[(p * v.len()).div_ceil(100) - 1])
}

#[derive(Default)]
struct Stats {
    ttft: Vec<f64>,
    validated: Vec<f64>,
    prompt: Vec<f64>,
    decoded: Vec<f64>,
    prefix: usize,
    right: usize,
    contains: usize,
    full: usize,
    short: usize,
}

impl Stats {
    fn add(&mut self, d: &DeliveredReply, want: &str) -> bool {
        let t = &origin(d).trace;
        let p = t.prefill.expect("no prompt work counters");
        let decoder = t.decode.expect("no generation counters");
        assert!(t.extraction.is_none() && !t.rebuilt);
        self.ttft
            .push(t.first_generated.expect("no generated token").as_secs_f64() * 1000.);
        self.validated.push(t.validated.as_secs_f64() * 1000.);
        self.prompt.push(p.ms);
        self.decoded
            .push(decoder.tokens as f64 * 1000. / decoder.ms);
        self.prefix += usize::from(t.observation == Observation::CachedPrefix);
        self.full +=
            usize::from(p.processed_tokens == u64::from(t.input_tokens) && p.cached_tokens == 0);
        self.short += usize::from(p.processed_tokens <= 256);
        self.contains += usize::from(d.reply.text.contains(want));
        let correct = d.reply.text.trim() == want
            && d.reply.finish == crate::Finish::Stop
            && d.reply.calls.is_empty();
        self.right += usize::from(correct);
        correct
    }
    fn report(self, mode: &str) {
        println!(
            "{}",
            json!({"arm":mode,"n":self.ttft.len(),"exact":self.right,"contains":self.contains,
            "cache_consistent":self.prefix,"read_full":self.full,"processed_le_256":self.short,
            "ttft_ms_p50_p95":percentiles(self.ttft),"validated_ms_p50_p95":percentiles(self.validated),
            "prompt_ms_p50_p95":percentiles(self.prompt),"decode_tps_p50_p95":percentiles(self.decoded)})
        );
    }
}

fn setting(name: &str) -> String {
    std::env::var(format!("THIS_HEAD_{name}")).expect("missing benchmark setting")
}

#[tokio::test]
#[ignore = "real, dedicated private llama-obrain child only, never the active service"]
async fn live_state_head() {
    let key = fs::read_to_string(std::env::var("THIS_JSPACE_KEY_FILE").unwrap()).unwrap();
    let endpoint =
        PrivateUnixEndpoint::inspect(Path::new(&std::env::var("THIS_JSPACE_SOCKET").unwrap()))
            .unwrap();
    let manifest = ManifestV1 {
        model: setting("MODEL"),
        weights_digest: setting("GGUF_SHA256"),
        tokenizer: setting("TOKENIZER"),
        rope: setting("ROPE"),
        backend: setting("BACKEND"),
        build: setting("BUILD"),
        template: setting("TEMPLATE"),
        kv_format: setting("KV"),
        window: setting("WINDOW").parse().unwrap(),
        kwargs: json!({"enable_thinking":false}),
    };
    let reps: usize = setting("REPS").parse().unwrap();
    assert!(
        reps > 0
            && manifest.weights_digest.len() == 64
            && manifest
                .weights_digest
                .bytes()
                .all(|b| b.is_ascii_hexdigit())
    );
    let mut groups = vec![(0, 0, pages())];
    for d in [32_000, 128_000, 1_000_000] {
        for b in [64, 256] {
            groups.push((d, b, vec![archive(d, b)]));
        }
    }
    let mut failures = 0;
    for (depth, budget, cases) in groups {
        let mut arms = vec![];
        for case in &cases {
            let g = graph(endpoint.clone());
            g.0.borrow_mut().scope.manifest = manifest.clone();
            g.0.borrow_mut().proofs = case.proofs.clone();
            let a = transport(&g, key.trim(), Mode::Text);
            let b = transport(&g, key.trim(), Mode::StateHead);
            let warm = question("Réponds oui.");
            send(&a, &warm).await.unwrap();
            let cold = send(&b, &warm).await.unwrap();
            println!(
                "{}",
                json!({"depth":depth,"budget":budget,"extraction_ms":origin(&cold).trace.extraction.unwrap().as_secs_f64()*1000.})
            );
            arms.push((a, b));
        }
        let (mut text, mut head) = (Stats::default(), Stats::default());
        let mut unequal = 0;
        let mut losses = 0;
        for rep in 0..reps {
            for (step, i) in [2, 0, 3, 1].into_iter().enumerate() {
                for (j, (case, (a, b))) in cases.iter().zip(&arms).enumerate() {
                    let (q, want, kind) = &case.questions[i];
                    let r = question(q);
                    let (x, y) = if (rep + j + step) % 2 == 0 {
                        (send(a, &r).await.unwrap(), send(b, &r).await.unwrap())
                    } else {
                        let y = send(b, &r).await.unwrap();
                        (send(a, &r).await.unwrap(), y)
                    };
                    let (tx, ty) = (&origin(&x).trace, &origin(&y).trace);
                    assert!(
                        origin(&x).sources == origin(&y).sources
                            && tx.input_tokens == ty.input_tokens
                    );
                    let same = x.reply.text == y.reply.text
                        && x.reply.calls == y.reply.calls
                        && x.reply.finish == y.reply.finish;
                    let ok = text.add(&x, want);
                    let candidate = head.add(&y, want);
                    unequal += usize::from(!same);
                    losses += usize::from(ok && !candidate);
                    let p = ty.prefill.unwrap();
                    println!(
                        "{}",
                        json!({"rep":rep,"page":j,"kind":kind,"same":same,"text":ok,"head":candidate,
                        "input":tx.input_tokens,"head_tokens":ty.head_tokens,"cache_n":p.cached_tokens,"prompt_n":p.processed_tokens})
                    );
                }
            }
        }
        println!(
            "{}",
            json!({"logical_depth":depth,"active_logical":budget,"unequal":unequal,"losses":losses})
        );
        failures += usize::from(
            unequal > 0
                || losses > 0
                || head.prefix != head.ttft.len()
                || text.full != text.ttft.len()
                || head.right != head.ttft.len()
                || text.right != text.ttft.len(),
        );
        text.report("text");
        head.report("state_head");
    }
    assert_eq!(
        failures, 0,
        "incomplete quality or work evidence, no admission"
    );
}
