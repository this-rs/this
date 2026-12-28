//! Convergence d'une vue alimentée par des changements et des lectures paginées.
//!
//! Une séquence appartient à **un abonnement**, après filtrage. Elle repart de
//! zéro à chaque ouverture, qui impose une relecture. Le transport envoie aussi
//! des points de contrôle périodiques, même au repos, pour révéler la perte du
//! dernier changement. Une perte en amont du compteur doit être signalée.
//!
//! La révision appartient à la **projection ordonnée entière** lue au même
//! instant que la page. Elle est opaque et ne se compare que par égalité.
//! Aucun lien numérique avec la séquence, aucune hypothèse de rejeu durable.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::hash::Hash;

/// Enveloppe additive pour [`crate::Change`] ou un contrat métier existant.
/// Le champ `stream_seq` est réservé et reste exact en JavaScript au-delà de 2^53.
#[derive(Debug, Serialize, Deserialize)]
pub struct Numbered<T = crate::Change> {
    pub stream_seq: String,
    #[serde(flatten)]
    pub event: T,
}

#[derive(Default, Debug)]
pub struct Sequence(u64);

impl Sequence {
    /// À épuisement, fermer et réabonner au lieu de réutiliser un numéro.
    pub fn issue<T>(&mut self, event: T) -> Option<Numbered<T>> {
        self.0 = self.0.checked_add(1)?;
        Some(self.checkpoint(event))
    }

