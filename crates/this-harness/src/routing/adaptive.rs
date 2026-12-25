//! Projection des tours Auto attestés. L'hôte garde le journal et l'autorité
//! sur la paire servie. Aucune entrée/sortie ni révision à la lecture des bras.
use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{ArmKey, ArmStats, is_auto_model};

pub const WINDOW: u32 = 50;
const MAX_FIRST_MS: u64 = 30_000;
const VOTE_WEIGHT: f64 = 3.0;

/// Faits issus d'une entrée du journal du noyau, jamais d'une décision seule.
/// L'autorité de l'hôte vérifie le run, la requête et la paire avant insertion.
pub struct AttestedTurn<'a> {
    pub decision: u128,
    pub provider: &'a str,
    pub model: &'a str,
    pub served: &'a str,
    pub manual: bool,
    /// Absente dans les anciens journaux. Ne pas l'assimiler à du texte.
    pub images: Option<bool>,
    pub stop: &'a str,
    pub doubt: bool,
    pub first_ms: Option<u64>,
    pub vote: Option<&'a str>,
}

/// Le format IPC du bilan historique d'Atelier.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub reussis: u32,
    pub rates: u32,
    pub premier_mot_somme_ms: u64,
    pub premier_mot_n: u32,
    #[serde(default)]
    pub utiles: u32,
    #[serde(default)]
    pub a_cote: u32,
}

impl Totals {
    pub fn tours(&self) -> u32 {
        self.reussis.saturating_add(self.rates)
    }

    fn observe(&mut self, turn: &AttestedTurn<'_>, completed: bool) {
        if self.tours() >= WINDOW {
            return;
        }
        self.reussis += u32::from(completed);
        self.rates += u32::from(!completed);
        if let Some(ms) = turn.first_ms {
            self.premier_mot_somme_ms += ms.min(MAX_FIRST_MS);
            self.premier_mot_n += 1;
        }
        match turn.vote {
            Some("utile") => self.utiles += 1,
            Some("a_cote") => self.a_cote += 1,
            _ => {}
        }
    }

    fn arm(&self, key: ArmKey) -> Option<ArmStats> {
        let n = self.tours();
        if !(1..=WINDOW).contains(&n)
            || self.utiles.saturating_add(self.a_cote) > n
            || self.premier_mot_n > n
            || self.premier_mot_somme_ms > u64::from(self.premier_mot_n) * MAX_FIRST_MS
        {
            return None;
        }
        let weight = |count, votes| 1.0 + f64::from(count) + VOTE_WEIGHT * f64::from(votes);
        let mut arm = ArmStats::fresh(
            key,
            weight(self.reussis, self.utiles),
            weight(self.rates, self.a_cote),
        );
        arm.n = u64::from(n);
        arm.latency_sum_ms = self.premier_mot_somme_ms;
        arm.latency_n = u64::from(self.premier_mot_n);
        Some(arm)
    }
}

/// Les trois fenêtres sont indépendantes. Les deux nouvelles sont facultatives
/// pour qu'une ancienne coquille et une ancienne page restent lisibles.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairReport {
    pub provider: String,
    pub model: String,
    #[serde(flatten)]
    pub global: Totals,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avec_image: Option<Totals>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sans_image: Option<Totals>,
}

/// Une projection par lecture du journal, du plus récent au plus ancien.
/// L'identifiant de décision est unique dans le périmètre de l'autorité.
#[derive(Default)]
pub struct Projection {
    seen: HashSet<u128>,
    pairs: BTreeMap<(String, String), PairReport>,
}

impl Projection {
    pub fn push(&mut self, turn: AttestedTurn<'_>) {
        if !self.seen.insert(turn.decision)
            || turn.manual
            || turn.provider.trim().is_empty()
            || is_auto_model(turn.model)
            || !crate::served_matches(turn.model, turn.served)
        {
            return;
        }
        // Une fin sans doute est une observation d'exécution. Seul l'avis
        // explicite apporte un jugement de la personne sur l'utilité.
        let completed = match turn.stop {
            "done" => !turn.doubt,
            "failed" | "budget" => false,
            _ => return,
        };
        let report = self
            .pairs
            .entry((turn.provider.to_owned(), turn.model.to_owned()))
            .or_insert_with_key(|(provider, model)| PairReport {
                provider: provider.clone(),
                model: model.clone(),
                ..Default::default()
            });
        report.global.observe(&turn, completed);
        let slot = match turn.images {
            Some(true) => &mut report.avec_image,
            Some(false) => &mut report.sans_image,
            None => return,
        };
        slot.get_or_insert_default().observe(&turn, completed);
    }

    pub fn reports(self) -> Vec<PairReport> {
        self.pairs.into_values().collect()
    }
}

/// Une seule fenêtre par choix. En l'absence de toute information de
/// modalité on retrouve le bilan historique. Si seule l'autre modalité
/// a été vue, la nouvelle démarre à l'a priori du scoreur.
pub fn arms(reports: &[PairReport], class: &str, images: Option<bool>) -> Vec<ArmStats> {
    reports
        .iter()
        .filter_map(|b| {
            let stats = match images {
                None => &b.global,
                Some(_) if b.avec_image.is_none() && b.sans_image.is_none() => &b.global,
                Some(true) => b.avec_image.as_ref()?,
                Some(false) => b.sans_image.as_ref()?,
            };
            stats.arm(ArmKey::new(class, &b.provider, &b.model))
        })
        .collect()
}
