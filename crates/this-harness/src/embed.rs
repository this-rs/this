//! # L'embedding — un port, à côté du rappel
//!
//! Le rappel ([`crate::Recall`]) est lexical : des ancres (`#kind:uuid`,
//! chemins, outils) et l'état du graphe. Ici, l'hôte peut **ajouter** un
//! espace vectoriel : le port [`Embed`] vectorise des textes, et le harnais
//! n'en fait rien lui-même — aucune entrée/sortie, comme partout ailleurs.
//!
//! **Règle : deux espaces vectoriels différents ne se mélangent pas.** Le port
//! déclare son estampille ([`EmbeddingModel`] : le modèle et sa dimension) et
//! le consommateur la compare : un vecteur d'une dimension autre que celle
//! annoncée est **refusé nommément**, jamais comparé en silence (un cosinus
//! entre deux espaces ne veut rien dire).
//!
//! Sans implémentation branchée, rien ne change : [`SansEmbed`] est le défaut,
//! et [`vectoriser`] rend [`EmbedError::Unsupported`] **sans appeler** `embed`
//! — le consommateur retombe sur le lexique seul, exactement comme avant.

use async_trait::async_trait;

/// L'estampille d'un espace vectoriel : le modèle qui produit les vecteurs et
/// leur dimension. Deux estampilles différentes = deux espaces incomparables :
/// on ne mélange jamais leurs vecteurs.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EmbeddingModel {
    pub nom: String,
    pub dimension: usize,
    /// La révision (tag ou digest) des poids. `None` = non déclarée.
    pub revision: Option<String>,
}

impl EmbeddingModel {
    /// Une description lisible de l'estampille, pour les messages d'erreur.
    fn decrire(&self) -> String {
        match &self.revision {
            Some(rev) => format!("{} ({} dim., révision {rev})", self.nom, self.dimension),
            None => format!(
                "{} ({} dim., révision non déclarée)",
                self.nom, self.dimension
            ),
        }
    }
}

/// La raison pour laquelle un embedding n'a pas eu lieu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmbedError {
    /// Aucune implémentation branchée : le port par défaut ne fait rien, et le
    /// consommateur retombe sur le lexique seul.
    Unsupported,
    /// La dimension rendue diffère de celle annoncée par l'estampille.
    Dimension { attendue: usize, recue: usize },
    /// Un vecteur inutilisable : vide, nul, ou portant un NaN ou un infini.
    Invalide(&'static str),
    /// Le lot rendu ne compte pas un vecteur par texte.
    Lot { attendu: usize, recu: usize },
    /// L'implémentation a échoué (réseau, modèle…) : la raison est propagée,
    /// pas avalée.
    Failed(String),
    /// Deux estampilles de même nom et même dimension, mais de révision différente (ou
    /// déclarée contre non déclarée) : espaces incomparables, jamais mélangés.
    Espace {
        attendue: EmbeddingModel,
        recue: EmbeddingModel,
    },
}

impl std::fmt::Display for EmbedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => f.write_str("embedding non branché : aucune implémentation"),
            Self::Dimension { attendue, recue } => write!(
                f,
                "l'implémentation a annoncé {attendue} dimension(s) mais a rendu un vecteur de {recue} dimension(s)"
            ),
            Self::Invalide(pourquoi) => write!(f, "vecteur d'embedding inutilisable : {pourquoi}"),
            Self::Lot { attendu, recu } => write!(
                f,
                "l'implémentation a rendu {recu} vecteur(s) pour {attendu} texte(s)"
            ),
            Self::Failed(raison) => write!(f, "embedding : {raison}"),
            Self::Espace { attendue, recue } => write!(
                f,
                "espaces d'embedding incomparables : {} contre {}",
                attendue.decrire(),
                recue.decrire()
            ),
        }
    }
}

impl std::error::Error for EmbedError {}

/// Le port que l'hôte implémente : vectoriser des textes dans UN espace annoncé.
///
/// `?Send`, comme [`crate::Recall`] et les autres ports : le même trait doit
/// vivre dans une page (`!Send`) et dans une coquille native.
///
/// L'implémentation HTTP n'est **pas** ici : le crate n'ouvre aucune connexion.
/// L'hôte branche son transport (`reqwest` en natif, `fetch` en wasm) et rend
/// ce trait.
#[async_trait(?Send)]
pub trait Embed {
    /// L'estampille de l'espace : le modèle et sa dimension. `None` = pas
    /// branché ([`SansEmbed`]), et `embed` n'est alors jamais appelé.
    fn modele(&self) -> Option<&EmbeddingModel>;

    /// Vectorise un lot de textes : un vecteur par texte, dans l'ordre.
    async fn embed(&self, textes: &[String]) -> Result<Vec<Vec<f32>>, EmbedError>;
}

/// Le défaut : aucune implémentation. `embed` n'est jamais appelé (voir
/// [`vectoriser`], qui s'arrête à l'estampille absente) et, appelé de force, il
/// répond [`EmbedError::Unsupported`] sans toucher au réseau.
#[derive(Clone, Copy, Debug, Default)]
pub struct SansEmbed;

#[async_trait(?Send)]
impl Embed for SansEmbed {
    fn modele(&self) -> Option<&EmbeddingModel> {
        None
    }

    async fn embed(&self, _textes: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        Err(EmbedError::Unsupported)
    }
}

