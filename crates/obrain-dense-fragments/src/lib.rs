//! Noyau indépendant de Tauri, d'Obrain et du transport.
//! Les offsets sont des OCTETS UTF-8 dans le texte source exact, jamais des offsets
//! dans une version normalisée. Un manifeste incomplet n'est jamais publié au rappel.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const VERSION: u32 = 1;
/// Budget conservateur pour les tokenizers à repli octet, avec marge pour les
/// tokens spéciaux. Ollama doit en plus refuser la troncature (truncate:false).
pub const OCTETS_FRAGMENT: usize = 1536;
pub const RECOUVREMENT: usize = 192;
pub const MAX_ENTREES: usize = 16;
pub const MAX_OCTETS_LOT: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plage {
    pub debut: usize,
    pub fin: usize,
}

pub fn decouper(texte: &str) -> Vec<Plage> {
    let mut debut = 0;
    let mut sortie = Vec::new();
    while debut < texte.len() {
        let mut fin = debut.saturating_add(OCTETS_FRAGMENT).min(texte.len());
        while !texte.is_char_boundary(fin) {
            fin -= 1;
        }
        // Préférer un séparateur dans la dernière marge. Ne jamais supprimer
        // le séparateur, ni créer de fragment qui ne progresse pas.
        if fin < texte.len() {
            let seuil = fin.saturating_sub(RECOUVREMENT);
            if let Some((i, c)) = texte[debut..fin]
                .char_indices()
                .rev()
                .find(|(i, c)| debut + *i >= seuil && c.is_whitespace())
            {
                fin = debut + i + c.len_utf8();
            }
        }
        sortie.push(Plage { debut, fin });
        if fin == texte.len() {
            break;
        }
        let mut suivant = fin.saturating_sub(RECOUVREMENT);
        while !texte.is_char_boundary(suivant) {
            suivant += 1;
        }
        debut = suivant;
    }
    sortie
}

pub fn empreinte(texte: &str) -> String {
    // Compatible sha2 0.10 (Atelier) et 0.11 (this-harness / Obrain).
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(texte.as_bytes());
    let mut resultat = String::with_capacity(64);
    for &b in digest.iter() {
        resultat.push(char::from(HEX[usize::from(b >> 4)]));
        resultat.push(char::from(HEX[usize::from(b & 15)]));
    }
    resultat
}

