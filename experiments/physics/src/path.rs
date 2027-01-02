//! Stationary serial contacts with one common bath. The planner prices all
//! stages at inlet power. Only the ordered fold represents physical energy.
use crate::transfer::{Bank, Budget, Frame, MAX_ZONES, Medium, Offer, Receipt, Stop, Zone};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Power {
    pub watts: f64,
    /// Absolute uncertainty carried to the next request.
    pub radius_w: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub id: u32,
    pub revision: u64,
    pub density: u16,
    pub ntu: [f64; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThermalPath {
    pub stages: Vec<Contact>,
    pub inlet: Power,
    pub seconds: f64,
    pub tolerance_w: f64,
}

#[derive(Debug)]
pub struct Refusal {
    pub reason: Stop,
    /// Bill the native attempt even if its plan was refused.
    pub charged: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Output {
    outlet: Power,
    heat_j: f64,
}

pub struct PathReceipt {
    path: ThermalPath,
    budget: Budget,
    plan: Receipt,
    output: Output,
}

impl ThermalPath {
    fn overhead(&self) -> u64 {
        4 * self.stages.len() as u64
    }

    fn inherited(&self) -> f64 {
        // Extra roundoff allowance for division, products and summation.
        self.inlet.radius_w + self.inlet.watts * 1e-14 * self.stages.len() as f64
    }

    fn frame(&self) -> Result<Frame, Stop> {
        let Power { watts, radius_w } = self.inlet;
        if !(1..=MAX_ZONES).contains(&self.stages.len())
            || !(0.0..=1e6).contains(&self.tolerance_w)
            || !(0.0..=1e6).contains(&watts)
            || !(0.0..=watts).contains(&radius_w)
        {
            return Err(Stop::InvalidInput);
        }
        let inherited = self.inherited();
        let mut tolerance_w = self.tolerance_w - inherited;
        // Never admit a rounded-up remainder that would fail the fold.
        if tolerance_w + inherited > self.tolerance_w {
            tolerance_w = tolerance_w.next_down();
        }
        if tolerance_w < 0. {
            return Err(Stop::OutsideTolerance);
        }
        Ok(Frame {
            seconds: self.seconds,
            tolerance_w,
            zones: self
                .stages
                .iter()
                .map(|s| Zone {
                    id: s.id,
                    revision: s.revision,
                    medium: Medium::Cooling { ntu: s.ntu },
                    density: s.density,
                    incoming_w: watts,
                })
                .collect(),
        })
    }

    fn fold(&self, plan: &Receipt) -> Result<Output, Stop> {
        let balances = &plan.transfer()?.balances;
        let p = self.inlet.watts;
        let mut watts = p;
        let mut heat_w = 0.;
        let mut bound = 0.;
        // Passivity bounds each nominal stage input by p. Summing the
        // artificial frame energies would count that input once per stage.
        for b in balances {
            let ratio = if p == 0. { 0. } else { watts / p };
            heat_w += ratio * b.diverted_w;
            watts = ratio * b.outgoing_w;
            bound += b.offer.error_w;
        }
        let radius_w = self.inherited() + bound;
        let heat_j = heat_w * self.seconds;
        if radius_w > self.tolerance_w
            || !(0.0..=p).contains(&watts)
            || ((p - watts) * self.seconds - heat_j).abs() > 1e-12 * p * self.seconds
        {
            return Err(Stop::InvalidBalance);
        }
        Ok(Output {
            outlet: Power { watts, radius_w },
            heat_j,
        })
    }

    /// One solve, one common error envelope and one global tariff.
    pub fn advance(&self, bank: &mut Bank, budget: Budget) -> Result<PathReceipt, Refusal> {
        let reject = |reason| Refusal { reason, charged: 0 };
        let frame = self.frame().map_err(reject)?;
        let total = budget
            .total
            .checked_sub(self.overhead())
            .ok_or_else(|| reject(Stop::Budget))?;
        let plan = bank
            .prepare(&frame, Budget { total, ..budget })
            .map_err(reject)?;
        let output = self.fold(&plan).map_err(|reason| Refusal {
            reason,
            charged: self.overhead() + plan.charged(),
        })?;
        bank.publish(&plan);
        Ok(PathReceipt {
            path: self.clone(),
            budget,
            plan,
            output,
        })
    }
}

impl PathReceipt {
    pub fn outlet(&self) -> Power {
        self.output.outlet
    }

    pub fn heat_j(&self) -> f64 {
        self.output.heat_j
    }

    /// Bound for each port separately, not two independent uncertainties.
    pub fn error_j(&self) -> f64 {
        self.outlet().radius_w * self.path.seconds
    }

    pub fn charged(&self) -> u64 {
        self.path.overhead() + self.plan.charged()
    }

    /// Selected offers in physical order, with conservative inlet-power bounds.
    pub fn offers(&self) -> impl Iterator<Item = Offer> + '_ {
        self.plan
            .transfer()
            .expect("admitted plan")
            .balances
            .iter()
            .map(|b| b.offer)
    }

    pub fn verify(&self, path: &ThermalPath, steps: u64) -> bool {
        // The frame binds the power and contacts, but carries only the
        // remaining tolerance after rounding away the original radius.
        path == &self.path
            && path.inlet.radius_w.to_bits() == self.path.inlet.radius_w.to_bits()
            && path.tolerance_w.to_bits() == self.path.tolerance_w.to_bits()
            && self.charged() <= self.budget.total
            && path.frame().is_ok_and(|f| self.plan.verify(&f, steps))
            && path.fold(&self.plan) == Ok(self.output)
    }
}
