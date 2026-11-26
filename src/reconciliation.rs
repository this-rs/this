//! Contrat de réconciliation de l'autorité durable — composant RÉUTILISABLE.
//!
//! Ce module extrait, hors des tests, la chaîne d'autorité mesurée dans
//! `tests/h3_v2_chaine_autorite.rs` : un enregistrement original versionné et un
//! verdict de réconciliation qui compare la résolution à CET enregistrement (pas au
//! seul résultat de `resoudre_reference`).
//!
//! # Taxonomie préservée (K / F / V / G / E / B)
//! - **K** : identité logique de l'opération, construite par le consommateur, stable
//!   entre tentatives d'une même opération. Jamais lisible dans la référence.
//! - **F** : empreinte de transformation (`TransformationPrete::empreinte()`) — signature
//!   de CONTENU, PAS une identité. Ne pas dédupliquer par empreinte.
//! - **V** : versions des dépendances (hors périmètre de ce module, portées par l'appelant).
//! - **G** : génération de tentative (`this_harness::attribution::Attribution::reserver`).
//! - **E** : événement physique engagé — l'estampille `(auteur, horloge)` = writer_id + HLC,
//!   portée par les octets de la `ReferenceTentative`.
//! - **D** : domaine de stockage (hors-bande) — l'identité de la BASE. N'apparaît
//!   NULLE PART dans la référence : le consommateur la conserve hors-bande.
//! - **W** : écrivain (writer_id / auteur du store). PAS un domaine : deux bases
//!   peuvent partager le même `writer.id` (collision HLC, obrain 62ecd940).
//!
//! La référence (T/E) porte auteur/horloge/cible/effets, mais NI K, NI F, NI V, NI G,
//! NI D (domaine de stockage) : ces cinq relèvent de l'enregistrement du consommateur,
//! et seule la comparaison à l'enregistrement les vérifie. La référence ne constitue
//! JAMAIS sa propre preuve d'origine : `writer.id` ne discrimine pas les bases.
//!
//! # Delta EffetResolu (a5447cc6)
//! Le contenu courant des effets est désormais CONSOMMÉ depuis l'observation
//! canonique `EffetResolu.valeur_courante` (même lecture sous le verrou de nœud
//! que `estampille_courante`) — la seconde lecture indépendante `lire_i64`
//! (`get_node_property`) est SUPPRIMÉE. L'association se fait PAR CLÉ, jamais par
//! position. Les valeurs d'effet sont encodées telles quelles (Int64 / Float64 /
//! Bytes) : aucune conversion arbitraire vers Int64.
//!
//! # Delta collision HLC + conversion d'erreur (secondaire, 62ecd940 / 6535ddbd)
//! - Le DOMAINE DE STOCKAGE (`domaine`) est une identité DISTINCTE de l'écrivain
//!   (`writer_id`), conservée HORS-BANDE : `reconcilier` ne peut PAS la prouver
//!   depuis la référence (`writer.id` ne discrimine pas les bases — collision HLC).
//! - `valeur_courante == None` signifie tombstone / absente / ressource
//!   inexistante, JAMAIS une erreur de lecture : une erreur remonte en `Err` via
//!   `resoudre_reference` (6535ddbd), jamais convertie en absence.

use std::sync::Arc;

use obrain_common::types::{NodeId, Value};
use obrain_substrate::{IntegriteTentative, ReferenceTentative, ResolutionTentative};
use this_harness::attribution::RésolutionBackend;

/// Magic des octets d'un enregistrement encodé.
pub const ENREGISTREMENT_MAGIC: [u8; 4] = *b"OBRR";
/// Version courante du format d'encodage.
///
/// v4 (delta collision HLC) : ajout du champ `domaine` (domaine de stockage
/// hors-bande) et renommage `backend` → `ecrivain`. Les enregistrements v2/v3
/// sont refusés (`VersionInconnue`), jamais réinterprétés.
pub const ENREGISTREMENT_VERSION: u32 = 4;

/// Balises de type pour l'encodage d'une valeur d'effet. Seuls Int64, Float64 et
/// Bytes sont représentés : tout autre variant de `Value` est REFUSÉ (jamais
/// converti ni réduit à Int64).
const TAG_VALEUR_INT64: u8 = 0x01;
const TAG_VALEUR_FLOAT64: u8 = 0x02;
const TAG_VALEUR_BYTES: u8 = 0x03;

