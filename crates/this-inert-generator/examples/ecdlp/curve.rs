//! Small elliptic curves over `F_p` and the discrete logarithm on them, written as
//! clauses: given `P` and `Q = kP`, find `k`.
//!
//! The encoding is baby-step giant-step as a formula. With `m = 2^(bits/2)` and
//! `k = a*m + b`, the baby points `bP` and the giant points `Q - a*mP` are each
//! selected from a precomputed table by a multiplexer tree over the bits of `b`
//! and `a`, and the two selected points are forced equal. Writing the tables
//! already costs `O(m * bits)` clauses — the same order as the BSGS table itself —
//! so this measures what the search adds on top of the structure, not a way to
//! beat it. It is a bench for the solver on an algebraic problem, honest about
//! its reach: toy curves only. A real curve (256 bits) is out of reach of this
//! encoding, of the solver, and of BSGS alike.

use std::collections::HashMap;

/// A point on `y^2 = x^3 + a*x + b` over `F_p`; `None` is the point at infinity.
pub type Point = Option<(u128, u128)>;

/// One planted instance: the curve, the base point, the secret, and `Q = kP`.
pub struct Instance {
    pub bits: usize,
    pub p: u128,
    pub a: u128,
    pub base: (u128, u128),
    pub k: u128,
    pub q: (u128, u128),
}

/// The formula for one instance, and where the answer is read back from.
pub struct Formula {
    pub vars: usize,
    pub clauses: Vec<Vec<i32>>,
    /// Variables holding the bits of `a`, least significant first.
    pub a_bits: Vec<i32>,
    /// Variables holding the bits of `b`, least significant first.
    pub b_bits: Vec<i32>,
    /// `m = 2^(bits/2)`, so `k = a*m + b`.
    pub m: u128,
}

impl Formula {
    /// The `k` a model claims. The caller checks `kP == Q` on the curve itself:
    /// a model of the clauses is a proposal, not a verdict.
    pub fn read_k(&self, model: &[bool]) -> u128 {
        let read = |bits: &[i32]| -> u128 {
            bits.iter()
                .enumerate()
                .map(|(i, &v)| {
                    if model[(v - 1) as usize] {
                        1u128 << i
                    } else {
                        0
                    }
                })
                .sum()
        };
        read(&self.a_bits) * self.m + read(&self.b_bits)
    }
}

fn is_prime(n: u128) -> bool {
    if n < 2 {
        return false;
    }
    let mut d = 2u128;
    while d * d <= n {
        if n.is_multiple_of(d) {
            return false;
        }
        d += if d == 2 { 1 } else { 2 };
    }
    true
}

fn powmod(mut base: u128, mut exp: u128, p: u128) -> u128 {
    let mut result = 1u128;
    base %= p;
    while exp > 0 {
        if exp & 1 == 1 {
            result = result * base % p;
        }
        base = base * base % p;
        exp >>= 1;
    }
    result
}

/// Point addition on `y^2 = x^3 + a*x + b` over `F_p` (`b` is not needed here).
pub fn add(p: u128, a: u128, p1: Point, p2: Point) -> Point {
    match (p1, p2) {
        (None, q) => q,
        (q, None) => q,
        (Some((x1, y1)), Some((x2, y2))) => {
            if x1 == x2 && (y1 + y2) % p == 0 {
                return None;
            }
            let lambda = if x1 == x2 && y1 == y2 {
                (3 * x1 % p * x1 % p + a) % p * powmod(2 * y1 % p, p - 2, p) % p
            } else {
                (y2 + p - y1) % p * powmod((x2 + p - x1) % p, p - 2, p) % p
            };
            let x3 = (lambda * lambda % p + 2 * p - x1 - x2) % p;
            let y3 = (lambda * ((x1 + p - x3) % p) % p + p - y1) % p;
            Some((x3, y3))
        }
    }
}

/// Scalar multiplication by double-and-add.
pub fn mul(p: u128, a: u128, mut k: u128, point: Point) -> Point {
    let mut result: Point = None;
    let mut base = point;
    while k > 0 {
        if k & 1 == 1 {
            result = add(p, a, result, base);
        }
        base = add(p, a, base, base);
        k >>= 1;
    }
    result
}

/// The smallest `k` with `kP = Q` below `2^bits`, by plain BSGS, or `None`.
/// Used to reject planted instances whose base point has small order, where a
/// smaller equivalent secret exists and the bench would measure nothing.
pub fn smallest_k(instance: &Instance) -> Option<u128> {
    let (p, a, base, q) = (instance.p, instance.a, instance.base, instance.q);
    let m = 1u128 << instance.bits.div_ceil(2);
    let mut table: HashMap<(u128, u128), u128> = HashMap::new();
    let mut acc: Point = None;
    for j in 0..m {
        if let Some(point) = acc {
            table.entry(point).or_insert(j);
        }
        acc = add(p, a, acc, Some(base));
    }
    let neg = mul(p, a, m, Some(base)).map(|(x, y)| (x, (p - y) % p));
    let mut current: Point = Some(q);
    let mut best: Option<u128> = None;
    for i in 0..=m {
        if let Some(point) = current {
            if let Some(&j) = table.get(&point) {
                let k = i * m + j;
                if mul(p, a, k, Some(base)) == Some(q) {
                    best = Some(best.map_or(k, |b: u128| b.min(k)));
                }
            }
        }
        current = add(p, a, current, neg);
    }
    best
}

