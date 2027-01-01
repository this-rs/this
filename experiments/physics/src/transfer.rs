//! One stationary, bounded frame of independent one-metre channels.
//! The host compiles a flux-error contract into #722. Only its native
//! optimum is executed. See TRANSFER.md for assumptions and units.
use crate::{
    Conclusion, Request, Session, State,
    material::Material,
    registry::{Law, VERSION, contract},
};
use this_inert_generator::descent::composition::{Part, Port, Problem, Report, Variant};

pub const MAX_ZONES: usize = 8;
const ROUNDING: f64 = 1e-12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Medium {
    /// Alternating vacuum / same dielectric, incoherent normal incidence.
    Optical(Material),
    /// Passive identical contacts with a fixed bath. NTU is dimensionless.
    Cooling { ntu: [f64; 2] },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    pub id: u32,
    pub revision: u64,
    pub medium: Medium,
    /// Interfaces or contacts per metre, not floating-point samples.
    pub density: u16,
    /// Radiant power or incoming excess enthalpy rate relative to the bath.
    pub incoming_w: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub zones: Vec<Zone>,
    pub seconds: f64,
    /// Bound on the sum of absolute outlet power errors, in watts.
    pub tolerance_w: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// Across construction, native search, proof, checks and all kernels.
    pub total: u64,
    /// Optional tighter ceiling on the physical work within total.
    pub kernels: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Index(Law),
    Euler,
    Exponential,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offer {
    pub method: Method,
    pub error_w: f64,
    pub cost: u32,
    pub cached: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Balance {
    pub zone: Zone,
    pub offer: Offer,
    pub index: Option<f64>,
    pub outgoing_w: f64,
    /// Reflection or heat delivered to the bath, not another outlet.
    pub diverted_w: f64,
}

impl Balance {
    pub fn residual_w(&self) -> f64 {
        self.zone.incoming_w - self.outgoing_w - self.diverted_w
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transfer {
    pub balances: Vec<Balance>,
    pub incoming_j: f64,
    pub outgoing_j: f64,
    pub diverted_j: f64,
    pub error_j: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    InvalidInput,
    Budget,
    Unsettled,
    OutsideTolerance,
    InvalidBalance,
    NativeError,
}

#[derive(Default)]
pub struct Bank {
    native: Session,
    // Only the last fully admitted and balanced frame. No external writes.
    last: Vec<Balance>,
}

pub struct Receipt {
    frame: Frame,
    budget: Budget,
    offers: Vec<[Offer; 2]>,
    report: Report,
    charged: u64,
    result: Result<Transfer, Stop>,
}

impl Zone {
    // Same envelope for both families: incident power × count ×
    // sensitivity × (input uncertainty + local approximation error).
    fn offers(self, hit: Option<Method>) -> Result<[Offer; 2], Stop> {
        if self.id == 0
            || self.revision == 0
            || !(1..=128).contains(&self.density)
            // Leave room for nonzero roundoff allowances even after dt.
            || (self.incoming_w != 0. && !(1e-250..=1e6).contains(&self.incoming_w))
        {
            return Err(Stop::InvalidInput);
        }
        let (methods, sensitivity, input, local) = match self.medium {
            Medium::Optical(m) => {
                let [lo, hi] = m.loading().ok_or(Stop::InvalidInput)?;
                // No exact index evaluation during selection. n'(x) <= 2.
                (
                    [
                        Method::Index(Law::Dilute),
                        Method::Index(Law::LorentzLorenz),
                    ],
                    0.04,
                    hi - lo,
                    2. * hi * hi,
                )
            }
            Medium::Cooling { ntu: [lo, hi] } if 0. <= lo && lo <= hi && hi <= 0.05 => (
                [Method::Euler, Method::Exponential],
                1.,
                (hi - lo) / 2.,
                hi * hi / 2.,
            ),
            _ => return Err(Stop::InvalidInput),
        };
        Ok(std::array::from_fn(|i| {
            let method = methods[i];
            let cached = hit == Some(method);
            let work = match method {
                Method::Index(law) => contract(law).cost,
                Method::Euler => 1,
                Method::Exponential => 4,
            };
            let model = if i == 0 { local } else { 0. };
            let error_w = self.incoming_w
                * (f64::from(self.density) * sensitivity * (input + model + ROUNDING) + ROUNDING);
            Offer {
                method,
                error_w,
                cost: if cached { 1 } else { work + 1 },
                cached,
            }
        }))
    }

    fn key(self) -> String {
        let material = match self.medium {
            Medium::Optical(m) => Request {
                state: State::Optics(m),
                tolerance: 0.,
                max_cost: 0,
            }
            .key(),
            Medium::Cooling { ntu: [l, h] } => format!("{:x}/{:x}", l.to_bits(), h.to_bits()),
        };
        format!(
            "{}/{}/{:x}/{material}",
            self.id,
            self.density,
            self.incoming_w.to_bits()
        )
    }

    fn evaluate(self, offer: Offer) -> Result<Balance, Stop> {
        let count = f64::from(self.density);
        let (fraction, loss, index) = match (self.medium, offer.method) {
            (Medium::Optical(m), Method::Index(law)) => {
                let delta = law.index_excess(m).ok_or(Stop::InvalidInput)?;
                let n = 1. + delta;
                let r = count * delta.powi(2) / (4. * n);
                (1. / (1. + r), r / (1. + r), Some(n))
            }
            (Medium::Cooling { ntu: [l, h] }, method) => {
                let u = (l + h) * 0.5;
                // Evaluate both ports without subtracting nearly equal powers.
                let log_t = match method {
                    Method::Euler => count * (-u).ln_1p(),
                    Method::Exponential => -count * u,
                    _ => return Err(Stop::InvalidInput),
                };
                (log_t.exp(), -log_t.exp_m1(), None)
            }
            _ => return Err(Stop::InvalidInput),
        };
        if !(0.0..=1.).contains(&fraction) || !(0.0..=1.).contains(&loss) {
            return Err(Stop::InvalidBalance);
        }
        Ok(Balance {
            zone: self,
            offer,
            index,
            outgoing_w: self.incoming_w * fraction,
            diverted_w: self.incoming_w * loss,
        })
    }
}

// Encode only the minimal over-tolerance sets of coarse choices. Fine
// errors are no greater, so every superset would give a redundant clause.
// This is a bounded relation compiler; it makes no selection or cost search.
fn exclusions(offers: &[[Offer; 2]], tol: f64) -> Vec<Vec<(usize, usize)>> {
    let mut bad = vec![false; 1 << offers.len()];
    let mut rows = Vec::new();
    for mask in 0..bad.len() {
        let coarse = |i: usize| mask & (1 << i) != 0;
        let error: f64 = offers
            .iter()
            .enumerate()
            .map(|(i, o)| o[usize::from(!coarse(i))].error_w)
            .sum();
        if error <= tol {
            continue;
        }
        if mask == 0 {
            // Even the fine floor fails. Deny both choices of one part.
            return vec![vec![(0, 0)], vec![(0, 1)]];
        }
        bad[mask] = true;
        let indices = (0..offers.len()).filter(|&i| coarse(i));
        if !indices.clone().any(|i| bad[mask ^ (1 << i)]) {
            rows.push(indices.map(|i| (i, 0)).collect());
        }
    }
    rows
}

impl Frame {
    fn compile(&self, hits: &[Option<Method>]) -> Result<(Problem, Vec<[Offer; 2]>), Stop> {
        if !(1..=MAX_ZONES).contains(&self.zones.len())
            || hits.len() != self.zones.len()
            || !(1e-6..=1.).contains(&self.seconds)
            || !(0.0..=1e6).contains(&self.tolerance_w)
        {
            return Err(Stop::InvalidInput);
        }
        let mut p = Problem {
            id: "passive_flux_v1".into(),
            revision: VERSION,
            ..Problem::default()
        };
        let mut offers = Vec::new();
        let mut inputs = std::collections::BTreeMap::new();
        for (i, (&zone, &hit)) in self.zones.iter().zip(hits).enumerate() {
            if self.zones[..i].iter().any(|z| z.id == zone.id) {
                return Err(Stop::InvalidInput);
            }
            let pair = zone.offers(hit)?;
            let kind = match zone.medium {
                Medium::Optical(_) => "optical_split_w",
                Medium::Cooling { .. } => "thermal_split_w",
            };
            inputs.insert(
                format!("zone_{i}"),
                Port {
                    part: i,
                    kind: kind.into(),
                },
            );
            p.parts.push(Part {
                id: zone.key(),
                revision: zone.revision,
                scale: 0,
                kind: kind.into(),
                inputs: Default::default(),
                options: pair
                    .map(|o| Variant {
                        tool: format!("{:?}", o.method),
                        value: format!("{:?}", o.method),
                        cost: o.cost,
                    })
                    .into(),
            });
            offers.push(pair);
        }
        // Project whether at least one fine kernel is necessary across
        // all feasible assignments. A cheaper plan alone cannot prove it.
        p.target = offers.len();
        p.parts.push(Part {
            id: format!(
                "balance/{:x}/{:x}",
                self.seconds.to_bits(),
                self.tolerance_w.to_bits()
            ),
            revision: VERSION,
            scale: 1,
            kind: "energy_j".into(),
            inputs,
            options: ["effective_only", "refined"]
                .map(|v| Variant {
                    tool: "integrate".into(),
                    value: v.into(),
                    cost: 0,
                })
                .into(),
        });
        p.forbidden = exclusions(&offers, self.tolerance_w);
        for i in 0..p.target {
            p.forbidden.push(vec![(i, 1), (p.target, 0)]);
        }
        let mut no_fine: Vec<_> = (0..p.target).map(|i| (i, 0)).collect();
        no_fine.push((p.target, 1));
        p.forbidden.push(no_fine);
        Ok((p, offers))
    }

    fn admission(&self, budget: Budget) -> Result<(u64, u64), Stop> {
        let n = self.zones.len();
        if !(1..=MAX_ZONES).contains(&n) {
            return Err(Stop::InvalidInput);
        }
        // Structural tariffs for validation, bounded cache probing, encoding
        // and aggregation, then equal native allowances for steps and checks.
        let host = n as u64 * (MAX_ZONES as u64 + 4 + (1 << n));
        let reserve = u64::from(budget.kernels).min(5 * n as u64);
        let steps = budget
            .total
            .checked_sub(host + reserve)
            .ok_or(Stop::Budget)?
            / 2;
        Ok((host, steps))
    }

    fn integrate(&self, balances: Vec<Balance>) -> Result<Transfer, Stop> {
        let mut out = Transfer {
            balances,
            incoming_j: 0.,
            outgoing_j: 0.,
            diverted_j: 0.,
            error_j: 0.,
        };
        let mut error = 0.;
        for b in &out.balances {
            if b.residual_w().abs() > ROUNDING * b.zone.incoming_w {
                return Err(Stop::InvalidBalance);
            }
            out.incoming_j += b.zone.incoming_w * self.seconds;
            out.outgoing_j += b.outgoing_w * self.seconds;
            out.diverted_j += b.diverted_w * self.seconds;
            error += b.offer.error_w;
        }
        out.error_j = error * self.seconds;
        if error > self.tolerance_w
            || (out.incoming_j - out.outgoing_j - out.diverted_j).abs() > ROUNDING * out.incoming_j
        {
            return Err(Stop::InvalidBalance);
        }
        Ok(out)
    }
}

// A failed admission still pays for the work used to reach the refusal.
fn admission_result(report: &Report, budget: Budget, host: u64) -> (Result<&[usize], Stop>, u64) {
    let w = &report.work;
    let charged = host + w.greedy_steps + w.search_steps + w.proof_steps + w.checks;
    match report.conclusion {
        Conclusion::Impossible => return (Err(Stop::OutsideTolerance), charged),
        Conclusion::Unknown => return (Err(Stop::Unsettled), charged),
        _ => {}
    }
    let Some(plan) = report.plan.as_ref().filter(|p| p.optimal) else {
        return (Err(Stop::Unsettled), charged);
    };
    if plan.cost > budget.kernels.into() || plan.cost > budget.total.saturating_sub(charged) {
        return (Err(Stop::Budget), charged);
    }
    (Ok(&plan.selected), charged + plan.cost)
}

impl Bank {
    pub fn advance(&mut self, frame: &Frame, budget: Budget) -> Result<Receipt, Stop> {
        let receipt = self.prepare(frame, budget)?;
        self.publish(&receipt);
        Ok(receipt)
    }

    // A serial consumer must validate its physical fold before publishing
    // the stage results. Solver-internal plan reuse is separate.
    pub(crate) fn publish(&mut self, receipt: &Receipt) {
        if let Ok(transfer) = receipt.transfer() {
            self.last.clone_from(&transfer.balances);
        }
    }

    pub(crate) fn prepare(&mut self, frame: &Frame, budget: Budget) -> Result<Receipt, Stop> {
        let (host, steps) = frame.admission(budget)?;
        let cached: Vec<_> = frame
            .zones
            .iter()
            .map(|z| {
                self.last
                    .iter()
                    .find(|b| b.zone == *z && b.zone.key() == z.key())
            })
            .collect();
        let hits: Vec<_> = cached.iter().map(|b| b.map(|x| x.offer.method)).collect();
        let (problem, offers) = frame.compile(&hits)?;
        let report = self
            .native
            .solve(&problem, steps)
            .map_err(|_| Stop::NativeError)?;
        let (decision, charged) = admission_result(&report, budget, host);
        let result = match decision {
            Err(e) => Err(e),
            Ok(indices) => {
                let mut balances = Vec::new();
                for (i, &zone) in frame.zones.iter().enumerate() {
                    let offer = offers[i][indices[i]];
                    let b = match cached[i] {
                        Some(old) if offer.cached => Balance { offer, ..*old },
                        _ => zone.evaluate(offer)?,
                    };
                    balances.push(b);
                }
                frame.integrate(balances)
            }
        };
        Ok(Receipt {
            frame: frame.clone(),
            budget,
            offers,
            report,
            charged,
            result,
        })
    }
}

impl Receipt {
    pub fn report(&self) -> &Report {
        &self.report
    }
    pub fn offers(&self) -> &[[Offer; 2]] {
        &self.offers
    }
    pub fn charged(&self) -> u64 {
        self.charged
    }
    pub fn transfer(&self) -> Result<&Transfer, Stop> {
        self.result.as_ref().map_err(|e| *e)
    }

    /// Separate cold audit: replay the archived planning problem, then
    /// recompute every selected kernel, including every cache hit.
    pub fn verify(&self, frame: &Frame, steps: u64) -> bool {
        if frame != &self.frame {
            return false;
        }
        let hits: Vec<_> = self
            .offers
            .iter()
            .map(|pair| pair.iter().find(|o| o.cached).map(|o| o.method))
            .collect();
        let Ok((problem, offers)) = frame.compile(&hits) else {
            return false;
        };
        if offers != self.offers
            || !self.report.verify(&problem, steps)
            || self.charged > self.budget.total
        {
            return false;
        }
        let Ok((host, allowance)) = frame.admission(self.budget) else {
            return false;
        };
        let (decision, charged) = admission_result(&self.report, self.budget, host);
        if self.report.allowance() != allowance || charged != self.charged {
            return false;
        }
        let replay = decision.and_then(|indices| {
            let balances = frame
                .zones
                .iter()
                .enumerate()
                .map(|(i, z)| z.evaluate(offers[i][indices[i]]))
                .collect::<Result<_, _>>()?;
            frame.integrate(balances)
        });
        replay == self.result
    }
}