/// L'enregistrement original durable du consommateur — la chaîne d'autorité.
/// Un SEUL bloc cohérent (pas deux fichiers qui peuvent diverger).
#[derive(Debug, Clone, PartialEq)]
pub struct EnregistrementOriginal {
    pub version: u32,
    /// Identité logique K.
    pub k: String,
    /// Domaine de stockage D — l'identité de la BASE (hors-bande). N'apparaît
    /// NULLE PART dans la référence : le consommateur la conserve hors-bande.
    /// `reconcilier` ne la vérifie PAS (indémontrable depuis la référence) :
    /// la preuve du domaine est la responsabilité du CONSOMMATEUR.
    pub domaine: String,
    /// Écrivain W (writer_id / auteur du store qui a produit la référence).
    /// PAS un domaine de stockage : deux bases peuvent partager le même
    /// `writer.id` (collision HLC). Ne fusionnez pas les deux identités.
    pub ecrivain: u64,
    /// Génération de tentative G.
    pub generation: u64,
    /// Identifiant de décision (decision_id) — distinct de K : K est l'identité
    /// LOGIQUE stable entre tentatives, decision_id est l'identifiant physique
    /// du tour. Sa durabilité (unicité + stabilité après redémarrage) relève du
    /// contrat du consommateur, pas de ce codec.
    pub decision_id: u128,
    /// Autorité CONSOMMATEUR (l'instance d'`Attribution` qui a réservé), distincte
    /// de l'autorité BACKEND (writer_id) portée par la référence.
    pub autorite_consommateur: u64,
    /// Cible originale.
    pub cible: NodeId,
    /// Effets attendus (clé + contenu) — fournis par le consommateur, PAS une constante.
    /// Le contenu est une `Value` (Int64 / Float64 / Bytes), jamais réduit à Int64.
    pub effets_attendus: Vec<(String, Value)>,
    /// Octets de la `ReferenceTentative` (E) — conservés AVANT publication.
    pub reference_bytes: Vec<u8>,
}

/// Verdict de réconciliation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerdictReconciliation {
    /// Intégral, canonique, contenu conforme → l'effet original est en place.
    Confirme,
    /// Intégral (engagé) mais masqué ET contenu courant conforme → pas incompatible.
    EngageMasqueCompatible,
    /// Contenu courant RELU et DIFFÉRENT de l'attendu (incompatibilité de contenu).
    Incompatible,
    /// Intégrité PARTIELLE : au moins un effet engagé, au moins un non retrouvé.
    /// N'est PAS une incompatibilité de contenu.
    Partielle,
    /// La référence résolue n'est pas celle de l'enregistrement (substitution).
    Substitution,
    /// La liste des effets est incomplète (clé amputée).
    Incomplet,
    /// Jamais engagé ou compacté — jamais une absence définitive.
    Indetermine,
}

impl VerdictReconciliation {
    /// Projection PARTIELLE vers le verdict du backend. Les correspondances non
    /// ambiguës sont projetées : `Confirme` → `EffetConfirme`, `Indetermine` →
    /// `Indetermine` (jamais `AbsenceDefinitive`), `Incompatible` (contenu relu ≠
    /// attendu) → `Incompatible`. Les verdicts NUANCÉS (`EngageMasqueCompatible`,
    /// `Partielle`, `Substitution`, `Incomplet`) renvoient `None` : ils exigent une
    /// DÉCISION EXPLICITE du consommateur et ne doivent jamais être écrasés en
    /// `Incompatible` ni en `EffetConfirme`.
    pub fn vers_backend(&self) -> Option<RésolutionBackend> {
        match self {
            VerdictReconciliation::Confirme => Some(RésolutionBackend::EffetConfirme),
            VerdictReconciliation::Indetermine => Some(RésolutionBackend::Indetermine),
            VerdictReconciliation::Incompatible => Some(RésolutionBackend::Incompatible),
            _ => None,
        }
    }
}

/// Erreur d'encodage d'un enregistrement — nommée, jamais de panique.
#[derive(Debug, Clone, PartialEq)]
pub enum EncodageEnregistrement {
    /// Valeur d'effet d'un type que le format ne représente pas (seuls Int64,
    /// Float64 et Bytes sont encodés). Refusée, jamais convertie.
    ValeurNonRepresentable(String),
}

