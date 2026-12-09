//! L'aléa du serveur : le générateur cryptographique du système d'exploitation.
//!
//! C'est la source qu'utilise `rand::rngs::OsRng` (`getrandom` : `getentropy` sur macOS,
//! `getrandom(2)` sur Linux). Les codes de vérification, tickets, identifiants de compte et
//! nonces internes en sortent tous. Aucun générateur déterministe n'est lié en production :
//! celui de `this_account::test_support` n'est compilé que pour les tests.

use this_account::Alea;

/// L'aléa du système. Sans état : un appel = une lecture de l'entropie du noyau.
#[derive(Debug, Default, Clone, Copy)]
pub struct AleaOs;

impl Alea for AleaOs {
    fn remplir(&mut self, octets: &mut [u8]) {
        // Une source d'entropie indisponible est une panne de la machine : on n'émet pas de
        // code prévisible à la place, on s'arrête.
        getrandom::fill(octets).expect("source d'aléa du système indisponible");
    }
}

/// `n` octets d'aléa du système.
pub fn octets(n: usize) -> Vec<u8> {
    let mut v = vec![0u8; n];
    AleaOs.remplir(&mut v);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deux_tirages_different() {
        assert_ne!(octets(32), octets(32));
    }
}