    /// Ne consomme aucun numéro.
    pub fn checkpoint<T>(&self, event: T) -> Numbered<T> {
        Numbered {
            stream_seq: self.0.to_string(),
            event,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    Change,
    Missed,
    Checkpoint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Apply,
    Ignore,
    Refresh,
}

/// Un abonné par connexion. Après Refresh, invalider aussi les lectures en vol.
#[derive(Debug, Default)]
pub struct Continuity(u64);

impl Continuity {
    pub fn observe(&mut self, kind: Frame, seq: Option<&str>) -> Decision {
        use Decision::*;
        let Some(raw) = seq else {
            // Compatibilité avec un producteur sans numérotation.
            return if self.0 == 0 && kind == Frame::Change {
                Apply
            } else {
                Refresh
            };
        };
        let Ok(next) = raw.parse::<u64>() else {
            return Refresh;
        };
        if raw != next.to_string() || (next == 0 && kind != Frame::Checkpoint) {
            return Refresh;
        }
        if next <= self.0 {
            return Ignore;
        }
        let contiguous = next - self.0 == 1;
        self.0 = next;
        if contiguous && kind == Frame::Change {
            Apply
        } else {
            Refresh
        }
    }
}

/// Identité d'une intention de lecture, commune à toutes ses pages et tentatives.
/// Comparer au ticket courant avant chaque requête et avant publication.
#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub struct Generation(u64);

impl Generation {
    pub fn renew(&mut self) -> Self {
        self.0 = self.0.wrapping_add(1);
        *self
    }
}

/// Page existante enrichie par le stockage. Sans révision, seules les
/// incohérences structurelles sont détectables (compatibilité descendante).
#[derive(Debug, Serialize, Deserialize)]
pub struct Snapshot<P> {
    #[serde(flatten)]
    pub page: P,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

/// Assemblage privé jusqu'à obtention de toute la fenêtre demandée.
pub struct Prefix<T, K> {
    wanted: usize,
    items: Vec<T>,
    ids: HashSet<K>,
    version: Option<(usize, Option<String>)>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Conflict {
    Bounds,
    Version,
    Duplicate,
}

impl<T, K: Eq + Hash> Prefix<T, K> {
    pub fn new(wanted: usize) -> Self {
        Self {
            wanted,
            items: Vec::new(),
            ids: HashSet::new(),
            version: None,
        }
    }

    pub fn offset(&self) -> usize {
        self.items.len()
    }

    /// En cas de conflit, abandonner toute la lecture et repartir de zéro.
    pub fn append(
        mut self,
        offset: usize,
        items: Vec<T>,
        total: usize,
        revision: Option<String>,
        key: impl Fn(&T) -> K,
    ) -> Result<Self, Conflict> {
        let target = total.min(self.wanted);
        if offset != self.offset()
            || offset > target
            || items.len() > target - offset
            || (items.is_empty() && offset < target)
            || self.complete()
        {
            return Err(Conflict::Bounds);
        }
        if revision.as_deref() == Some("")
            || self
                .version
                .as_ref()
                .is_some_and(|(n, rev)| *n != total || *rev != revision)
        {
            return Err(Conflict::Version);
        }
        if !items.iter().all(|item| self.ids.insert(key(item))) {
            return Err(Conflict::Duplicate);
        }
        self.version = Some((total, revision));
        self.items.extend(items);
        Ok(self)
    }

    pub fn complete(&self) -> bool {
        self.version
            .as_ref()
            .is_some_and(|(n, _)| self.offset() == self.wanted.min(*n))
    }

    pub fn finish(self) -> Option<(Vec<T>, usize)> {
        if !self.complete() {
            return None;
        }
        Some((self.items, self.version?.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Change;
    use serde_json::json;

    #[test]
    fn change_keeps_its_shape_and_precision() {
        let mut seq = Sequence(1 << 53);
        let change = Change::deleted("note", "42");
        let value = serde_json::to_value(seq.issue(&change).unwrap()).unwrap();
        assert_eq!(
            value,
            json!({"entity":"note","op":"deleted","id":"42","stream_seq":"9007199254740993"})
        );
        assert_eq!(
            serde_json::from_value::<Numbered>(value).unwrap().event,
            change
        );
        assert_eq!(seq.checkpoint(()).stream_seq, "9007199254740993");
        assert!(Sequence(u64::MAX).issue(()).is_none());
    }

    #[test]
    fn repeated_gaps_lag_and_legacy_frames() {
        use Decision::*;
        let mut c = Continuity::default();
        assert_eq!(c.observe(Frame::Change, None), Apply);
        assert_eq!(c.observe(Frame::Missed, None), Refresh);
        for (kind, seq, expected) in [
            (Frame::Checkpoint, "0", Ignore),
            (Frame::Change, "1", Apply),
            (Frame::Change, "1", Ignore),
            (Frame::Change, "3", Refresh),
            (Frame::Change, "2", Ignore),
            (Frame::Missed, "4", Refresh),
            (Frame::Missed, "5", Refresh),
            (Frame::Checkpoint, "6", Refresh),
            (Frame::Checkpoint, "6", Ignore),
            (Frame::Checkpoint, "2", Ignore),
            (Frame::Change, "7", Apply),
            (Frame::Change, "08", Refresh),
            (Frame::Change, "?", Refresh),
        ] {
            assert_eq!(c.observe(kind, Some(seq)), expected);
        }
        assert_eq!(c.observe(Frame::Change, None), Refresh);
        assert_eq!(
            Continuity::default().observe(Frame::Change, Some("1")),
            Apply
        );
    }

    #[test]
    fn every_loss_is_detected_by_the_next_checkpoint_at_latest() {
        for mask in 0..4096 {
            let mut c = Continuity::default();
            let mut refresh = false;
            for n in 1..=12 {
                if mask & (1 << (n - 1)) == 0 {
                    refresh |= c.observe(Frame::Change, Some(&n.to_string())) == Decision::Refresh;
                }
            }
            refresh |= c.observe(Frame::Checkpoint, Some("12")) == Decision::Refresh;
            assert_eq!(refresh, mask != 0, "mask {mask}");
        }
    }

    #[test]
    fn all_or_nothing_even_when_size_and_ids_are_unchanged() {
        let start = || {
            Prefix::new(4)
                .append(0, vec![1, 2], 4, Some("A".into()), |i| *i)
                .unwrap()
        };
        assert!(start().finish().is_none());
        for (offset, items, total, rev, why) in [
            (2, vec![3, 4], 4, Some("B"), Conflict::Version),
            (2, vec![3, 4], 4, None, Conflict::Version),
            (2, vec![3], 3, Some("A"), Conflict::Version),
            (2, vec![2, 3], 4, Some("A"), Conflict::Duplicate),
            (2, vec![3, 3], 4, Some("A"), Conflict::Duplicate),
            (2, vec![], 4, Some("A"), Conflict::Bounds),
            (1, vec![3, 4], 4, Some("A"), Conflict::Bounds),
            (2, vec![3, 4, 5], 4, Some("A"), Conflict::Bounds),
        ] {
            assert_eq!(
                start()
                    .append(offset, items, total, rev.map(String::from), |i| *i)
                    .err(),
                Some(why)
            );
        }
        let done = start()
            .append(2, vec![3, 4], 4, Some("A".into()), |i| *i)
            .unwrap();
        assert_eq!(done.finish(), Some((vec![1, 2, 3, 4], 4)));
        let empty = Prefix::<u8, u8>::new(4)
            .append(0, vec![], 0, None, |i| *i)
            .unwrap();
        assert_eq!(empty.finish(), Some((vec![], 0)));
    }

    #[test]
    fn superseded_retry_cannot_publish() {
        let mut current = Generation::default();
        let initial = current.renew();
        let retry = current.renew();
        let deleted = current.renew();
        assert_ne!(initial, current);
        assert_ne!(retry, current);
        assert_eq!(deleted, current);
    }
}