/// Erreur de décodage d'un enregistrement — nommée, jamais de panique.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodageEnregistrement {
    /// Troncature, dépassement, clé non UTF-8, octets excédentaires.
    Malforme(String),
    /// Version inconnue : l'enregistrement est refusé, pas ignoré.
    VersionInconnue(u32),
    /// Balise de valeur inconnue : le format ne décode que Int64 / Float64 / Bytes.
    ValeurNonRepresentable(String),
}

fn lire_u32_le(o: &[u8], pos: &mut usize) -> Result<u32, DecodageEnregistrement> {
    let fin = pos
        .checked_add(4)
        .ok_or_else(|| DecodageEnregistrement::Malforme("dépassement u32".into()))?;
    let t = o
        .get(*pos..fin)
        .ok_or_else(|| DecodageEnregistrement::Malforme("troncature u32".into()))?;
    *pos = fin;
    let mut b = [0u8; 4];
    b.copy_from_slice(t);
    Ok(u32::from_le_bytes(b))
}

fn lire_u64_le(o: &[u8], pos: &mut usize) -> Result<u64, DecodageEnregistrement> {
    let fin = pos
        .checked_add(8)
        .ok_or_else(|| DecodageEnregistrement::Malforme("dépassement u64".into()))?;
    let t = o
        .get(*pos..fin)
        .ok_or_else(|| DecodageEnregistrement::Malforme("troncature u64".into()))?;
    *pos = fin;
    let mut b = [0u8; 8];
    b.copy_from_slice(t);
    Ok(u64::from_le_bytes(b))
}

fn lire_u128_le(o: &[u8], pos: &mut usize) -> Result<u128, DecodageEnregistrement> {
    let fin = pos
        .checked_add(16)
        .ok_or_else(|| DecodageEnregistrement::Malforme("dépassement u128".into()))?;
    let t = o
        .get(*pos..fin)
        .ok_or_else(|| DecodageEnregistrement::Malforme("troncature u128".into()))?;
    *pos = fin;
    let mut b = [0u8; 16];
    b.copy_from_slice(t);
    Ok(u128::from_le_bytes(b))
}

fn lire_chaine(o: &[u8], pos: &mut usize) -> Result<String, DecodageEnregistrement> {
    let n = lire_u32_le(o, pos)? as usize;
    let fin = pos
        .checked_add(n)
        .ok_or_else(|| DecodageEnregistrement::Malforme("troncature chaîne".into()))?;
    let t = o
        .get(*pos..fin)
        .ok_or_else(|| DecodageEnregistrement::Malforme("troncature chaîne".into()))?;
    *pos = fin;
    String::from_utf8(t.to_vec()).map_err(|_| DecodageEnregistrement::Malforme("clé non UTF-8".into()))
}

/// Nom du variant d'une `Value` — pour nommer précisément le type refusé.
fn nom_variant(v: &Value) -> &'static str {
    match v {
        Value::Null => "Null",
        Value::Bool(_) => "Bool",
        Value::Int64(_) => "Int64",
        Value::Float64(_) => "Float64",
        Value::String(_) => "String",
        Value::Bytes(_) => "Bytes",
        Value::Timestamp(_) => "Timestamp",
        Value::Date(_) => "Date",
        Value::Time(_) => "Time",
        Value::Duration(_) => "Duration",
        Value::ZonedDatetime(_) => "ZonedDatetime",
        Value::List(_) => "List",
        Value::Map(_) => "Map",
        Value::Vector(_) => "Vector",
        Value::Path { .. } => "Path",
    }
}

/// Encode une valeur d'effet TAGGÉE (Int64 / Float64 / Bytes). Tout autre type
/// est REFUSÉ — jamais converti.
fn encoder_valeur(v: &Value, out: &mut Vec<u8>) -> Result<(), EncodageEnregistrement> {
    match v {
        Value::Int64(n) => {
            out.push(TAG_VALEUR_INT64);
            out.extend_from_slice(&n.to_le_bytes());
        }
        Value::Float64(f) => {
            out.push(TAG_VALEUR_FLOAT64);
            out.extend_from_slice(&f.to_le_bytes());
        }
        Value::Bytes(b) => {
            out.push(TAG_VALEUR_BYTES);
            out.extend_from_slice(&(b.len() as u32).to_le_bytes());
            out.extend_from_slice(b);
        }
        autre => {
            return Err(EncodageEnregistrement::ValeurNonRepresentable(
                nom_variant(autre).to_string(),
            ));
        }
    }
    Ok(())
}