/// La règle d'espace : deux estampilles sont compatibles si et seulement si elles
/// sont égales en tout point — nom, dimension **et révision**. Deux révisions d'un
/// même modèle (même nom, même dimension, poids différents) sont donc refusées
/// nommément, et une révision déclarée n'est pas tenue pour égale à une absence de
/// révision : sans preuve d'identité, pas de comparaison.
///
/// Un modèle sans révision (`None`) se compare à un autre modèle sans révision
/// exactement comme avant l'ajout du champ.
///
/// **Contrat d'hôte, pas garde automatique** : [`vectoriser`] ne l'applique pas, car le
/// harnais ne détient pas l'estampille des vecteurs déjà stockés. L'hôte qui compare des
/// vecteurs entre eux (index, migration) l'appelle avec l'estampille stockée et celle du
/// producteur courant.
pub fn verifier_espace(
    attendue: &EmbeddingModel,
    produit: &EmbeddingModel,
) -> Result<(), EmbedError> {
    if attendue == produit {
        return Ok(());
    }
    Err(EmbedError::Espace {
        attendue: attendue.clone(),
        recue: produit.clone(),
    })
}

/// La règle de vecteur, en fonction **pure** : chaque vecteur du lot doit avoir la
/// dimension annoncée par l'estampille, n'être ni vide ni nul, et ne porter que des
/// nombres finis.
///
/// Synchrone, sans `async` et sans réseau : elle vit donc aussi bien du côté d'une
/// page que d'une coquille native dont le futur doit être `Send` — le port est
/// `?Send`, cette règle ne l'est pas. Le lot est vérifié **entier** : un seul
/// vecteur fautif, même loin du premier, refuse le lot, et les deux dimensions
/// sont nommées ([`EmbedError::Dimension`]).
///
/// C'est le SEUL endroit où la règle est écrite : [`vectoriser`] l'applique, et
/// un hôte qui vectorise sans passer par le port (coquille native) l'appelle
/// directement au lieu de la réécrire.
pub fn verifier(attendue: &EmbeddingModel, recues: &[Vec<f32>]) -> Result<(), EmbedError> {
    recues
        .iter()
        .try_for_each(|v| verifier_vecteur(attendue, v))
}

pub(crate) fn verifier_vecteur(
    attendue: &EmbeddingModel,
    vecteur: &[f32],
) -> Result<(), EmbedError> {
    if vecteur.len() != attendue.dimension {
        return Err(EmbedError::Dimension {
            attendue: attendue.dimension,
            recue: vecteur.len(),
        });
    }
    if vecteur.is_empty() {
        return Err(EmbedError::Invalide("vide"));
    }
    if vecteur.iter().any(|x| !x.is_finite()) {
        return Err(EmbedError::Invalide("NaN ou infini"));
    }
    if vecteur.iter().all(|x| *x == 0.0) {
        return Err(EmbedError::Invalide("vecteur nul"));
    }
    Ok(())
}

/// Le cosinus de deux vecteurs denses, calculé en `f64`. `None` si la comparaison n'a pas de
/// sens : dimensions différentes (jamais de troncature), vecteur vide ou nul, ou nombre non fini.
pub fn cosinus(a: &[f32], b: &[f32]) -> Option<f64> {
    if a.len() != b.len() {
        return None;
    }
    let (mut produit, mut na, mut nb) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (f64::from(*x), f64::from(*y));
        produit += x * y;
        na += x * x;
        nb += y * y;
    }
    let valeur = produit / (na.sqrt() * nb.sqrt());
    valeur.is_finite().then_some(valeur)
}

/// Vectorise via le port, en confrontant le résultat à l'estampille annoncée.
///
/// C'est le consommateur : sans estampille (`modele() == None`), `embed` n'est
/// **pas** appelé et l'on rend [`EmbedError::Unsupported`] — le consommateur
/// retombe sur le lexique seul. Une dimension rendue différente de l'annonce
/// est refusée en nommant les deux, jamais comparée en silence. Un échec de
/// l'implémentation est propagé, pas avalé.
pub async fn vectoriser(embed: &dyn Embed, textes: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
    let modele = embed.modele().ok_or(EmbedError::Unsupported)?;
    let vecteurs = embed.embed(textes).await?;
    if vecteurs.len() != textes.len() {
        return Err(EmbedError::Lot {
            attendu: textes.len(),
            recu: vecteurs.len(),
        });
    }
    // La règle n'est pas réécrite ici : `verifier` la porte, et un hôte qui
    // vectorise hors du port (futur `Send`) l'appelle sans la dupliquer.
    verifier(modele, &vecteurs)?;
    Ok(vecteurs)
}

/// Le vecteur dense d'une requête, ou `None` : sans implémentation branchée,
/// le consommateur garde le lexique seul (`(None, None)`), et `embed` n'est
/// jamais appelé. Un échec d'une implémentation branchée (réseau, dimension)
/// retombe aussi sur le lexique et rend la raison pour le journal — jamais une
/// erreur fatale.
pub async fn vecteur_dense(embed: &dyn Embed, texte: &str) -> (Option<Vec<f32>>, Option<String>) {
    match vectoriser(embed, &[texte.to_string()]).await {
        Ok(mut vecteurs) => (vecteurs.pop(), None),
        Err(EmbedError::Unsupported) => (None, None),
        Err(raison) => (None, Some(raison.to_string())),
    }
}