/// L'espace complet est explicite, y compris le provider/révision s'il est connu.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Espace {
    pub modele: String,
    pub dimension: usize,
    pub revision: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fragment {
    pub plage: Plage,
    pub vecteur: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifeste {
    pub version: u32,
    pub source: String,
    pub octets: usize,
    pub espace: Espace,
    pub fragments: Vec<Fragment>,
}

pub fn vecteur_valide(v: &[f32], dim: usize) -> bool {
    dim > 0 && v.len() == dim && v.iter().all(|x| x.is_finite()) && v.iter().any(|x| *x != 0.0)
}

impl Manifeste {
    pub fn nouveau(texte: &str, espace: Espace) -> Self {
        Self {
            version: VERSION,
            source: empreinte(texte),
            octets: texte.len(),
            espace,
            fragments: Vec::new(),
        }
    }

    /// Ne fait confiance ni au compteur ni à la dernière plage enregistrée.
    /// Vérifie l'intégralité du préfixe et l'espace avant toute reprise.
    pub fn valide(&self, texte: &str, espace: &Espace, plan: &[Plage]) -> bool {
        self.version == VERSION
            && self.espace == *espace
            && self.octets == texte.len()
            && self.source == empreinte(texte)
            && self.fragments.len() <= plan.len()
            && self
                .fragments
                .iter()
                .zip(plan)
                .all(|(f, p)| f.plage == *p && vecteur_valide(&f.vecteur, espace.dimension))
    }

    pub fn complet(&self, plan: &[Plage]) -> bool {
        !plan.is_empty() && self.fragments.len() == plan.len()
    }
}

/// Budget cumulatif pour un SEUL appel. L'appelant repasse par son ordonnanceur
/// avant le suivant. Aucune attente GPU ni aucun réseau dans ce noyau.
#[derive(Default)]
pub struct BudgetLot {
    entrees: usize,
    octets: usize,
}
impl BudgetLot {
    pub fn essayer(&mut self, p: Plage) -> bool {
        let n = p.fin.saturating_sub(p.debut);
        if n == 0 || self.entrees >= MAX_ENTREES || n > MAX_OCTETS_LOT - self.octets {
            return false;
        }
        self.entrees += 1;
        self.octets += n;
        true
    }
}

/// Le score d'un document est le maximum de ses fragments, pas leur somme.
/// La source longue ne peut donc pas occuper plusieurs rangs du RRF.
/// Le plan est celui de la source validée par Lecture::lire ou Manifeste::valide.
/// Un seul fragment invalide ou absent invalide la note entière.
pub fn meilleur(q: &[f32], m: &Manifeste, espace: &Espace, plan: &[Plage]) -> Option<(Plage, f64)> {
    if m.version != VERSION
        || &m.espace != espace
        || !m.complet(plan)
        || plan.first()?.debut != 0
        || plan.last()?.fin != m.octets
        || !vecteur_valide(q, espace.dimension)
    {
        return None;
    }
    let nq = q.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
    let mut gagnant: Option<(Plage, f64)> = None;
    for (f, plage) in m.fragments.iter().zip(plan) {
        if &f.plage != plage || f.vecteur.len() != q.len() {
            return None;
        }
        let (mut dot, mut nv) = (0.0, 0.0);
        for (a, b) in q.iter().zip(&f.vecteur) {
            let b = f64::from(*b);
            dot += f64::from(*a) * b;
            nv += b * b;
        }
        if !nv.is_finite() || nv == 0.0 {
            return None;
        }
        let score = dot / (nq * nv.sqrt());
        // À égalité, conserver la première plage dans l'ordre du texte.
        if gagnant.is_none_or(|(_, max)| score > max) {
            gagnant = Some((*plage, score));
        }
    }
    gagnant
}

/// Format de stockage v2. Le contrat logique du manifeste reste à VERSION.
/// Chaque page conserve exactement les bits f32 en little-endian. Un lot
/// ajoute ses pages sans réécrire celles du préfixe. L'en-tête est écrit en dernier.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entete {
    format: u32,
    version: u32,
    source: String,
    octets: usize,
    espace: Espace,
    pages: Vec<Page>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    directe: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    nombre: usize,
    sha256: String,
}

pub struct Lecture {
    pub manifeste: Manifeste,
    pages: Vec<Page>,
}

pub struct Ecriture {
    pub entete: String,
    pub ajouts: Vec<(usize, String)>,
    pub complet: bool,
}

impl Lecture {
    pub fn nouvelle(texte: &str, espace: Espace) -> Self {
        Self {
            manifeste: Manifeste::nouveau(texte, espace),
            pages: Vec::new(),
        }
    }