/// The instance for `bits` (even, at most 32): the largest prime below `2^bits`,
/// `a = 1`, the first curve `y^2 = x^3 + x + b` whose planted secret — drawn from
/// a fixed seed, so the instance is the same on every machine — is the smallest
/// one that reaches `Q`.
pub fn instance(bits: usize) -> Instance {
    assert!(
        bits.is_multiple_of(2) && (4..=32).contains(&bits),
        "even bits, 4..=32"
    );
    let mut p = (1u128 << bits) - 1;
    while !is_prime(p) {
        p -= 2;
    }
    let a = 1u128;
    for attempt in 0u128..1000 {
        let b = 1 + attempt;
        let mut x = 0u128;
        let base = loop {
            let rhs = (x * x % p * x % p + a * x + b) % p;
            if powmod(rhs, (p - 1) / 2, p) == 1 {
                let y = if p % 4 == 3 {
                    powmod(rhs, (p + 1) / 4, p)
                } else {
                    (0..p).find(|&y| y * y % p == rhs).expect("a square root")
                };
                break (x, y);
            }
            x += 1;
        };
        let mut state =
            0x9e37_79b9_7f4a_7c15u64 ^ (bits as u64 * 0x2545) ^ (attempt as u64 * 0x9e37);
        let k = loop {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let k = ((state as u128) & ((1u128 << bits) - 1)) | (1u128 << (bits - 1));
            if mul(p, a, k, Some(base)).is_some() {
                break k;
            }
        };
        let q = mul(p, a, k, Some(base)).expect("checked above");
        let planted = Instance {
            bits,
            p,
            a,
            base,
            k,
            q,
        };
        if smallest_k(&planted) == Some(k) {
            return planted;
        }
    }
    panic!("no clean instance at {bits} bits");
}

struct Cnf {
    vars: usize,
    clauses: Vec<Vec<i32>>,
    /// A variable forced true: constants are literals over it.
    truth: i32,
}

impl Cnf {
    fn new() -> Self {
        let mut cnf = Cnf {
            vars: 0,
            clauses: Vec::new(),
            truth: 0,
        };
        cnf.truth = cnf.var();
        cnf.clauses.push(vec![cnf.truth]);
        cnf
    }

    fn var(&mut self) -> i32 {
        self.vars += 1;
        self.vars as i32
    }

    /// `out = if s { a } else { b }`, or an existing literal when `a == b`.
    fn mux(&mut self, s: i32, a: i32, b: i32) -> i32 {
        if a == b {
            return a;
        }
        let out = self.var();
        self.clauses.push(vec![-s, -a, out]);
        self.clauses.push(vec![-s, a, -out]);
        self.clauses.push(vec![s, -b, out]);
        self.clauses.push(vec![s, b, -out]);
        out
    }

    fn const_bits(&self, value: u128, width: usize) -> Vec<i32> {
        (0..width)
            .map(|i| {
                if (value >> i) & 1 == 1 {
                    self.truth
                } else {
                    -self.truth
                }
            })
            .collect()
    }

    /// Select one row of a table of `2^sel.len()` rows by the bits of `sel`,
    /// least significant first, as a multiplexer tree.
    fn select(&mut self, table: &[Vec<i32>], sel: &[i32]) -> Vec<i32> {
        let mut level: Vec<Vec<i32>> = table.to_vec();
        for &bit in sel {
            let mut next = Vec::with_capacity(level.len() / 2);
            for pair in level.chunks(2) {
                next.push(
                    (0..pair[0].len())
                        .map(|i| self.mux(bit, pair[1][i], pair[0][i]))
                        .collect(),
                );
            }
            level = next;
        }
        level.into_iter().next().expect("a non-empty table")
    }
}

/// The BSGS-as-clauses formula for one instance.
pub fn formula(instance: &Instance) -> Formula {
    let (bits, p, a, base, q) = (
        instance.bits,
        instance.p,
        instance.a,
        instance.base,
        instance.q,
    );
    let half = bits / 2;
    let m = 1usize << half;
    let mut cnf = Cnf::new();
    let a_bits: Vec<i32> = (0..half).map(|_| cnf.var()).collect();
    let b_bits: Vec<i32> = (0..half).map(|_| cnf.var()).collect();
    // A point as literals: one infinity flag, then x and y in `bits` each.
    let encode = |cnf: &Cnf, point: Point| -> Vec<i32> {
        match point {
            None => {
                let mut row = vec![cnf.truth];
                row.extend(cnf.const_bits(0, 2 * bits));
                row
            }
            Some((x, y)) => {
                let mut row = vec![-cnf.truth];
                row.extend(cnf.const_bits(x, bits));
                row.extend(cnf.const_bits(y, bits));
                row
            }
        }
    };
    let mut baby = Vec::with_capacity(m);
    let mut acc: Point = None;
    for _ in 0..m {
        baby.push(encode(&cnf, acc));
        acc = add(p, a, acc, Some(base));
    }
    let neg_mp = mul(p, a, m as u128, Some(base)).map(|(x, y)| (x, (p - y) % p));
    let mut giant = Vec::with_capacity(m);
    let mut current: Point = Some(q);
    for _ in 0..m {
        giant.push(encode(&cnf, current));
        current = add(p, a, current, neg_mp);
    }
    let baby_point = cnf.select(&baby, &b_bits);
    let giant_point = cnf.select(&giant, &a_bits);
    for i in 0..baby_point.len() {
        cnf.clauses.push(vec![-baby_point[i], giant_point[i]]);
        cnf.clauses.push(vec![baby_point[i], -giant_point[i]]);
    }
    Formula {
        vars: cnf.vars,
        clauses: cnf.clauses,
        a_bits,
        b_bits,
        m: m as u128,
    }
}
