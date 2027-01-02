//! Offline inspection planner for one caller-owned prefix.
//! No truth, journal, session or action interface. One JSON request per line.
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{self, BufRead};
use this_brain::descent::{Limits, Question};

// Use the same feature extractor without making it part of the public API.
#[allow(dead_code)]
#[path = "../src/language_features.rs"]
mod language_features;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Features {
        text: String,
    },
    Inspect {
        // One observation per scale. Columns are historical turns 1..=n.
        lenses: Vec<Vec<u16>>,
        slots: usize,
        // A caller can reserve a slot for its own best local alternative.
        keep: Option<usize>,
    },
}

fn exactly_one(q: &mut Question, ids: Vec<u32>) {
    for (i, &id) in ids.iter().enumerate() {
        for &earlier in &ids[..i] {
            q.apart.push([earlier, id]);
        }
    }
    q.one_of.push(ids);
}

fn inspect(lenses: &[Vec<u16>], slots: usize, keep: Option<usize>) -> Result<Value, &'static str> {
    let n = lenses.first().map_or(0, Vec::len);
    if !(1..=4).contains(&n)
        || lenses.len() > 4
        || !(1..=2.min(n)).contains(&slots)
        || keep.is_some_and(|k| !(1..=n).contains(&k))
        || lenses
            .iter()
            .any(|r| r.len() != n || r.iter().any(|&v| v > 10000))
    {
        return Err("invalid size, score or reserved source");
    }
    let mut q = Question::default();
    let index = |s: usize, i: usize| (s * n + i) as u32;
    // Maximize total support plus the strongest match on each scale.
    // 32 is greater than the sum of all possible recency tie breakers.
    for s in 0..slots {
        for i in 0..n {
            let support: i64 = lenses.iter().map(|l| i64::from(l[i])).sum();
            q.worth.push(32 * support + (1 << i));
            if s > 0 {
                for j in i..n {
                    q.apart.push([index(s - 1, j), index(s, i)]);
                }
            }
        }
        exactly_one(&mut q, (0..n).map(|i| index(s, i)).collect());
    }
    if let Some(k) = keep {
        q.one_of.push((0..slots).map(|s| index(s, k - 1)).collect());
    }
    for lens in lenses {
        let start = q.worth.len() as u32;
        for (i, &support) in lens.iter().enumerate() {
            let witness = q.worth.len() as u32;
            q.worth.push(32 * i64::from(support));
            q.needs
                .push((witness, (0..slots).map(|s| index(s, i)).collect()));
        }
        exactly_one(&mut q, (start..start + n as u32).collect());
    }
    let mut budget = Limits::default().each;
    budget.steps = 100_000;
    let c = q.choose(0, budget).map_err(|_| "no verified plan")?;
    if !c.proved || !q.allows(&c.taken) {
        return Err("incomplete search");
    }
    let mut inspect: Vec<_> = c
        .taken
        .iter()
        .map(|&id| id as usize)
        .filter(|&id| id < slots * n)
        .map(|id| 1 + id % n)
        .collect();
    inspect.sort_unstable();
    // Source 0 means no matching event. All sources remain logically open,
    // including the ones outside this inspection budget.
    Ok(json!({"inspect":inspect,"open":(0..=n).collect::<Vec<_>>(),
        "utility":c.worth,"steps":c.steps}))
}

fn handle(req: Request) -> Result<Value, &'static str> {
    match req {
        Request::Features { text } if text.len() <= 4096 => {
            Ok(json!(language_features::features(&text)))
        }
        Request::Features { .. } => Err("text too long"),
        Request::Inspect {
            lenses,
            slots,
            keep,
        } => inspect(&lenses, slots, keep),
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    for line in io::stdin().lock().lines() {
        println!("{}", handle(serde_json::from_str(&line?)?)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_binary_two_scale_profiles_agree_with_subset_enumeration() {
        for mask in 0..256 {
            let rows: Vec<Vec<u16>> = (0..2)
                .map(|r| (0..4).map(|i| ((mask >> (4 * r + i)) & 1) as u16).collect())
                .collect();
            for (slots, keep) in [(1, None), (2, None), (2, Some(1))] {
                let mut best = None;
                for subset in 1_u32..16 {
                    if subset.count_ones() as usize != slots || (keep.is_some() && subset & 1 == 0)
                    {
                        continue;
                    }
                    let ids: Vec<usize> = (1..=4)
                        .filter(|&id| subset & (1 << (id - 1)) != 0)
                        .collect();
                    let mut utility = i64::from(subset);
                    for row in &rows {
                        let values = ids.iter().map(|&i| i64::from(row[i - 1]));
                        utility += 32 * (values.clone().sum::<i64>() + values.max().unwrap());
                    }
                    best = best.max(Some((utility, ids)));
                }
                let (score, ids) = best.unwrap();
                let result = inspect(&rows, slots, keep).unwrap();
                assert_eq!(result["inspect"], json!(ids));
                assert_eq!(result["utility"], json!(score));
                assert_eq!(result["open"], json!([0, 1, 2, 3, 4]));
            }
        }
    }
    #[test]
    fn malformed_or_unauthorized_requests_are_rejected() {
        assert!(inspect(&[], 1, None).is_err());
        assert!(inspect(&[vec![1, 0], vec![0]], 1, None).is_err());
        assert!(inspect(&[vec![10001]], 1, None).is_err());
        assert!(inspect(&[vec![3, 4]], 2, Some(0)).is_err());
        assert!(inspect(&[vec![3, 4]], 2, Some(3)).is_err());
        assert!(inspect(&[vec![0; 5]], 2, None).is_err());
        assert!(inspect(&[vec![0; 4]], 3, None).is_err());
        assert!(
            serde_json::from_value::<Request>(json!({
                "op":"inspect","lenses":[[10000]],"slots":1,"admit":true
            }))
            .is_err()
        );
    }
}