    /// Ne jamais dimensionner une allocation sur une valeur persistée non vérifiée.
    /// Les anciennes données JSON complètes restent lisibles. Un préfixe JSON
    /// partiel passe au format paginé lors du prochain ajout réussi.
    pub fn lire<'a>(
        valeur: &str,
        page: impl Fn(usize) -> Option<&'a str>,
        texte: &str,
        espace: &Espace,
        plan: &[Plage],
    ) -> Option<Self> {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        if valeur.is_empty() || espace.dimension == 0 {
            return None;
        }
        let Ok(h) = serde_json::from_str::<Entete>(valeur) else {
            let m: Manifeste = serde_json::from_str(valeur).ok()?;
            return m.valide(texte, espace, plan).then_some(Self {
                manifeste: m,
                pages: Vec::new(),
            });
        };
        if h.format != 2
            || h.version != VERSION
            || h.espace != *espace
            || h.octets != texte.len()
            || h.source != empreinte(texte)
            || h.pages.is_empty()
            || h.pages.len() > plan.len()
            || (h.directe.is_some() && (h.pages.len() != 1 || h.pages[0].nombre != plan.len()))
        {
            return None;
        }
        let taille = espace.dimension.checked_mul(4)?.checked_add(16)?;
        let mut fragments = Vec::new();
        for (i, p) in h.pages.iter().enumerate() {
            if !(1..=MAX_ENTREES).contains(&p.nombre) || p.nombre > plan.len() - fragments.len() {
                return None;
            }
            let data = h.directe.as_deref().or_else(|| page(i))?;
            let n = taille.checked_mul(p.nombre)?;
            if n.div_ceil(3).checked_mul(4)? != data.len() || empreinte(data) != p.sha256 {
                return None;
            }
            let bin = STANDARD.decode(data).ok()?;
            if bin.len() != n {
                return None;
            }
            for ligne in bin.chunks_exact(taille) {
                let plage = *plan.get(fragments.len())?;
                if u64::from_le_bytes(ligne[..8].try_into().ok()?) != plage.debut as u64
                    || u64::from_le_bytes(ligne[8..16].try_into().ok()?) != plage.fin as u64
                {
                    return None;
                }
                let vecteur: Vec<f32> = ligne[16..]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|x| f32::from_le_bytes(*x))
                    .collect();
                if !vecteur_valide(&vecteur, espace.dimension) {
                    return None;
                }
                fragments.push(Fragment { plage, vecteur });
            }
        }
        Some(Self {
            manifeste: Manifeste {
                version: h.version,
                source: h.source,
                octets: h.octets,
                espace: h.espace,
                fragments,
            },
            pages: h.pages,
        })
    }

    pub fn ajouter(mut self, fs: &[Fragment], plan: &[Plage]) -> Result<Ecriture, String> {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let m = &mut self.manifeste;
        let avant = m.fragments.len();
        let fin = avant.checked_add(fs.len()).ok_or("taille du lot")?;
        if fs.is_empty()
            || fin > plan.len()
            || fs
                .iter()
                .zip(&plan[avant..fin])
                .any(|(f, p)| f.plage != *p || !vecteur_valide(&f.vecteur, m.espace.dimension))
        {
            return Err("suite de fragments invalide".into());
        }
        let mut ajouts = Vec::new();
        // La V1 n'avait pas de pages. Convertir son préfixe une seule fois.
        let anciens = if self.pages.is_empty() {
            m.fragments.as_slice()
        } else {
            &[]
        };
        for bloc in anciens.chunks(MAX_ENTREES).chain(fs.chunks(MAX_ENTREES)) {
            let mut data = Vec::with_capacity(bloc.len() * (16 + 4 * m.espace.dimension));
            for f in bloc {
                data.extend_from_slice(&(f.plage.debut as u64).to_le_bytes());
                data.extend_from_slice(&(f.plage.fin as u64).to_le_bytes());
                for x in &f.vecteur {
                    data.extend_from_slice(&x.to_le_bytes());
                }
            }
            let data = STANDARD.encode(data);
            let numero = self.pages.len();
            self.pages.push(Page {
                nombre: bloc.len(),
                sha256: empreinte(&data),
            });
            ajouts.push((numero, data));
        }
        let complet = fin == plan.len();
        let directe = if complet && self.pages.len() == 1 {
            ajouts.pop().map(|(_, v)| v)
        } else {
            None
        };
        let entete = serde_json::to_string(&Entete {
            format: 2,
            version: VERSION,
            source: m.source.clone(),
            octets: m.octets,
            espace: m.espace.clone(),
            pages: self.pages,
            directe,
        })
        .map_err(|e| e.to_string())?;
        Ok(Ecriture {
            entete,
            ajouts,
            complet,
        })
    }
}

