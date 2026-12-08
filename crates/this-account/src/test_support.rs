//! Outils de test : horloge réglable, aléa **déterministe**, clés d'appareil valides.
//!
//! Compilé seulement pour les tests ou avec la feature `test-support`. L'aléa d'ici n'est
//! PAS cryptographique : un binaire de production ne doit jamais l'utiliser.

use crate::entites::CleAppareil;
use crate::{Alea, Horloge, Instant};
use std::sync::atomic::{AtomicI64, Ordering};

/// Une horloge que le test avance à la main.
#[derive(Debug, Default)]
pub struct HorlogeReglable(AtomicI64);

impl HorlogeReglable {
    pub fn a(ms: i64) -> Self {
        Self(AtomicI64::new(ms))
    }
    pub fn avancer_ms(&self, ms: i64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Horloge for HorlogeReglable {
    fn maintenant(&self) -> Instant {
        Instant(self.0.load(Ordering::SeqCst))
    }
}

impl<H: Horloge + ?Sized> Horloge for &H {
    fn maintenant(&self) -> Instant {
        (**self).maintenant()
    }
}

/// Un générateur xorshift64* : reproductible, NON cryptographique.
#[derive(Debug, Clone)]
pub struct AleaDeterministe(u64);

impl AleaDeterministe {
    pub fn new(graine: u64) -> Self {
        Self(graine.max(1))
    }
    fn suivant(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

impl Alea for AleaDeterministe {
    fn remplir(&mut self, octets: &mut [u8]) {
        for bloc in octets.chunks_mut(8) {
            let v = self.suivant().to_le_bytes();
            bloc.copy_from_slice(&v[..bloc.len()]);
        }
    }
}

/// Un aléa qui rejoue des octets fixés (pour forcer un code donné), puis des zéros.
#[derive(Debug, Clone, Default)]
pub struct AleaRejoue(pub Vec<u8>);

impl Alea for AleaRejoue {
    fn remplir(&mut self, octets: &mut [u8]) {
        for o in octets.iter_mut() {
            *o = if self.0.is_empty() {
                0
            } else {
                self.0.remove(0)
            };
        }
    }
}

/// Une clé publique d'appareil valide, dérivée d'une graine.
pub fn cle_appareil(graine: u8) -> CleAppareil {
    let signature = ed25519_dalek::SigningKey::from_bytes(&[graine; 32]);
    CleAppareil::depuis_octets(signature.verifying_key().to_bytes()).expect("clé valide")
}
