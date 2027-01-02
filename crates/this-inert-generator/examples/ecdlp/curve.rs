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
//!
//! The second encoding, [`circuit_formula`], is the baseline with no precomputed
//! table at all: double-and-add from the most significant bit of `k`, the slope
//! `lambda` of every step an unknown, arithmetic mod `p` as boolean circuits
//! (Tseitin). The formula is polynomial in `bits`, so what is measured is the
//! search alone — and it breaks far earlier: the solver branches on adder
//! variables, and the learnt clauses speak of carries, not of points. Its
//! instances ([`circuit_instance`]) come from the same seeds as the table ones,
//! with one extra rejection: the planted double-and-add path must stay generic
//! (no doubling of a point with `y = 0`, no conditional addition onto `P`
//! itself), because the circuit has no case for the point at infinity.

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

/// Where the answer is read back from, per encoding.
enum ReadBack {
    /// Table: `k = a*m + b`, the bits of `a` and `b` least significant first.
    Table {
        a_bits: Vec<i32>,
        b_bits: Vec<i32>,
        m: u128,
    },
    /// Circuit: the bits of `k` itself, least significant first. The top bit
    /// is the forced-true variable: a circuit instance plants it at 1.
    Circuit { k_bits: Vec<i32> },
}

/// The formula for one instance, and where the answer is read back from.
pub struct Formula {
    pub vars: usize,
    pub clauses: Vec<Vec<i32>>,
    read_back: ReadBack,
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
        match &self.read_back {
            ReadBack::Table { a_bits, b_bits, m } => read(a_bits) * m + read(b_bits),
            ReadBack::Circuit { k_bits } => read(k_bits),
        }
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

/// Whether the double-and-add path of `k` from the base point stays generic:
/// every doubling starts from a point with `y != 0` and every conditional
/// addition lands on a point whose `x` differs from the base point's, so no
/// step meets the point at infinity. The circuit encoding has no case for it.
pub fn path_generic(instance: &Instance) -> bool {
    generic_path(
        instance.p,
        instance.a,
        instance.k,
        instance.bits,
        instance.base,
    )
}

fn generic_path(p: u128, a: u128, k: u128, bits: usize, base: (u128, u128)) -> bool {
    let mut acc = Some(base);
    for i in (0..bits - 1).rev() {
        match acc {
            Some((_, y)) if y != 0 => {}
            _ => return false,
        }
        acc = add(p, a, acc, acc);
        if (k >> i) & 1 == 1 {
            match acc {
                Some((x, _)) if x != base.0 => {}
                _ => return false,
            }
            acc = add(p, a, acc, Some(base));
        }
    }
    acc.is_some()
}

/// Plant an instance at `bits`: the largest prime below `2^bits`, `a = 1`, the
/// first curve `y^2 = x^3 + x + b` (`b = 1, 2, ...`) whose planted secret is
/// the smallest one that reaches `Q`. The secret is drawn by xorshift64 from
/// the fixed seed `0x9e3779b97f4a7c15 ^ bits*0x2545 ^ attempt*0x9e37`, masked
/// to `bits` with the top bit set, redrawn while `accept` refuses it — so the
/// instance is the same on every machine, and the two encodings share it
/// whenever the first drawn secret passes both acceptances.
fn plant(
    bits: usize,
    seed: u64,
    accept: impl Fn(u128, u128, u128, (u128, u128)) -> bool,
) -> Instance {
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
        let mut state = 0x9e37_79b9_7f4a_7c15u64
            ^ (bits as u64 * 0x2545)
            ^ (attempt as u64 * 0x9e37)
            ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let k = loop {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let k = ((state as u128) & ((1u128 << bits) - 1)) | (1u128 << (bits - 1));
            if accept(p, a, k, base) {
                break k;
            }
        };
        let q = mul(p, a, k, Some(base)).expect("accepted secrets reach a finite Q");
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

/// The table instance for `bits` (even, at most 32): planted as in [`plant`],
/// the secret accepted as soon as `Q` is finite.
#[allow(dead_code)] // pinned by tests/ecdlp.rs; the example plants by seed
pub fn instance(bits: usize) -> Instance {
    assert!(
        bits.is_multiple_of(2) && (4..=32).contains(&bits),
        "even bits, 4..=32"
    );
    plant(bits, 0, |p, a, k, base| mul(p, a, k, Some(base)).is_some())
}

/// The table instance for `bits` and `seed`: seed 0 is [`instance`], other
/// seeds draw other secrets (and, when the first curve rejects them, other
/// curves) by the same planting, for multi-instance benches.
pub fn instance_seeded(bits: usize, seed: u64) -> Instance {
    assert!(
        bits.is_multiple_of(2) && (4..=32).contains(&bits),
        "even bits, 4..=32"
    );
    plant(bits, seed, |p, a, k, base| {
        mul(p, a, k, Some(base)).is_some()
    })
}

/// The circuit instance for `bits` (any size, 4..=32): planted as in [`plant`]
/// from the same seeds, the secret accepted only when its double-and-add path
/// stays generic ([`path_generic`]), which the circuit encoding requires.
#[allow(dead_code)] // pinned by tests/ecdlp.rs; the example plants by seed
pub fn circuit_instance(bits: usize) -> Instance {
    assert!((4..=32).contains(&bits), "bits, 4..=32");
    plant(bits, 0, |p, a, k, base| generic_path(p, a, k, bits, base))
}

/// The circuit instance for `bits` and `seed`: seed 0 is
/// [`circuit_instance`], other seeds plant other secrets by the same
/// generic-path acceptance, for multi-instance benches.
pub fn circuit_instance_seeded(bits: usize, seed: u64) -> Instance {
    assert!((4..=32).contains(&bits), "bits, 4..=32");
    plant(bits, seed, |p, a, k, base| {
        generic_path(p, a, k, bits, base)
    })
}

/// The smallest `k` with `kP = Q` by repeated addition, or `None` below
/// `2^bits`. The dumbest scale there is, for the small circuit sizes.
pub fn brute_k(instance: &Instance) -> Option<u128> {
    let mut acc: Point = None;
    for k in 1..(1u128 << instance.bits) {
        acc = add(instance.p, instance.a, acc, Some(instance.base));
        if acc == Some(instance.q) {
            return Some(k);
        }
    }
    None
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

    fn vars(&mut self, n: usize) -> Vec<i32> {
        (0..n).map(|_| self.var()).collect()
    }

    /// `out = if s { a } else { b }`, or an existing literal when the choice
    /// is already made (`s` constant, or `a == b`).
    fn mux(&mut self, s: i32, a: i32, b: i32) -> i32 {
        if s == self.truth {
            return a;
        }
        if s == -self.truth {
            return b;
        }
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

    // The circuit gates. Constants fold away: an input that is the truth
    // literal or its negation never allocates a variable. That folding is
    // most of what keeps the first double-and-add step, whose point is the
    // known base point, from costing as much as the others.

    fn and(&mut self, a: i32, b: i32) -> i32 {
        if a == -self.truth || b == -self.truth {
            return -self.truth;
        }
        if a == self.truth {
            return b;
        }
        if b == self.truth {
            return a;
        }
        if a == b {
            return a;
        }
        if a == -b {
            return -self.truth;
        }
        let out = self.var();
        self.clauses.push(vec![-out, a]);
        self.clauses.push(vec![-out, b]);
        self.clauses.push(vec![out, -a, -b]);
        out
    }

    fn xor(&mut self, a: i32, b: i32) -> i32 {
        if a == -self.truth {
            return b;
        }
        if b == -self.truth {
            return a;
        }
        if a == self.truth {
            return -b;
        }
        if b == self.truth {
            return -a;
        }
        if a == b {
            return -self.truth;
        }
        if a == -b {
            return self.truth;
        }
        let out = self.var();
        self.clauses.push(vec![-out, a, b]);
        self.clauses.push(vec![-out, -a, -b]);
        self.clauses.push(vec![out, -a, b]);
        self.clauses.push(vec![out, a, -b]);
        out
    }

    /// One full adder: the sum bit and the carry. The carry is a direct
    /// majority gate, one variable and six clauses.
    fn full_adder(&mut self, a: i32, b: i32, c: i32) -> (i32, i32) {
        if a == -self.truth {
            let sum = self.xor(b, c);
            let carry = self.and(b, c);
            return (sum, carry);
        }
        if b == -self.truth {
            let sum = self.xor(a, c);
            let carry = self.and(a, c);
            return (sum, carry);
        }
        if c == -self.truth {
            let sum = self.xor(a, b);
            let carry = self.and(a, b);
            return (sum, carry);
        }
        let x = self.xor(a, b);
        let sum = self.xor(x, c);
        let carry = self.var();
        for (u, v) in [(a, b), (a, c), (b, c)] {
            self.clauses.push(vec![-carry, u, v]);
            self.clauses.push(vec![carry, -u, -v]);
        }
        (sum, carry)
    }

    /// Ripple addition of two equal-width vectors: the sum and the carry out.
    fn add_bits(&mut self, a: &[i32], b: &[i32], carry_in: i32) -> (Vec<i32>, i32) {
        let mut out = Vec::with_capacity(a.len());
        let mut carry = carry_in;
        for (&x, &y) in a.iter().zip(b) {
            let (sum, next) = self.full_adder(x, y, carry);
            out.push(sum);
            carry = next;
        }
        (out, carry)
    }

    /// Force two equal-width vectors equal, under `guard` when given.
    fn assert_equal(&mut self, a: &[i32], b: &[i32], guard: Option<i32>) {
        for (&x, &y) in a.iter().zip(b) {
            match guard {
                None => {
                    self.clauses.push(vec![-x, y]);
                    self.clauses.push(vec![x, -y]);
                }
                Some(g) => {
                    self.clauses.push(vec![-g, -x, y]);
                    self.clauses.push(vec![-g, x, -y]);
                }
            }
        }
    }

    /// Force `a < p`, where `a` is `bits` wide and `p < 2^bits`: the carry of
    /// `a - p` is 1 exactly when `a >= p`.
    fn assert_lt(&mut self, a: &[i32], p: u128) {
        let neg: Vec<i32> = self.const_bits(p, a.len()).iter().map(|bit| -bit).collect();
        let (_, at_least_p) = self.add_bits(a, &neg, self.truth);
        self.clauses.push(vec![-at_least_p]);
    }

    /// `(a + b) mod p` for `bits`-wide residues: one conditional subtraction,
    /// enough since `a + b < 2p`.
    fn add_mod(&mut self, a: &[i32], b: &[i32], p: u128) -> Vec<i32> {
        let n = a.len();
        let (sum, carry) = self.add_bits(a, b, -self.truth);
        let mut ext = sum.clone();
        ext.push(carry);
        let neg: Vec<i32> = self.const_bits(p, n + 1).iter().map(|bit| -bit).collect();
        let (diff, at_least_p) = self.add_bits(&ext, &neg, self.truth);
        let mut out = Vec::with_capacity(n);
        for (&d, &s) in diff.iter().zip(&sum) {
            out.push(self.mux(at_least_p, d, s));
        }
        out
    }

    /// `(a - b) mod p` for `bits`-wide residues: one conditional addition.
    fn sub_mod(&mut self, a: &[i32], b: &[i32], p: u128) -> Vec<i32> {
        let neg: Vec<i32> = b.iter().map(|bit| -bit).collect();
        let (diff, non_negative) = self.add_bits(a, &neg, self.truth);
        let plus_p = self.const_bits(p, a.len());
        let (plus, _) = self.add_bits(&diff, &plus_p, -self.truth);
        let mut out = Vec::with_capacity(a.len());
        for (&d, &s) in diff.iter().zip(&plus) {
            out.push(self.mux(non_negative, d, s));
        }
        out
    }

    fn add_const_mod(&mut self, a: &[i32], c: u128, p: u128) -> Vec<i32> {
        let c_bits = self.const_bits(c % p, a.len());
        self.add_mod(a, &c_bits, p)
    }

    fn sub_const_mod(&mut self, a: &[i32], c: u128, p: u128) -> Vec<i32> {
        let c_bits = self.const_bits(c % p, a.len());
        self.sub_mod(a, &c_bits, p)
    }

    /// Carry-save compression of bit columns down to at most two bits each
    /// (Wallace): a full adder turns three bits of a column into one bit
    /// there and one carry in the next.
    fn compress(&mut self, cols: &mut Vec<Vec<i32>>) {
        loop {
            let mut done = true;
            for i in 0..cols.len() {
                while cols[i].len() > 2 {
                    done = false;
                    let a = cols[i].pop().expect("three bits");
                    let b = cols[i].pop().expect("three bits");
                    let c = cols[i].pop().expect("three bits");
                    let (sum, carry) = self.full_adder(a, b, c);
                    cols[i].push(sum);
                    if i + 1 >= cols.len() {
                        cols.push(Vec::new());
                    }
                    cols[i + 1].push(carry);
                }
            }
            if done {
                break;
            }
        }
    }

    /// Resolve compressed columns into `width` sum bits by one ripple pass.
    fn resolve(&mut self, cols: &[Vec<i32>], width: usize) -> Vec<i32> {
        let mut out = Vec::with_capacity(width);
        let mut carry = -self.truth;
        for col in cols.iter().take(width) {
            let a = col.first().copied().unwrap_or(-self.truth);
            let b = col.get(1).copied().unwrap_or(-self.truth);
            let (sum, next) = self.full_adder(a, b, carry);
            out.push(sum);
            carry = next;
        }
        out
    }

    /// The full `2n`-bit product of two `n`-bit vectors, carry-save.
    fn product(&mut self, u: &[i32], v: &[i32]) -> Vec<i32> {
        let n = u.len();
        let mut cols: Vec<Vec<i32>> = vec![Vec::new(); 2 * n + 2];
        for (i, &x) in u.iter().enumerate() {
            for (j, &y) in v.iter().enumerate() {
                let bit = self.and(x, y);
                cols[i + j].push(bit);
            }
        }
        self.compress(&mut cols);
        self.resolve(&cols, 2 * n)
    }

    /// `cst * u` truncated to `width` bits: the shifted rows of `u` where
    /// `cst` has a bit, carry-save. The caller sizes `width` so nothing
    /// that matters is truncated.
    fn const_mul(&mut self, u: &[i32], cst: u128, width: usize) -> Vec<i32> {
        let mut cols: Vec<Vec<i32>> = vec![Vec::new(); width + 2];
        let mut i = 0;
        while (cst >> i) > 0 {
            if (cst >> i) & 1 == 1 {
                for (j, &bit) in u.iter().enumerate() {
                    if i + j < width {
                        cols[i + j].push(bit);
                    }
                }
            }
            i += 1;
        }
        self.compress(&mut cols);
        self.resolve(&cols, width)
    }

    /// The sum of two vectors, one bit wider than the wider of them.
    fn add_wide(&mut self, a: &[i32], b: &[i32]) -> Vec<i32> {
        let width = a.len().max(b.len());
        let mut cols: Vec<Vec<i32>> = vec![Vec::new(); width + 2];
        for (i, &bit) in a.iter().enumerate() {
            cols[i].push(bit);
        }
        for (i, &bit) in b.iter().enumerate() {
            cols[i].push(bit);
        }
        self.compress(&mut cols);
        self.resolve(&cols, width + 1)
    }

    /// `(u * v) mod p` for `n`-bit residues, where `p = 2^n - c` with `c`
    /// small: `hi*2^n + lo` is `hi*c + lo (mod p)`, applied twice, then one
    /// conditional subtraction. The two folds need `c^2 < 2^n`.
    fn mul_mod(&mut self, u: &[i32], v: &[i32], p: u128) -> Vec<i32> {
        let n = u.len();
        let c = (1u128 << n) - p;
        assert!(c * c < (1u128 << n), "c too large for the reduction");
        let prod = self.product(u, v);
        let (lo, hi) = (&prod[..n], &prod[n..]);
        let hi_c = self.const_mul(hi, c, n + 8);
        let mut lo_ext = lo.to_vec();
        lo_ext.resize(n + 8, -self.truth);
        let folded = self.add_wide(&lo_ext, &hi_c);
        let (lo2, hi2) = (&folded[..n], &folded[n..]);
        let hi2_c = self.const_mul(hi2, c, n + 2);
        let mut lo2_ext = lo2.to_vec();
        lo2_ext.resize(n + 2, -self.truth);
        let folded2 = self.add_wide(&lo2_ext, &hi2_c);
        // folded2 < 2^n + c^2 + c < 2p, so one conditional subtraction ends it.
        let neg: Vec<i32> = self.const_bits(p, n + 2).iter().map(|bit| -bit).collect();
        let (diff, at_least_p) = self.add_bits(&folded2[..n + 2], &neg, self.truth);
        let mut out = Vec::with_capacity(n);
        for (&d, &s) in diff.iter().take(n).zip(folded2.iter()) {
            out.push(self.mux(at_least_p, d, s));
        }
        out
    }

    /// Force `(u * v) mod p == e`, under `guard` when given.
    fn mul_mod_eq(&mut self, u: &[i32], v: &[i32], e: &[i32], p: u128, guard: Option<i32>) {
        let product = self.mul_mod(u, v, p);
        self.assert_equal(&product, e, guard);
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
        read_back: ReadBack::Table {
            a_bits,
            b_bits,
            m: m as u128,
        },
    }
}

/// The circuit formula for one instance: double-and-add from the top bit of
/// `k` (planted at 1, so the accumulator starts at the base point), one step
/// per remaining bit. The slope of each doubling and each conditional addition
/// is an unknown `lambda < p`, pinned by multiplication instead of division:
/// `lambda * 2y = 3x^2 + a (mod p)` for a doubling, and under the bit,
/// `lambda * (Px - x) = Py - y (mod p)` for adding the base point. The
/// accumulator is then forced onto `Q`. No table is precomputed; the formula
/// is polynomial in `bits`.
///
/// The price is the generic-path assumption ([`path_generic`]): no step may
/// meet the point at infinity, which this encoding cannot represent. A model
/// whose `k` took a non-generic path is excluded by construction — the
/// `y != 0` and `x != Px` clauses — so the planted secret must avoid it too,
/// which [`circuit_instance`] guarantees and this function asserts.
pub fn circuit_formula(instance: &Instance) -> Formula {
    assert!(
        path_generic(instance),
        "circuit encoding needs a generic double-and-add path"
    );
    let (bits, p, a, base, q) = (
        instance.bits,
        instance.p,
        instance.a,
        instance.base,
        instance.q,
    );
    let mut cnf = Cnf::new();
    // The bits of k below the top one, in the order the steps consume them:
    // bit bits-2 first, bit 0 last.
    let k_bits = cnf.vars(bits - 1);
    let mut x = cnf.const_bits(base.0, bits);
    let mut y = cnf.const_bits(base.1, bits);
    for &bit in &k_bits {
        // Doubling: lambda * 2y = 3x^2 + a (mod p), y != 0.
        let lambda = cnf.vars(bits);
        cnf.assert_lt(&lambda, p);
        let x2 = cnf.mul_mod(&x, &x, p);
        let two_x2 = cnf.add_mod(&x2, &x2, p);
        let three_x2 = cnf.add_mod(&two_x2, &x2, p);
        let rhs = cnf.add_const_mod(&three_x2, a, p);
        let two_y = cnf.add_mod(&y, &y, p);
        cnf.mul_mod_eq(&lambda, &two_y, &rhs, p, None);
        cnf.clauses.push(y.clone());
        let lambda2 = cnf.mul_mod(&lambda, &lambda, p);
        let two_x = cnf.add_mod(&x, &x, p);
        let x_doubled = cnf.sub_mod(&lambda2, &two_x, p);
        let dx = cnf.sub_mod(&x, &x_doubled, p);
        let lambda_dx = cnf.mul_mod(&lambda, &dx, p);
        let y_doubled = cnf.sub_mod(&lambda_dx, &y, p);
        // Conditional addition of the base point, under the bit:
        // lambda * (Px - x_doubled) = Py - y_doubled (mod p), x_doubled != Px.
        let lambda_add = cnf.vars(bits);
        cnf.assert_lt(&lambda_add, p);
        let d = cnf.sub_const_mod(&x_doubled, base.0, p);
        let zero = cnf.const_bits(0, bits);
        let d_neg = cnf.sub_mod(&zero, &d, p);
        let e = cnf.sub_const_mod(&y_doubled, base.1, p);
        let e_neg = cnf.sub_mod(&zero, &e, p);
        cnf.mul_mod_eq(&lambda_add, &d_neg, &e_neg, p, Some(bit));
        let mut not_base_x = vec![-bit];
        for (i, &x_bit) in x_doubled.iter().enumerate() {
            let base_bit = if (base.0 >> i) & 1 == 1 {
                cnf.truth
            } else {
                -cnf.truth
            };
            not_base_x.push(cnf.xor(x_bit, base_bit));
        }
        cnf.clauses.push(not_base_x);
        let lambda_add2 = cnf.mul_mod(&lambda_add, &lambda_add, p);
        let x_sum = cnf.sub_mod(&lambda_add2, &x_doubled, p);
        let x_added = cnf.sub_const_mod(&x_sum, base.0, p);
        let dx_added = cnf.sub_mod(&x_doubled, &x_added, p);
        let lambda_dx_added = cnf.mul_mod(&lambda_add, &dx_added, p);
        let y_added = cnf.sub_mod(&lambda_dx_added, &y_doubled, p);
        x = x_doubled
            .iter()
            .zip(&x_added)
            .map(|(&doubled, &added)| cnf.mux(bit, added, doubled))
            .collect();
        y = y_doubled
            .iter()
            .zip(&y_added)
            .map(|(&doubled, &added)| cnf.mux(bit, added, doubled))
            .collect();
    }
    let qx = cnf.const_bits(q.0, bits);
    let qy = cnf.const_bits(q.1, bits);
    cnf.assert_equal(&x, &qx, None);
    cnf.assert_equal(&y, &qy, None);
    // Read back least significant first, the planted top bit last.
    let mut read_bits: Vec<i32> = k_bits.iter().rev().copied().collect();
    read_bits.push(cnf.truth);
    Formula {
        vars: cnf.vars,
        clauses: cnf.clauses,
        read_back: ReadBack::Circuit { k_bits: read_bits },
    }
}