/// Décode une valeur d'effet TAGGÉE (Int64 / Float64 / Bytes). Balise inconnue →
/// refus NOMÉ, jamais de conversion arbitraire.
fn lire_valeur(o: &[u8], pos: &mut usize) -> Result<Value, DecodageEnregistrement> {
    let tag = o
        .get(*pos)
        .copied()
        .ok_or_else(|| DecodageEnregistrement::Malforme("troncature balise valeur".into()))?;
    *pos += 1;
    match tag {
        TAG_VALEUR_INT64 => {
            let n = lire_u64_le(o, pos)?;
            Ok(Value::Int64(n as i64))
        }
        TAG_VALEUR_FLOAT64 => {
            let bits = lire_u64_le(o, pos)?;
            Ok(Value::Float64(f64::from_bits(bits)))
        }
        TAG_VALEUR_BYTES => {
            let n = lire_u32_le(o, pos)? as usize;
            let fin = pos
                .checked_add(n)
                .ok_or_else(|| DecodageEnregistrement::Malforme("dépassement bytes".into()))?;
            let t = o
                .get(*pos..fin)
                .ok_or_else(|| DecodageEnregistrement::Malforme("troncature bytes".into()))?;
            *pos = fin;
            Ok(Value::Bytes(Arc::from(t)))
        }
        autre => Err(DecodageEnregistrement::ValeurNonRepresentable(format!(
            "balise {autre}"
        ))),
    }
}

impl EnregistrementOriginal {
    /// Liaison effective à la décision et à la réservation RÉELLES : vérifie que
    /// `generation`, `decision_id` et `autorite_consommateur` de l'enregistrement
    /// correspondent au descripteur de tentative et à l'instance qui l'a produit.
    /// K n'est PAS lisible dans la référence : sa cohérence (même K entre les
    /// tentatives d'une même opération, K distinct entre opérations indépendantes)
    /// est le contrat du CONSOMMATEUR, vérifié par l'appelant, pas ici.
    pub fn verifier_liaison(
        &self,
        tentative: &this_harness::attribution::Tentative,
        autorite_consommateur: u64,
    ) -> bool {
        self.generation == tentative.generation()
            && self.decision_id == tentative.decision_id()
            && self.autorite_consommateur == autorite_consommateur
            && !self.k.is_empty()
    }

    /// Encodage versionné en un SEUL bloc cohérent :
    /// `magic(4) | version(4) | k_len(4)+k | domaine_len(4)+domaine | ecrivain(8) |
    /// generation(8) | cible(8) | n_effets(4) | [k_len(4)+k | valeur_tag(1)+payload]*n |
    /// ref_len(8) | reference_bytes`.
    pub fn encoder(&self) -> Result<Vec<u8>, EncodageEnregistrement> {
        let mut out = Vec::new();
        out.extend_from_slice(&ENREGISTREMENT_MAGIC);
        out.extend_from_slice(&self.version.to_le_bytes());
        out.extend_from_slice(&(self.k.len() as u32).to_le_bytes());
        out.extend_from_slice(self.k.as_bytes());
        out.extend_from_slice(&(self.domaine.len() as u32).to_le_bytes());
        out.extend_from_slice(self.domaine.as_bytes());
        out.extend_from_slice(&self.ecrivain.to_le_bytes());
        out.extend_from_slice(&self.generation.to_le_bytes());
        out.extend_from_slice(&self.decision_id.to_le_bytes());
        out.extend_from_slice(&self.autorite_consommateur.to_le_bytes());
        out.extend_from_slice(&self.cible.0.to_le_bytes());
        out.extend_from_slice(&(self.effets_attendus.len() as u32).to_le_bytes());
        for (cle, val) in &self.effets_attendus {
            out.extend_from_slice(&(cle.len() as u32).to_le_bytes());
            out.extend_from_slice(cle.as_bytes());
            encoder_valeur(val, &mut out)?;
        }
        out.extend_from_slice(&(self.reference_bytes.len() as u64).to_le_bytes());
        out.extend_from_slice(&self.reference_bytes);
        Ok(out)
    }

