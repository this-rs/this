//! Learned character/word features, not a manually enumerated intent lexicon.
//! This is an experimental encoder for intent classification, not semantics.
use std::collections::BTreeSet;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
pub const BUCKETS: usize = 16384;
fn hash(s: &str) -> usize {
    let mut h = 2166136261u32;
    for b in s.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(16777619);
    }
    h as usize & (BUCKETS - 1)
}
pub fn features(text: &str) -> Vec<usize> {
    let norm = text
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>();
    let words: Vec<&str> = norm.split_whitespace().collect();
    let mut f = BTreeSet::new();
    for w in &words {
        f.insert(hash(&format!("w:{w}")));
        let boundary = format!("^{w}$");
        let cs: Vec<char> = boundary.chars().collect();
        for n in 2..=5 {
            for g in cs.windows(n) {
                let a = g.iter().collect::<String>();
                f.insert(hash(&format!("c:{a}")));
            }
        }
    }
    for ww in words.windows(2) {
        f.insert(hash(&format!("b:{} {}", ww[0], ww[1])));
    }
    f.into_iter().collect()
}
pub fn scores(w: &[f32], f: &[usize], c: usize, buf: &mut [f32]) {
    buf.fill(0.0);
    for &id in f {
        let s = &w[id * c..id * c + c];
        for i in 0..c {
            buf[i] += s[i];
        }
    }
}
pub fn top(s: &[f32]) -> (usize, usize) {
    let mut k: Vec<usize> = (0..s.len()).collect();
    k.sort_unstable_by(|&a, &b| s[b].total_cmp(&s[a]).then(a.cmp(&b)));
    (k[0], k[1])
}
