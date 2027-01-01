//! Choose a coarticulation radius for the phrase, refine at every boundary.
//! Worth expresses a model prior, not a validation score.
use super::*;
use obrain_common::types::NodeId;
use this_brain::descent::{self, Below, Limits, Question, Scales};

struct Gestures<'a> {
    spans: &'a [Span<'a>],
    nominal: u32,
    edges: Vec<f32>,
    selected: u32,
    widths: Vec<u32>,
    persona: &'a CognitivePersona,
}

const RADII_MS: [u32; 5] = [4, 9, 16, 24, 32];
fn samples(ms: u32) -> u32 {
    (ms * RATE + 500) / 1000
}

impl Gestures<'_> {
    fn edge_radius(&self, i: usize, r: u32) -> u32 {
        let a = self.spans[i];
        let b = self.spans[i + 1];
        // Adjacent overlap regions may touch, but never cross.
        r.min(a.len() / 2).min(b.len() / 2)
    }
    fn wanted(&self, edge: Option<usize>) -> u32 {
        let Some(i) = edge else { return self.nominal };
        let pair = [self.spans[i].phone, self.spans[i + 1].phone];
        let stop = pair
            .iter()
            .any(|p| matches!(*p, "p" | "b" | "t" | "d" | "k" | "ɡ" | "g"));
        let goal = if pair.contains(&"sil") {
            samples(9)
        } else if stop {
            self.selected / 2
        } else {
            self.selected
        };
        // An abrupt dry step increases the preferred radius, not the available duration.
        self.edge_radius(i, goal + (self.edges[i].min(1.) * samples(8) as f32) as u32)
    }
}

impl Scales for Gestures<'_> {
    type Part = Option<usize>;
    fn question(&mut self, part: &Self::Part) -> Question {
        let target = self.wanted(*part);
        let ids: Vec<u32> = (0..RADII_MS.len() as u32).collect();
        let mut apart = Vec::new();
        let mut worth = Vec::new();
        for (i, &ms) in RADII_MS.iter().enumerate() {
            let r = part.map_or(samples(ms), |j| self.edge_radius(j, samples(ms)));
            let error = r.abs_diff(target);
            // Only a tie on integer sample error may consult an Obrain preference.
            let w = self.persona.knows_weight(NodeId(0x56_0100 + u64::from(ms)));
            let tie = (w.clamp(0., 1.) * 100.).round() as i64;
            worth.push((4096 - i64::from(error)) * 101 + tie);
            for j in 0..i {
                apart.push([j as u32, i as u32])
            }
        }
        Question {
            worth,
            apart,
            needs: vec![],
            one_of: vec![ids],
        }
    }
    fn settle(&mut self, part: &Self::Part, taken: &[u32]) -> Vec<Below<Self::Part>> {
        let radius = samples(RADII_MS[taken[0] as usize]);
        if let Some(i) = *part {
            self.widths[i] = self.edge_radius(i, radius);
            vec![]
        } else {
            self.selected = radius;
            (0..self.widths.len())
                .map(|i| Below {
                    part: Some(i),
                    left: 1,
                    because: taken.to_vec(),
                })
                .collect()
        }
    }
    fn unsettle(&mut self, part: &Self::Part, _: &[u32]) {
        if let Some(i) = *part {
            self.widths[i] = 0
        } else {
            self.selected = 0
        }
    }
}
pub(super) fn solve(
    spans: &[Span<'_>],
    original: &[Span<'_>],
    dry: Option<&[i16]>,
    intent: Intent,
    persona: &CognitivePersona,
) -> Result<(Vec<u32>, Descended), Error> {
    let edges = original
        .iter()
        .skip(1)
        .map(|p| {
            let i = p.first as usize;
            dry.map_or(0., |b| (b[i] as f32 - b[i - 1] as f32).abs() / 32768.)
        })
        .collect();
    let mut g = Gestures {
        spans,
        nominal: samples(23) * 1000 / intent.rate_milli,
        edges,
        selected: 0,
        widths: vec![0; spans.len() - 1],
        persona,
    };
    let limits = Limits {
        steps: 20_000_000,
        parts: spans.len(),
        ..Limits::default()
    };
    let proof = descent::descend(
        &mut g,
        vec![Below {
            part: None,
            left: 1,
            because: vec![],
        }],
        limits,
    )
    .map_err(|_| Error::Solver)?;
    if proof
        .scales
        .iter()
        .any(|s| s.proved != s.parts || s.cut != 0 || s.let_be != 0 || s.taken != s.parts)
        || proof.scales.iter().map(|s| s.parts).sum::<usize>() != spans.len()
    {
        return Err(Error::Solver);
    }
    Ok((g.widths, proof))
}