    /// Décodage CONTRÔLÉ : refuse magic invalide, version inconnue, troncature,
    /// clé non UTF-8, balise de valeur inconnue, octets excédentaires. Ne panique
    /// sur aucune entrée.
    pub fn decoder(octets: &[u8]) -> Result<Self, DecodageEnregistrement> {
        if octets.len() < 4 {
            return Err(DecodageEnregistrement::Malforme("trop court".into()));
        }
        if octets[..4] != ENREGISTREMENT_MAGIC {
            return Err(DecodageEnregistrement::Malforme("magic invalide".into()));
        }
        let mut pos = 4usize;
        let version = lire_u32_le(octets, &mut pos)?;
        if version != ENREGISTREMENT_VERSION {
            return Err(DecodageEnregistrement::VersionInconnue(version));
        }
        let k = lire_chaine(octets, &mut pos)?;
        let domaine = lire_chaine(octets, &mut pos)?;
        let ecrivain = lire_u64_le(octets, &mut pos)?;
        let generation = lire_u64_le(octets, &mut pos)?;
        let decision_id = lire_u128_le(octets, &mut pos)?;
        let autorite_consommateur = lire_u64_le(octets, &mut pos)?;
        let cible = NodeId(lire_u64_le(octets, &mut pos)?);
        let n = lire_u32_le(octets, &mut pos)? as usize;
        let mut effets_attendus = Vec::with_capacity(n);
        for _ in 0..n {
            let cle = lire_chaine(octets, &mut pos)?;
            let val = lire_valeur(octets, &mut pos)?;
            effets_attendus.push((cle, val));
        }
        let ref_len = lire_u64_le(octets, &mut pos)? as usize;
        let fin = pos
            .checked_add(ref_len)
            .ok_or_else(|| DecodageEnregistrement::Malforme("troncature référence".into()))?;
        let reference_bytes = octets
            .get(pos..fin)
            .ok_or_else(|| DecodageEnregistrement::Malforme("troncature référence".into()))?
            .to_vec();
        pos = fin;
        if pos != octets.len() {
            return Err(DecodageEnregistrement::Malforme("octets excédentaires".into()));
        }
        Ok(EnregistrementOriginal {
            version,
            k,
            domaine,
            ecrivain,
            generation,
            decision_id,
            autorite_consommateur,
            cible,
            effets_attendus,
            reference_bytes,
        })
    }
}

