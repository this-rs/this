use super::normal;
use num_bigint::BigInt;
use num_rational::BigRational as Q;
use num_traits::{One, Signed, ToPrimitive, Zero};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::BTreeMap;
pub type Result<T> = std::result::Result<T, String>;
fn re(p: &str) -> Regex {
    Regex::new(p).expect("constant grammar")
}
fn i(n: i64) -> Q {
    Q::from_integer(n.into())
}
pub(super) fn fmt(x: &Q) -> String {
    if x.denom().is_one() {
        x.numer().to_string()
    } else {
        format!("{}/{}", x.numer(), x.denom())
    }
}
pub(super) fn parse_q(s: &str) -> Result<Q> {
    let s = s.replace(',', ".");
    if s.len() > 256 {
        return Err("nombre trop long".into());
    }
    let neg = s.starts_with('-');
    let s = s.trim_start_matches(['-', '+']);
    let (a, b) = s.split_once('.').unwrap_or((&s, ""));
    if a.is_empty() || !a.bytes().chain(b.bytes()).all(|x| x.is_ascii_digit()) {
        return Err("nombre invalide".into());
    }
    let n: BigInt = format!("{a}{b}").parse().map_err(|_| "nombre invalide")?;
    let d = BigInt::from(10).pow(b.len() as u32);
    Ok(Q::new(if neg { -n } else { n }, d))
}
fn bound(q: Q) -> Result<Q> {
    if q.numer().bits() + q.denom().bits() > 14000 {
        Err("budget exact dépassé".into())
    } else {
        Ok(q)
    }
}
type Poly = Vec<Q>;
fn trim(mut p: Poly) -> Poly {
    while p.len() > 1 && p.last().unwrap().is_zero() {
        p.pop();
    }
    p
}
fn add(a: Poly, b: Poly, sub: bool) -> Result<Poly> {
    let mut out = vec![Q::zero(); a.len().max(b.len())];
    for (j, x) in a.into_iter().enumerate() {
        out[j] += x
    }
    for (j, x) in b.into_iter().enumerate() {
        if sub { out[j] -= x } else { out[j] += x }
    }
    for x in &out {
        bound(x.clone())?;
    }
    Ok(trim(out))
}
fn mul(a: Poly, b: Poly) -> Result<Poly> {
    if a.len() + b.len() > 4 {
        return Err("degré supérieur à deux non qualifié".into());
    }
    let mut out = vec![Q::zero(); a.len() + b.len() - 1];
    for (j, x) in a.iter().enumerate() {
        for (k, y) in b.iter().enumerate() {
            out[j + k] += x * y;
        }
    }
    for x in &out {
        bound(x.clone())?;
    }
    Ok(trim(out))
}
fn div(a: Poly, b: Poly) -> Result<Poly> {
    if b.len() != 1 || b[0].is_zero() {
        return Err("division par zéro ou polynôme non constant".into());
    }
    a.into_iter().map(|x| bound(x / &b[0])).collect()
}
fn pow(a: Poly, b: Poly) -> Result<Poly> {
    if b.len() != 1 || !b[0].is_integer() {
        return Err("exposant entier requis".into());
    }
    let p = b[0]
        .to_integer()
        .to_i32()
        .filter(|x| x.abs() <= 128)
        .ok_or("exposant hors limite")?;
    if a.len() == 1 {
        if a[0].is_zero() && p < 0 {
            return Err("division par zéro".into());
        }
        return Ok(vec![bound(a[0].pow(p))?]);
    }
    if !(0..=2).contains(&p) {
        return Err("degré hors limite".into());
    }
    let mut x = vec![Q::one()];
    for _ in 0..p {
        x = mul(x, a.clone())?;
    }
    Ok(x)
}
struct Parser {
    t: Vec<String>,
    p: usize,
    depth: u32,
}
impl Parser {
    fn peek(&self) -> &str {
        self.t.get(self.p).map(String::as_str).unwrap_or("")
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.peek() == s {
            self.p += 1;
            true
        } else {
            false
        }
    }
    fn atom(&mut self) -> Result<Poly> {
        self.depth += 1;
        if self.depth > 64 {
            return Err("imbrication trop grande".into());
        }
        let mut a = if self.eat("(") {
            let x = self.sum()?;
            if !self.eat(")") {
                return Err("parenthèse absente".into());
            }
            x
        } else if self.eat("x") {
            vec![Q::zero(), Q::one()]
        } else {
            let t = self.peek().to_string();
            self.p += 1;
            vec![parse_q(&t)?]
        };
        while self.eat("!") {
            if a.len() != 1 || !a[0].is_integer() {
                return Err("factorielle entière requise".into());
            }
            let n = a[0]
                .to_integer()
                .to_u32()
                .filter(|x| *x <= 100)
                .ok_or("factorielle hors limite")?;
            let x = (1..=n).fold(BigInt::one(), |s, k| s * k);
            a = vec![Q::from_integer(x)];
        }
        self.depth -= 1;
        Ok(a)
    }
    fn power(&mut self) -> Result<Poly> {
        let a = self.atom()?;
        if self.eat("^") {
            pow(a, self.unary()?)
        } else {
            Ok(a)
        }
    }
    fn unary(&mut self) -> Result<Poly> {
        if self.eat("-") {
            Ok(self.unary()?.into_iter().map(|x| -x).collect())
        } else if self.eat("+") {
            self.unary()
        } else {
            self.power()
        }
    }
    fn product(&mut self) -> Result<Poly> {
        let mut a = self.unary()?;
        loop {
            if self.eat("*") {
                a = mul(a, self.unary()?)?;
            } else if self.eat("/") {
                a = div(a, self.unary()?)?;
            } else {
                break;
            }
        }
        Ok(a)
    }
    fn sum(&mut self) -> Result<Poly> {
        let mut a = self.product()?;
        loop {
            if self.eat("+") {
                a = add(a, self.product()?, false)?;
            } else if self.eat("-") {
                a = add(a, self.product()?, true)?;
            } else {
                break;
            }
        }
        Ok(a)
    }
}
fn parse(s: &str) -> Result<Poly> {
    if s.len() > 320 {
        return Err("expression trop longue".into());
    }
    let s = s
        .replace(['×', '·'], "*")
        .replace('÷', "/")
        .replace('−', "-")
        .replace('²', "^2")
        .replace('³', "^3")
        .replace('X', "x");
    let s = re(r"(\d+(?:[.,]\d+)?)\s*%\s*de\s*")
        .replace_all(&s, "($1/100)*")
        .to_string();
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    let mut t = Vec::<String>::new();
    let mut end = 0;
    for m in re(r"\d+(?:[.,]\d+)?|x|[()+*/^!\-]").find_iter(&s) {
        if m.start() != end {
            return Err("symbole non admis".into());
        }
        let x = m.as_str();
        if let Some(p) = t.last() {
            let left =
                p == "x" || p == ")" || p == "!" || p.starts_with(|c: char| c.is_ascii_digit());
            let right = x == "x" || x == "(";
            if left && right {
                t.push("*".into())
            }
        }
        t.push(x.into());
        end = m.end();
    }
    if end != s.len() || t.len() > 256 {
        return Err("expression non reconnue".into());
    }
    let mut p = Parser { t, p: 0, depth: 0 };
    let ans = p.sum()?;
    if p.p != p.t.len() {
        return Err("expression incomplète".into());
    }
    Ok(ans)
}
#[derive(Clone, Debug)]
pub struct Science {
    pub domain: &'static str,
    pub answer: String,
    pub law: String,
    pub evidence: Value,
    pub admitted: bool,
}
fn ok(domain: &'static str, answer: String, law: &str, evidence: Value) -> Science {
    Science {
        domain,
        answer,
        law: law.into(),
        evidence,
        admitted: true,
    }
}
fn no(domain: &'static str, reason: String) -> Science {
    Science {
        domain,
        answer: format!("Calcul refusé : {reason}."),
        law: "Aucun résultat inventé ; les conditions du modèle doivent être réunies.".into(),
        evidence: json!({"reason":reason}),
        admitted: false,
    }
}
fn math(s: &str) -> Option<Science> {
    let s = s.trim().trim_end_matches(['.', '?']).trim();
    let r = re(r"(?i)^(?:calcule|combien (?:font|fait)|évalue|résous|resous|est-ce que)\s+(.+)$");
    let c = r.captures(s)?;
    let expr = &c[1];
    if !re(r"(?i)^[\d x()+*/^!,.%²³=<>−×÷\-\s]+(?:de[\d x()+*/^!,.%²³=<>−×÷\-\s]+)?$")
        .is_match(expr)
    {
        return None;
    }
    let ans = (|| -> Result<Science> {
        if let Some(c) = re(r"^(.+?)\s*(<=|>=|=|<|>)\s*(.+)$").captures(expr) {
            let a = parse(&c[1])?;
            let b = parse(&c[3])?;
            let p = add(a.clone(), b.clone(), true)?;
            let op = &c[2];
            if p.len() == 1 {
                let cmp = p[0].cmp(&Q::zero());
                let yes = match op {
                    "=" => cmp.is_eq(),
                    "<" => cmp.is_lt(),
                    ">" => cmp.is_gt(),
                    "<=" => !cmp.is_gt(),
                    ">=" => !cmp.is_lt(),
                    _ => false,
                };
                return Ok(ok(
                    "math",
                    if yes {
                        "Oui, la relation est vraie.".into()
                    } else {
                        "Non, la relation est fausse.".into()
                    },
                    "Comparaison exacte des rationnels.",
                    json!({"result":yes,"left":fmt(&a[0]),"right":fmt(&b[0]),"op":op}),
                ));
            }
            if op != "=" {
                return Err("inéquation à variable non qualifiée".into());
            }
            if p.len() == 2 {
                let x = -&p[0] / &p[1];
                if !(&p[1] * &x + &p[0]).is_zero() {
                    return Err("rejeu divergent".into());
                }
                return Ok(ok(
                    "math",
                    format!("x = {}.", fmt(&x)),
                    "Racine linéaire vérifiée par substitution exacte.",
                    json!({"solutions":[fmt(&x)],"polynomial":p.iter().map(fmt).collect::<Vec<_>>(),"residual":"0"}),
                ));
            }
            let d = &p[1] * &p[1] - i(4) * &p[2] * &p[0];
            if d.is_negative() {
                return Ok(ok(
                    "math",
                    "Aucune racine réelle.".into(),
                    "Discriminant négatif.",
                    json!({"discriminant":fmt(&d)}),
                ));
            }
            let sn = d.numer().sqrt();
            let sd = d.denom().sqrt();
            let den = i(2) * &p[2];
            if &sn * &sn == *d.numer() && &sd * &sd == *d.denom() {
                let sq = Q::new(sn, sd);
                let x = (-&p[1] - &sq) / &den;
                let y = (-&p[1] + sq) / den;
                for z in [&x, &y] {
                    if !(&p[2] * z * z + &p[1] * z + &p[0]).is_zero() {
                        return Err("rejeu divergent".into());
                    }
                }
                let sols = if x == y {
                    vec![fmt(&x)]
                } else {
                    vec![fmt(&x), fmt(&y)]
                };
                return Ok(ok(
                    "math",
                    sols.iter()
                        .map(|x| format!("x = {x}"))
                        .collect::<Vec<_>>()
                        .join(" ou ")
                        + ".",
                    "Substitution exacte des racines.",
                    json!({"solutions":sols}),
                ));
            }
            return Ok(ok(
                "math",
                format!(
                    "x = ({} ± √({})) / ({}).",
                    fmt(&(-&p[1])),
                    fmt(&d),
                    fmt(&den)
                ),
                "Forme symbolique exacte.",
                json!({"discriminant":fmt(&d)}),
            ));
        }
        let p = parse(expr)?;
        if p.len() != 1 {
            return Err("variable libre".into());
        }
        let q = &p[0];
        Ok(ok(
            "math",
            format!("{}.", fmt(q)),
            "Résultat rationnel exact calculé dans Rust.",
            json!({"expression":expr,"numerator":q.numer().to_string(),"denominator":q.denom().to_string()}),
        ))
    })();
    Some(ans.unwrap_or_else(|e| no("math", e)))
}
#[derive(Clone, Debug)]
struct Qty {
    v: Q,
    d: [i32; 3],
}
impl Qty {
    fn mul(&self, b: &Self) -> Self {
        Self {
            v: &self.v * &b.v,
            d: std::array::from_fn(|j| self.d[j] + b.d[j]),
        }
    }
    fn div(&self, b: &Self) -> Result<Self> {
        if b.v.is_zero() {
            return Err("division par zéro".into());
        }
        Ok(Self {
            v: &self.v / &b.v,
            d: std::array::from_fn(|j| self.d[j] - b.d[j]),
        })
    }
}
fn base(s: &str) -> Option<Qty> {
    let (n, d, dim) = match s {
        "m" => (1, 1, [1, 0, 0]),
        "cm" => (1, 100, [1, 0, 0]),
        "mm" => (1, 1000, [1, 0, 0]),
        "km" => (1000, 1, [1, 0, 0]),
        "s" => (1, 1, [0, 0, 1]),
        "min" => (60, 1, [0, 0, 1]),
        "h" => (3600, 1, [0, 0, 1]),
        "kg" => (1, 1, [0, 1, 0]),
        "g" => (1, 1000, [0, 1, 0]),
        "L" => (1, 1000, [3, 0, 0]),
        "mL" => (1, 1_000_000, [3, 0, 0]),
        "N" => (1, 1, [1, 1, -2]),
        "J" => (1, 1, [2, 1, -2]),
        "Pa" => (1, 1, [-1, 1, -2]),
        "W" => (1, 1, [2, 1, -3]),
        _ => return None,
    };
    Some(Qty {
        v: Q::new(n.into(), d.into()),
        d: dim,
    })
}
fn unit(s: &str) -> Result<Qty> {
    let s = s
        .replace('²', "^2")
        .replace('³', "^3")
        .replace('·', "*")
        .replace(' ', "");
    let mut out = Qty {
        v: Q::one(),
        d: [0; 3],
    };
    let mut end = 0;
    for c in re(r"([*/]?)([A-Za-z]+)(?:\^(-?\d+))?").captures_iter(&s) {
        let m = c.get(0).unwrap();
        if m.start() != end {
            return Err("unité non reconnue".into());
        }
        end = m.end();
        let b = base(&c[2]).ok_or("unité inconnue")?;
        let mut p = c
            .get(3)
            .map_or(Ok(1), |x| x.as_str().parse::<i32>())
            .map_err(|_| "exposant invalide")?;
        if p.abs() > 12 {
            return Err("exposant hors limite".into());
        }
        if &c[1] == "/" {
            p = -p
        }
        out.v *= b.v.pow(p);
        for j in 0..3 {
            out.d[j] += b.d[j] * p
        }
    }
    if end != s.len() || s.is_empty() {
        return Err("unité incomplète".into());
    }
    Ok(out)
}
fn qty(s: &str) -> Result<Qty> {
    let r = re(r"^([+-]?\d+(?:[.,]\d+)?(?:/\d+)?)\s*([A-Za-z][A-Za-z0-9*/^²³·\- ]*)$");
    let c = r.captures(s.trim()).ok_or("quantité avec unité attendue")?;
    let n = if let Some((a, b)) = c[1].split_once('/') {
        let d = parse_q(b)?;
        if d.is_zero() {
            return Err("division par zéro".into());
        }
        parse_q(a)? / d
    } else {
        parse_q(&c[1])?
    };
    let mut u = unit(&c[2])?;
    u.v *= n;
    Ok(u)
}
fn physics(s: &str) -> Option<Science> {
    let s = s.trim().trim_end_matches(['.', '?']).trim();
    if let Some(c) = re(r"(?i)^convertis\s+(.+?)\s+en\s+([A-Za-z0-9*/^²³·\- ]+)$").captures(s) {
        let f = (|| -> Result<Science> {
            let x = qty(&c[1])?;
            let u = unit(&c[2])?;
            if x.d != u.d {
                return Err("dimensions incompatibles".into());
            }
            let q = &x.v / &u.v;
            Ok(ok(
                "physics",
                format!("{} {}.", fmt(&q), &c[2]),
                "Conversion SI exacte dans Rust.",
                json!({"value":fmt(&q),"dimension":x.d}),
            ))
        })();
        return Some(f.unwrap_or_else(|e| no("physics", e)));
    }
    if let Some(c) = re(r"(?i)^calcule\s+(?:la |le |l['’])?([^:]+):\s*(.+)$").captures(s) {
        let target = normal(&c[1]);
        let (a, b, da, db, u, div, law) = match target.as_str() {
            "vitesse" => (
                "distance",
                "duree",
                [1, 0, 0],
                [0, 0, 1],
                "m/s",
                true,
                "v = d/t, vitesse moyenne",
            ),
            "force" => (
                "masse",
                "acceleration",
                [0, 1, 0],
                [1, 0, -2],
                "N",
                false,
                "F = m·a, force nette newtonienne",
            ),
            "masse volumique" => (
                "masse",
                "volume",
                [0, 1, 0],
                [3, 0, 0],
                "kg/m^3",
                true,
                "ρ = m/V",
            ),
            "energie cinetique" => (
                "masse",
                "vitesse",
                [0, 1, 0],
                [1, 0, -1],
                "J",
                false,
                "E = ½mv², régime non relativiste",
            ),
            "pression" => (
                "force",
                "surface",
                [1, 1, -2],
                [2, 0, 0],
                "Pa",
                true,
                "p = F/A, normale moyenne",
            ),
            "travail" => (
                "force",
                "distance",
                [1, 1, -2],
                [1, 0, 0],
                "J",
                false,
                "W = Fd, force colinéaire constante",
            ),
            _ => return None,
        };
        let f = (|| -> Result<Science> {
            let mut data = BTreeMap::new();
            let t = &c[2];
            let mut last = 0;
            let regexp = re(r",\s+[\p{L}]");
            let mut chunks = Vec::new();
            for m in regexp.find_iter(t) {
                chunks.push(&t[last..m.start()]);
                last = m.end() - m.as_str().chars().last().unwrap().len_utf8();
            }
            chunks.push(&t[last..]);
            for it in chunks {
                let (k, v) = it.split_once('=').ok_or("donnée non reconnue")?;
                let k = normal(k);
                if data.insert(k, qty(v)?).is_some() {
                    return Err("donnée dupliquée".into());
                }
            }
            let x = data.get(a).ok_or(format!("donnée manquante : {a}"))?;
            let y = data.get(b).ok_or(format!("donnée manquante : {b}"))?;
            if x.d != da || y.d != db {
                return Err("dimensions incompatibles".into());
            }
            if (div && y.v <= Q::zero()) || (a == "masse" && x.v <= Q::zero()) {
                return Err("valeur hors domaine".into());
            }
            let q = if target == "energie cinetique" {
                let mut z = x.mul(&y.mul(y));
                z.v /= i(2);
                z
            } else if div {
                x.div(y)?
            } else {
                x.mul(y)
            };
            let out = unit(u)?;
            if q.d != out.d {
                return Err("dimension de sortie divergente".into());
            }
            let value = &q.v / &out.v;
            Ok(ok(
                "physics",
                format!("{} {u}.", fmt(&value)),
                law,
                json!({"outputSI":fmt(&q.v),"dimension":q.d,"inputs":[fmt(&x.v),fmt(&y.v)]}),
            ))
        })();
        return Some(f.unwrap_or_else(|e| no("physics", e)));
    }
    if let Some(c) = re(
        r"(?i)^calcule\s+([+-]?\d+(?:[.,]\d+)?\s+[A-Za-z][A-Za-z0-9*/^²³·\-]*?)\s+([+-])\s+(.+)$",
    )
    .captures(s)
    {
        let f = (|| -> Result<Science> {
            let a = qty(&c[1])?;
            let b = qty(&c[3])?;
            if a.d != b.d {
                return Err("dimensions incompatibles".into());
            }
            let q = if &c[2] == "+" { a.v + b.v } else { a.v - b.v };
            Ok(ok(
                "physics",
                format!("{} en unités SI.", fmt(&q)),
                "Addition dimensionnelle exacte.",
                json!({"outputSI":fmt(&q),"dimension":a.d}),
            ))
        })();
        return Some(f.unwrap_or_else(|e| no("physics", e)));
    }
    None
}
const ELEMENTS: &str = "H He Li Be B C N O F Ne Na Mg Al Si P S Cl Ar K Ca Sc Ti V Cr Mn Fe Co Ni Cu Zn Ga Ge As Se Br Kr Rb Sr Y Zr Nb Mo Tc Ru Rh Pd Ag Cd In Sn Sb Te I Xe Cs Ba La Ce Pr Nd Pm Sm Eu Gd Tb Dy Ho Er Tm Yb Lu Hf Ta W Re Os Ir Pt Au Hg Tl Pb Bi Po At Rn Fr Ra Ac Th Pa U Np Pu Am Cm Bk Cf Es Fm Md No Lr Rf Db Sg Bh Hs Mt Ds Rg Cn Nh Fl Mc Lv Ts Og";
type Counts = BTreeMap<String, u64>;
fn counts(s: &str) -> Result<Counts> {
    let s = s.trim();
    if s.len() > 120 {
        return Err("formule trop longue".into());
    }
    let mut t = s.as_bytes();
    fn num(t: &mut &[u8]) -> Result<u64> {
        let n = t.iter().take_while(|x| x.is_ascii_digit()).count();
        if n == 0 {
            return Ok(1);
        }
        let x = std::str::from_utf8(&t[..n])
            .unwrap()
            .parse::<u64>()
            .map_err(|_| "indice invalide")?;
        *t = &t[n..];
        if x == 0 || x > 10000 {
            return Err("indice hors domaine".into());
        }
        Ok(x)
    }
    fn merge(a: &mut Counts, b: Counts, k: u64) -> Result<()> {
        for (e, v) in b {
            let q = a.entry(e).or_default();
            *q = q
                .checked_add(v.checked_mul(k).ok_or("débordement")?)
                .ok_or("débordement")?;
        }
        Ok(())
    }
    fn group(t: &mut &[u8], d: u32) -> Result<Counts> {
        if d > 8 {
            return Err("imbrication excessive".into());
        }
        let mut a = Counts::new();
        while let Some(&c) = t.first() {
            if c == b')' {
                break;
            }
            if c == b'(' {
                *t = &t[1..];
                let b = group(t, d + 1)?;
                if t.first() != Some(&b')') {
                    return Err("parenthèse absente".into());
                }
                *t = &t[1..];
                let k = num(t)?;
                merge(&mut a, b, k)?;
            } else if c.is_ascii_uppercase() {
                let n = 1 + usize::from(t.get(1).is_some_and(|x| x.is_ascii_lowercase()));
                let e = std::str::from_utf8(&t[..n]).unwrap().to_string();
                *t = &t[n..];
                if !ELEMENTS.split(' ').any(|x| x == e) {
                    return Err("élément inconnu".into());
                }
                let k = num(t)?;
                merge(&mut a, BTreeMap::from([(e, 1)]), k)?
            } else {
                return Err("formule non reconnue".into());
            }
        }
        if a.is_empty() {
            Err("groupe vide".into())
        } else {
            Ok(a)
        }
    }
    let k = num(&mut t)?;
    while t.first() == Some(&b' ') {
        t = &t[1..]
    }
    let a = group(&mut t, 0)?;
    if !t.is_empty() {
        return Err("formule incomplète".into());
    }
    let mut out = Counts::new();
    merge(&mut out, a, k)?;
    Ok(out)
}
fn chemistry(s: &str) -> Option<Science> {
    let s = s.trim().trim_end_matches(['.', '?']).trim();
    if let Some(c) = re(r"(?i)^combien d['’]atomes contient\s+(.+)$").captures(s) {
        return Some(match counts(&c[1]) {
            Ok(a) => {
                let n = a.values().try_fold(0u64, |acc, &x| acc.checked_add(x));
                if let Some(n) = n {
                    ok(
                        "chemistry",
                        format!("{n} atomes."),
                        "Décompte stœchiométrique natif.",
                        json!({"counts":a,"total":n.to_string()}),
                    )
                } else {
                    no("chemistry", "débordement".into())
                }
            }
            Err(e) => no("chemistry", e),
        });
    }
    if let Some(c) =
        re(r"(?i)^l['’]équation\s+(.+?)\s*(?:->|→)\s*(.+?)\s+est-elle équilibrée$").captures(s)
    {
        let v = (|| -> Result<Science> {
            let side = |s: &str| -> Result<Counts> {
                let mut a = Counts::new();
                for p in s.split('+') {
                    for (e, n) in counts(p)? {
                        let x = a.entry(e).or_default();
                        *x = x.checked_add(n).ok_or("débordement")?
                    }
                }
                Ok(a)
            };
            let a = side(&c[1])?;
            let b = side(&c[2])?;
            let yes = a == b;
            Ok(ok(
                "chemistry",
                if yes {
                    "Oui, elle est équilibrée atomiquement.".into()
                } else {
                    "Non, elle n’est pas équilibrée.".into()
                },
                "Bilan des atomes seulement, pas une prédiction de réaction.",
                json!({"left":a,"right":b,"conserved":yes}),
            ))
        })();
        return Some(v.unwrap_or_else(|e| no("chemistry", e)));
    }
    if let Some(c) = re(r"(?i)^quelle est la masse molaire de\s+(.+?)\s+avec\s+(.+)$").captures(s) {
        let v = (|| -> Result<Science> {
            let a = counts(&c[1])?;
            let mut masses = BTreeMap::new();
            for item in re(r",\s*|\s+et\s+").split(&c[2]) {
                let (k, m) = item.split_once('=').ok_or("masse atomique invalide")?;
                let k = k.trim();
                let m = parse_q(m.trim())?;
                if m <= Q::zero() || masses.insert(k, m).is_some() {
                    return Err("masse invalide ou dupliquée".into());
                }
            }
            let mut q = Q::zero();
            for (e, n) in &a {
                q += Q::from_integer((*n).into())
                    * masses
                        .get(e.as_str())
                        .ok_or(format!("masse atomique manquante : {e}"))?
            }
            Ok(ok(
                "chemistry",
                format!("{} g/mol.", fmt(&q)),
                "Somme exacte des masses atomiques fournies.",
                json!({"counts":a,"result":fmt(&q)}),
            ))
        })();
        return Some(v.unwrap_or_else(|e| no("chemistry", e)));
    }
    None
}
pub fn route(s: &str) -> Option<Science> {
    chemistry(s).or_else(|| physics(s)).or_else(|| math(s))
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(tag = "model", rename_all = "snake_case")]
pub enum Scenario {
    Beam {
        ml: String,
        ll: String,
        mr: String,
        lr: String,
    },
    Mixture {
        solute: String,
        solvent: String,
        volume: Option<String>,
    },
}
fn beam(s: &Scenario) -> Result<Science> {
    let Scenario::Beam { ml, ll, mr, lr } = s else {
        return Err("modèle non valide".into());
    };
    let ml = qty(ml)?;
    let ll = qty(ll)?;
    let mr = qty(mr)?;
    let lr = qty(lr)?;
    for (x, d) in [
        (&ml, [0, 1, 0]),
        (&mr, [0, 1, 0]),
        (&ll, [1, 0, 0]),
        (&lr, [1, 0, 0]),
    ] {
        if x.d != d || x.v <= Q::zero() {
            return Err("dimensions incompatibles ou valeur non positive".into());
        }
    }
    let a = ml.v * ll.v;
    let b = mr.v * lr.v;
    let difference = &a - &b;
    let sign = if difference.is_positive() {
        1
    } else if difference.is_negative() {
        -1
    } else {
        0
    };
    let text = match sign {
        0 => "La balance idéale est à l’équilibre.",
        1 => "Le côté gauche descend depuis le repos.",
        _ => "Le côté droit descend depuis le repos.",
    };
    Ok(ok(
        "physics",
        text.into(),
        "Moments opposés : produit masse × bras, même gravité positive, pivot idéal et bras perpendiculaires.",
        json!({"scenario":"beam","left":fmt(&a),"right":fmt(&b),"difference":fmt(&difference),"sign":sign}),
    ))
}
fn mix(s: &Scenario, concentration: bool) -> Result<Science> {
    let Scenario::Mixture {
        solute,
        solvent,
        volume,
    } = s
    else {
        return Err("modèle non valide".into());
    };
    let a = qty(solute)?;
    let b = qty(solvent)?;
    if a.d != [0, 1, 0] || b.d != [0, 1, 0] || a.v.is_negative() || b.v <= Q::zero() {
        return Err("masses invalides".into());
    }
    let total = &a.v + &b.v;
    let fraction = &a.v / &total;
    if concentration {
        let Some(v) = volume else {
            return Err("concentration indéterminée : il manque le volume final".into());
        };
        let v = qty(v)?;
        if v.d != [3, 0, 0] || v.v <= Q::zero() {
            return Err("volume final positif requis".into());
        }
        let q = &a.v / &v.v;
        return Ok(ok(
            "chemistry",
            format!("{} g/L.", fmt(&q)),
            "Concentration massique = masse de soluté / volume final ; 1 kg/m³ = 1 g/L.",
            json!({"scenario":"mixture","concentration":fmt(&q),"volumeM3":fmt(&v.v)}),
        ));
    }
    Ok(ok(
        "chemistry",
        format!(
            "Masse du mélange : {} g. Fraction massique : {} = {} %.",
            fmt(&(&total * i(1000))),
            fmt(&fraction),
            fmt(&(&fraction * i(100)))
        ),
        "Conservation dans un système fermé, dissolution complète.",
        json!({"scenario":"mixture","massKg":fmt(&total),"massFraction":fmt(&fraction),"percent":fmt(&(&fraction*i(100)))}),
    ))
}
pub fn validate_scenario(s: &Scenario) -> Result<()> {
    match s {
        Scenario::Beam { .. } => {
            beam(s)?;
        }
        Scenario::Mixture { volume, .. } => {
            mix(s, volume.is_some())?;
        }
    }
    Ok(())
}
pub fn coupled(text: &str, prior: Option<&Scenario>) -> Option<(Science, Option<Scenario>)> {
    let t = text.trim().trim_end_matches(['.', '?']).trim();
    let n = normal(t);
    if let Some(c)=re(r"(?i)(?:à\s+)?gauche\s*[:=]?\s*(\d+(?:[.,]\d+)?\s*(?:kg|g))\s*à\s*(\d+(?:[.,]\d+)?\s*(?:cm|mm|m))\s*(?:,|;|et)\s*(?:à\s+)?droite\s*[:=]?\s*(\d+(?:[.,]\d+)?\s*(?:kg|g))\s*à\s*(\d+(?:[.,]\d+)?\s*(?:cm|mm|m))").captures(t){
 if !["balance","poutre","levier"].iter().any(|x|n.contains(x)){return None}
 if !(n.contains("horizontal")||n.contains("perpendiculaire"))||!(n.contains("meme gravite")||n.contains("gravite uniforme"))||!(n.contains("ideal")||n.contains("sans frottement")){return Some((no("physics","il manque les hypothèses géométriques, gravitationnelles ou du pivot".into()),None))}
 let m=Scenario::Beam{ml:c[1].into(),ll:c[2].into(),mr:c[3].into(),lr:c[4].into()};return Some(match beam(&m){Ok(r)=>(r,Some(m)),Err(e)=>(no("physics",e),None)})
 }
    if let Some(Scenario::Beam { .. }) = prior {
        let mut m = prior.unwrap().clone();
        if let Some(c)=re(r"(?i)^(?:corrige|remplace|change)\s+(?:le |la )?(bras (?:gauche|droit)|masse (?:gauche|droite))\s*(?:à|par|en|=)\s*(.+)$").captures(t){if let Scenario::Beam{ml,ll,mr,lr}=&mut m{match normal(&c[1]).as_str(){"bras gauche"=>*ll=c[2].into(),"bras droit"=>*lr=c[2].into(),"masse gauche"=>*ml=c[2].into(),"masse droite"=>*mr=c[2].into(),_=>return None}}
 return Some(match beam(&m){Ok(r)=>(r,Some(m)),Err(e)=>(no("physics",e),None)})}
        if n.contains("quel cote descend") || n.contains("est elle equilibree") {
            return Some((beam(&m).unwrap_or_else(|e| no("physics", e)), None));
        }
    }
    if let Some(c)=re(r"(?i)(\d+(?:[.,]\d+)?\s*(?:kg|g))\s+de\s+sel\s+(?:entièrement\s+)?dissous\s+dans\s+(\d+(?:[.,]\d+)?\s*(?:kg|g))\s+d['’]eau").captures(t){
 if !n.contains("ferme")&&!n.contains("rien ne quitte")&&!n.contains("sans perte"){return Some((no("chemistry","les pertes ne sont pas bornées".into()),None))}
 let m=Scenario::Mixture{solute:c[1].into(),solvent:c[2].into(),volume:None};return Some(match mix(&m,false){Ok(r)=>(r,Some(m)),Err(e)=>(no("chemistry",e),None)})
 }
    if let Some(Scenario::Mixture { .. }) = prior {
        let mut m = prior.unwrap().clone();
        if let Some(c) = re(r"(?i)^(?:le )?volume final\s*(?:est de|est|=|:)\s*(.+)$").captures(t) {
            if let Scenario::Mixture { volume, .. } = &mut m {
                *volume = Some(c[1].into())
            }
            return Some(match mix(&m, true) {
                Ok(r) => (r, Some(m)),
                Err(e) => (no("chemistry", e), None),
            });
        }
        if t.to_lowercase().contains("g/l") || n.contains("concentration massique") {
            return Some((mix(&m, true).unwrap_or_else(|e| no("chemistry", e)), None));
        }
        if n.contains("fraction massique") || n.contains("masse du melange") {
            return Some((mix(&m, false).unwrap_or_else(|e| no("chemistry", e)), None));
        }
    }
    None
}