#[cfg(test)]
mod format_tests {
    use super::*;
    #[test]
    fn conservation_binaire_et_formats_mixtes_refuses() {
        let v = vec![
            1.0,
            -0.0,
            f32::MIN_POSITIVE,
            f32::from_bits(1),
            -0.123456,
            f32::MAX,
        ];
        let e = Espace {
            modele: "exact".into(),
            dimension: v.len(),
            revision: None,
        };
        let t = "source";
        let plan = decouper(t);
        let f = Fragment {
            plage: plan[0],
            vecteur: v.clone(),
        };
        let mut ancien = Manifeste::nouveau(t, e.clone());
        ancien.fragments.push(f.clone());
        let mut hybride = serde_json::to_value(&ancien).unwrap();
        hybride["format"] = 2.into();
        assert!(Lecture::lire(&hybride.to_string(), |_| None, t, &e, &plan).is_none());
        let sortie = Lecture::nouvelle(t, e.clone())
            .ajouter(&[f], &plan)
            .unwrap();
        assert!(sortie.complet && sortie.ajouts.is_empty());
        let lecture = Lecture::lire(&sortie.entete, |_| None, t, &e, &plan).unwrap();
        assert!(
            lecture.manifeste.fragments[0]
                .vecteur
                .iter()
                .zip(v)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        let mut hybride: serde_json::Value = serde_json::from_str(&sortie.entete).unwrap();
        hybride["fragments"] = serde_json::to_value(&ancien.fragments).unwrap();
        assert!(Lecture::lire(&hybride.to_string(), |_| None, t, &e, &plan).is_none());
    }
    #[test]
    fn pages_non_referencees_ignorees_et_ordre_controle() {
        let t = "中文🙂".repeat(900);
        let plan = decouper(&t);
        let e = Espace {
            modele: "m".into(),
            dimension: 2,
            revision: None,
        };
        let bloc = |i: usize| Fragment {
            plage: plan[i],
            vecteur: vec![0.1, 1.],
        };
        let premier = Lecture::nouvelle(&t, e.clone())
            .ajouter(&[bloc(0)], &plan)
            .unwrap();
        let a = &premier.ajouts[0].1;
        let lecture = Lecture::lire(&premier.entete, |_| Some(a), &t, &e, &plan).unwrap();
        assert!(lecture.ajouter(&[bloc(2)], &plan).is_err());
        let suivant = Lecture::lire(&premier.entete, |_| Some(a), &t, &e, &plan)
            .unwrap()
            .ajouter(&[bloc(1)], &plan)
            .unwrap();
        let b = &suivant.ajouts[0].1;
        assert!(
            Lecture::lire(
                &suivant.entete,
                |i| Some(if i == 0 { b } else { a }),
                &t,
                &e,
                &plan
            )
            .is_none()
        );
        let reprise = Lecture::lire(
            &premier.entete,
            |i| Some(if i == 0 { a } else { b }),
            &t,
            &e,
            &plan,
        )
        .unwrap();
        assert_eq!(reprise.manifeste.fragments.len(), 1);
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn aucune_page_manquante_ou_alteree_ne_valide_un_prefixe() {
        let t = "preuve ".repeat(600);
        let plan = decouper(&t);
        let e = espace();
        let f = Fragment {
            plage: plan[0],
            vecteur: vec![1., 0.],
        };
        let creer = || Lecture::nouvelle(&t, e.clone());
        assert!(creer().ajouter(&[], &plan).is_err());
        let sortie = creer().ajouter(&[f], &plan).unwrap();
        let valeur = &sortie.entete;
        let donnees = &sortie.ajouts[0].1;
        assert!(Lecture::lire(valeur, |_| None, &t, &e, &plan).is_none());
        assert!(Lecture::lire("", |_| None, &t, &e, &plan).is_none());
        let mut faux = donnees.clone();
        faux.replace_range(..1, "z");
        assert!(Lecture::lire(valeur, |_| Some(&faux), &t, &e, &plan).is_none());
        let lire = |v: &str| Lecture::lire(v, |_| Some(donnees), &t, &e, &plan);
        let h: serde_json::Value = serde_json::from_str(valeur).unwrap();
        for (cle, val) in [
            ("format", 7.into()),
            ("version", 0.into()),
            ("source", "faux".into()),
            ("octets", 0.into()),
            ("pages", serde_json::json!([])),
            ("directe", donnees.as_str().into()),
        ] {
            let mut modifie = h.clone();
            modifie[cle] = val;
            assert!(lire(&modifie.to_string()).is_none());
        }
        let mut modifie = h;
        modifie["pages"][0]["nombre"] = 0.into();
        assert!(lire(&modifie.to_string()).is_none());
        let mut autre_plan = plan.clone();
        autre_plan[0].fin -= 1;
        assert!(Lecture::lire(valeur, |_| Some(donnees), &t, &e, &autre_plan).is_none());
    }

    #[test]
    fn la_conversion_du_prefixe_json_conserve_ses_vecteurs() {
        let t = "mot ".repeat(650);
        let plan = decouper(&t);
        assert_eq!(plan.len(), 2);
        let mut m = Manifeste::nouveau(&t, espace());
        m.fragments.push(Fragment {
            plage: plan[0],
            vecteur: vec![0., 1.],
        });
        let json = serde_json::to_string(&m).unwrap();
        let prefixe = Lecture::lire(&json, |_| None, &t, &espace(), &plan).unwrap();
        let sortie = prefixe
            .ajouter(
                &[Fragment {
                    plage: plan[1],
                    vecteur: vec![1., 0.],
                }],
                &plan,
            )
            .unwrap();
        assert!(sortie.complet);
        assert_eq!(sortie.ajouts.len(), 2);
        let lu = Lecture::lire(
            &sortie.entete,
            |i| Some(&sortie.ajouts[i].1),
            &t,
            &espace(),
            &plan,
        )
        .unwrap();
        assert_eq!(lu.manifeste.fragments[0], m.fragments[0]);
        assert_eq!(
            meilleur(&[1., 0.], &lu.manifeste, &espace(), &plan),
            Some((plan[1], 1.))
        );
    }
    use super::*;
    fn espace() -> Espace {
        Espace {
            modele: "temoin".into(),
            dimension: 2,
            revision: Some("r1".into()),
        }
    }
    #[test]
    fn empreinte_portable_sha256() {
        assert_eq!(
            empreinte("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
    #[test]
    fn couverture_exacte_utf8_et_progression() {
        for t in [
            "a".repeat(9000),
            "é漢🦊 ".repeat(1200),
            "ligne\n".repeat(1300),
            " ".repeat(9000),
            "x".to_string(),
        ] {
            let p = decouper(&t);
            assert_eq!(p[0].debut, 0);
            assert_eq!(p.last().unwrap().fin, t.len());
            for r in &p {
                assert!(t.is_char_boundary(r.debut) && t.is_char_boundary(r.fin));
                assert!(r.fin > r.debut && r.fin - r.debut <= OCTETS_FRAGMENT);
            }
            for w in p.windows(2) {
                assert!(w[0].fin >= w[1].debut && w[0].fin < w[1].fin);
                assert!(w[1].debut > w[0].debut);
            }
        }
        assert!(decouper("").is_empty());
    }
    #[test]
    fn rappel_de_fin_et_reprise_serialisee() {
        let t = format!(
            "{}solution finale ornithorynque",
            "début neutre ".repeat(4600)
        );
        let p = decouper(&t);
        let mut m = Manifeste::nouveau(&t, espace());
        // Oracle synthétique : l'ancien provider ne voit que les 2048 premiers
        // mots (proxy explicite, pas la tokenisation BGE-M3 réelle).
        assert!(
            !t.split_whitespace()
                .take(2048)
                .any(|mot| mot.contains("ornithorynque"))
        );
        for r in &p {
            let v = if t[r.debut..r.fin].contains("ornithorynque") {
                vec![0., 1.]
            } else {
                vec![1., 0.]
            };
            m.fragments.push(Fragment {
                plage: *r,
                vecteur: v,
            });
            let persist = serde_json::to_string(&m).unwrap();
            m = serde_json::from_str(&persist).unwrap();
            assert!(m.valide(&t, &espace(), &p));
        }
        assert!(m.complet(&p));
        let (r, score) = meilleur(&[0., 1.], &m, &espace(), &p).unwrap();
        assert_eq!(score, 1.);
        assert!(t[r.debut..r.fin].contains("ornithorynque"));
        assert!(!m.valide(&format!("{t}!"), &espace(), &p));
        let mut e = espace();
        e.revision = Some("r2".into());
        assert!(!m.valide(&t, &e, &p));
        m.fragments.remove(0);
        assert!(!m.valide(&t, &espace(), &p));
    }
    #[test]
    fn recouvrement_retrouve_le_signal_a_cheval_sur_la_frontiere() {
        let signal = "SIGNAL_BORDURE_ENTIER";
        let t = format!(
            "{}{}{}",
            "x".repeat(OCTETS_FRAGMENT - 8),
            signal,
            "z".repeat(2200)
        );
        let p = decouper(&t);
        assert!(p.iter().any(|r| t[r.debut..r.fin].contains(signal)));
        assert!(!t[p[0].debut..p[0].fin].contains(signal));
    }
    #[test]
    fn un_score_par_note_ne_somme_pas_les_fragments() {
        let t = "a".repeat(20000);
        let mut m = Manifeste::nouveau(&t, espace());
        m.fragments = decouper(&t)
            .into_iter()
            .map(|plage| Fragment {
                plage,
                vecteur: vec![0.8, 0.6],
            })
            .collect();
        let courte = "b";
        let mut n = Manifeste::nouveau(courte, espace());
        n.fragments.push(Fragment {
            plage: decouper(courte)[0],
            vecteur: vec![1., 0.],
        });
        assert!(
            meilleur(&[1., 0.], &m, &espace(), &decouper(&t)).unwrap().1
                < meilleur(&[1., 0.], &n, &espace(), &decouper(courte))
                    .unwrap()
                    .1
        );
    }
    #[test]
    fn manifeste_legacy_corrompu_ou_incomplet_ne_peut_pas_etre_complet() {
        let t = "x".repeat(8000);
        let plan = decouper(&t);
        assert!(serde_json::from_str::<Manifeste>("1 0").is_err());
        let mut m = Manifeste::nouveau(&t, espace());
        m.fragments.push(Fragment {
            plage: plan[0],
            vecteur: vec![1., 0.],
        });
        assert!(m.valide(&t, &espace(), &plan));
        assert!(!m.complet(&plan));
        m.fragments[0].plage.fin -= 1;
        assert!(!m.valide(&t, &espace(), &plan));
    }
    #[test]
    fn rappel_refuse_prefixe_trou_mauvaise_revision_et_vecteur_invalide() {
        let t = "é".repeat(4_000);
        let plan = decouper(&t);
        let mut m = Manifeste::nouveau(&t, espace());
        let q = [1., 0.];
        for (i, &plage) in plan.iter().enumerate() {
            assert_eq!(meilleur(&q, &m, &espace(), &plan), None);
            assert_eq!(meilleur(&q, &m, &espace(), &plan[..i]), None);
            m.fragments.push(Fragment {
                plage,
                vecteur: q.to_vec(),
            });
        }
        assert_eq!(meilleur(&q, &m, &espace(), &plan), Some((plan[0], 1.)));
        let autre = Espace {
            revision: Some("r2".into()),
            ..espace()
        };
        assert_eq!(meilleur(&q, &m, &autre, &plan), None);
        m.fragments[1].plage = plan[0];
        assert_eq!(meilleur(&q, &m, &espace(), &plan), None);
        m.fragments[1].plage = plan[1];
        for v in [vec![0., 0.], vec![f32::NAN, 1.], vec![1.]] {
            m.fragments[1].vecteur = v;
            assert_eq!(meilleur(&q, &m, &espace(), &plan), None);
        }
    }
    #[test]
    fn budget_et_vecteurs_invalides() {
        let mut b = BudgetLot::default();
        for _ in 0..5 {
            assert!(b.essayer(Plage {
                debut: 0,
                fin: 1536
            }));
        }
        assert!(!b.essayer(Plage {
            debut: 0,
            fin: 1536
        }));
        let mut b = BudgetLot::default();
        for _ in 0..16 {
            assert!(b.essayer(Plage { debut: 0, fin: 1 }));
        }
        assert!(!b.essayer(Plage { debut: 0, fin: 1 }));
        for v in [
            vec![],
            vec![0., 0.],
            vec![f32::NAN, 1.],
            vec![1., f32::INFINITY],
        ] {
            assert!(!vecteur_valide(&v, 2));
        }
    }
}