/// Réconcilie la résolution contre l'ENREGISTREMENT ORIGINAL — pas contre le seul
/// résultat de `resoudre_reference`.
///
/// Ordre des vérifications : complétude des effets (L1, amputation), correspondance
/// de la référence (L2, substitution), cohérence cible/autorité (métadonnées ↔
/// référence), autorité résolvante, correspondance résolution ↔ référence PAR CLÉ
/// (substitution de la résolution), puis intégrité + état courant + compatibilité.
///
/// Le contenu courant est CONSOMMÉ depuis `EffetResolu.valeur_courante` — la même
/// lecture sous le verrou canonique que `estampille_courante` — plus aucune
/// seconde lecture indépendante du store.
///
/// LIMITE (collision HLC, obrain 62ecd940) : cette fonction ne vérifie PAS le
/// domaine de stockage (`enr.domaine`) — la référence ne le porte pas, `res` non
/// plus. La preuve du domaine est HORS-BANDE, responsabilité du consommateur.
pub fn reconcilier(
    enr: &EnregistrementOriginal,
    reference: &ReferenceTentative,
    res: &ResolutionTentative,
) -> VerdictReconciliation {
    // 1. Complétude des effets (L1).
    let attendus: Vec<&str> = enr.effets_attendus.iter().map(|(k, _)| k.as_str()).collect();
    if reference.effets() != attendus.as_slice() {
        return VerdictReconciliation::Incomplet;
    }
    // 2. Correspondance de la référence (L2).
    if reference.to_bytes() != enr.reference_bytes {
        return VerdictReconciliation::Substitution;
    }
    // 3. Cohérence cible / ÉCRIVAIN (métadonnées ↔ référence). `auteur()` est un
    //    writer_id (écrivain), PAS un domaine de stockage.
    if reference.cible() != enr.cible || res.cible != enr.cible {
        return VerdictReconciliation::Incompatible;
    }
    if reference.auteur() != enr.ecrivain {
        return VerdictReconciliation::Incompatible;
    }
    // 4. ÉCRIVAIN résolvant (writer_id). Pas une preuve de domaine : deux bases
    //    peuvent partager le même writer.id (collision HLC).
    if res.auteur_resolvant != enr.ecrivain {
        return VerdictReconciliation::Incompatible;
    }
    // 5. Correspondance résolution ↔ référence PAR CLÉ : aucune clé manquante,
    //    supplémentaire ni dupliquée. Une résolution substituée (produite depuis
    //    une AUTRE référence) ne doit pas produire sa propre preuve.
    if !cles_correspondent(reference, res) {
        return VerdictReconciliation::Substitution;
    }
    // 6. Intégrité + état courant + compatibilité. La valeur courante est lue
    //    depuis `EffetResolu.valeur_courante` (même observation canonique que
    //    `estampille_courante`), associée PAR CLÉ.
    match res.integrite {
        IntegriteTentative::Indeterminee => VerdictReconciliation::Indetermine,
        IntegriteTentative::Partielle => VerdictReconciliation::Partielle,
        IntegriteTentative::Integrale => {
            let tous_canoniques = res.par_cle.iter().all(|e| {
                e.estampille_courante == Some((enr.ecrivain, reference.horloge()))
            });
            // Contenu à TROIS états : conforme / incompatible (valeur relue ≠
            // attendue, sans conversion de type) / illisible (`None` = tombstone,
            // absente ou ressource inexistante — PAS une preuve d'incompatibilité).
            // Une ERREUR de lecture n'apparaît JAMAIS ici : elle remonte en `Err`
            // via `resoudre_reference` (6535ddbd), jamais convertie en `None`.
            let mut incompatible = false;
            let mut illisible = false;
            for (cle, attendu) in &enr.effets_attendus {
                // Association PAR CLÉ (pas par position).
                let courant = res
                    .par_cle
                    .iter()
                    .find(|e| &e.cle == cle)
                    .and_then(|e| e.valeur_courante.as_ref());
                match courant {
                    Some(v) if v == attendu => {}
                    Some(_) => incompatible = true,
                    None => illisible = true,
                }
            }
            if incompatible {
                VerdictReconciliation::Incompatible
            } else if illisible {
                // Contenu illisible : ni confirmé, ni incompatible → indéterminé.
                VerdictReconciliation::Indetermine
            } else if tous_canoniques {
                VerdictReconciliation::Confirme
            } else {
                VerdictReconciliation::EngageMasqueCompatible
            }
        }
    }
}

/// Vérifie que `res.par_cle` correspond à `reference` PAR CLÉ : aucune clé
/// manquante, supplémentaire ni dupliquée. Une `resoudre_reference(&reference)`
/// produit exactement une entrée par clé de la référence.
///
/// # Contrat Obrain manquant (nommé précisément)
/// `ResolutionTentative` (a5447cc6) ne porte NI l'horloge NI aucun identifiant de
/// la `ReferenceTentative` qu'elle a résolue : elle n'expose que `cible`,
/// `auteur_resolvant`, `par_cle` et `integrite`. Deux références de même
/// cible + auteur + effets mais d'horloges différentes sont donc INDISTINGUABLES
/// depuis le seul résultat. Cette fonction vérifie la correspondance des CLÉS et
/// des métadonnées, PAS l'identité d'horloge. Le lien complet exigerait un champ
/// supplémentaire (horloge résolue ou octets de la référence résolue) dans
/// `ResolutionTentative` — absent de a5447cc6. Aucune garantie n'est fabriquée
/// au-delà de ce qui est vérifiable.
fn cles_correspondent(reference: &ReferenceTentative, res: &ResolutionTentative) -> bool {
    let mut vues: std::collections::HashSet<String> = std::collections::HashSet::new();
    for e in &res.par_cle {
        if !vues.insert(e.cle.clone()) {
            return false; // clé dupliquée
        }
    }
    for cle in reference.effets() {
        if !vues.remove(cle.as_str()) {
            return false; // clé manquante
        }
    }
    vues.is_empty() // false si clé supplémentaire
}
