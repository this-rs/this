//! La recherche en entonnoir du catalogue : candidats lexicaux + candidats vectoriels (port
//! [`Embed`]), fusionnés par RRF, avec une estampille vérifiée et un repli lexical nommé.
//!
//! Le point central (décision 07fe89dd) : une paraphrase sans mot commun n'a AUCUN candidat
//! lexical. Sans liste vectorielle, « courses » ne retrouve jamais « épicerie ». Les tests
//! ci-dessous prouvent le gain, puis que rien ne change sans `Embed`, puis que deux espaces
//! vectoriels ne se mélangent jamais.

use std::rc::Rc;

use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::json;

use this_harness::{
    Catalog, Degrade, Embed, EmbedError, EmbeddingModel, MemRepo, RecipeStep, SansEmbed,
    StoredVector, ToolChange, ToolDef, ToolDraft, ToolRepo,
};

// ----- un plongement de jouet : deux axes, « courses » et « ménage » ------------------

/// Le texte tombe sur l'axe « courses » s'il parle de courses, sur l'axe « ménage » s'il
/// parle de ménage. Aucun mot partagé n'est nécessaire : c'est le sens qui compte.
fn axes(texte: &str) -> Vec<f32> {
    let t = texte.to_lowercase();
    let courses = ["course", "épicerie", "panier", "supermarch"]
        .iter()
        .any(|m| t.contains(m));
    let menage = ["ménage", "vaisselle", "aspirateur"]
        .iter()
        .any(|m| t.contains(m));
    vec![f32::from(u8::from(courses)), f32::from(u8::from(menage))]
}

struct Plongeur {
    modele: Option<EmbeddingModel>,
    /// Une dimension rendue différente de celle annoncée (un fournisseur fautif).
    dim_rendue: Option<usize>,
    /// Un réseau coupé.
    echec: bool,
}

#[async_trait(?Send)]
impl Embed for Plongeur {
    fn modele(&self) -> Option<&EmbeddingModel> {
        self.modele.as_ref()
    }

    async fn embed(&self, textes: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        if self.echec {
            return Err(EmbedError::Failed("réseau coupé".to_string()));
        }
        Ok(textes
            .iter()
            .map(|t| {
                let mut v = axes(t);
                if let Some(d) = self.dim_rendue {
                    v.resize(d, 0.0);
                }
                v
            })
            .collect())
    }
}

fn modele(nom: &str) -> EmbeddingModel {
    EmbeddingModel {
        nom: nom.to_string(),
        dimension: 2,
        revision: None,
    }
}

fn plongeur(nom: &str) -> Plongeur {
    Plongeur {
        modele: Some(modele(nom)),
        dim_rendue: None,
        echec: false,
    }
}

fn pas_d_etape(_: &str) -> Result<(), String> {
    Ok(())
}

fn outil(nom: &str, description: &str, appel: &str) -> ToolDraft {
    ToolDraft {
        name: nom.to_string(),
        description: description.to_string(),
        parameters: json!({"type": "object", "properties": {}}),
        steps: vec![RecipeStep {
            tool: appel.to_string(),
            args: json!({}),
            pipeline: None,
        }],
        tags: Vec::new(),
        confirm_distinct: false,
    }
}

fn noms(hits: &[this_harness::CatalogHit]) -> Vec<String> {
    hits.iter().map(|h| h.name.clone()).collect()
}

/// Un dépôt partagé entre un écrivain et un lecteur (deux catalogues, mêmes données).
fn depot() -> Rc<dyn ToolRepo> {
    Rc::new(MemRepo::default())
}

// ----- le gain : une paraphrase sans mot commun ---------------------------------------

#[test]
fn paraphrase_sans_mot_commun_retrouve_l_outil() {
    let repo = depot();
    let lexical = Catalog::with_repo(repo.clone());
    let vectoriel = Catalog::with_embed(repo.clone(), Rc::new(plongeur("e5-base")));
    block_on(vectoriel.create(
        outil(
            "panier_semaine",
            "Achats hebdomadaires à l'épicerie",
            "meteo",
        ),
        &pas_d_etape,
    ))
    .unwrap();

    // Témoin : le lexique seul ne trouve rien, aucun mot n'est commun.
    assert!(block_on(lexical.search("courses", 5)).unwrap().is_empty());

    let trouve = block_on(vectoriel.search_detailed("courses", 5)).unwrap();
    assert_eq!(noms(&trouve.hits), vec!["panier_semaine".to_string()]);
    assert_eq!(
        trouve.degraded, None,
        "l'espace est branché : rien ne se replie"
    );
}

// ----- sans Embed : résultats et ordre identiques, aucun repli signalé ----------------

#[test]
fn sans_embed_resultats_identiques_et_sans_repli() {
    let repo = depot();
    let simple = Catalog::with_repo(repo.clone());
    block_on(simple.create(
        outil("liste_panier", "Panier de courses", "meteo"),
        &pas_d_etape,
    ))
    .unwrap();
    block_on(simple.create(
        outil(
            "nettoyage_maison",
            "Vaisselle et aspirateur",
            "vaisselle-outil",
        ),
        &pas_d_etape,
    ))
    .unwrap();

    let branche_sans = Catalog::with_embed(repo.clone(), Rc::new(SansEmbed));
    let nu = block_on(simple.search_detailed("panier", 5)).unwrap();
    let sans = block_on(branche_sans.search_detailed("panier", 5)).unwrap();

    assert_eq!(
        nu, sans,
        "SansEmbed = le lexique d'aujourd'hui, à l'identique"
    );
    assert_eq!(
        nu.degraded, None,
        "pas d'Embed branché : aucun repli à signaler"
    );
    assert_eq!(block_on(simple.search("panier", 5)).unwrap(), nu.hits);
}

// ----- deux espaces vectoriels ne se mélangent jamais ---------------------------------

#[test]
fn estampille_differente_refusee_nommement_et_hors_du_score() {
    let repo = depot();
    let ecrivain = Catalog::with_embed(repo.clone(), Rc::new(plongeur("e5-base")));
    block_on(ecrivain.create(
        outil(
            "panier_semaine",
            "Achats hebdomadaires à l'épicerie",
            "meteo",
        ),
        &pas_d_etape,
    ))
    .unwrap();

    let lecteur = Catalog::with_embed(repo.clone(), Rc::new(plongeur("e5-large")));
    let r = block_on(lecteur.search_detailed("courses", 5)).unwrap();

    // Le vecteur stocké (e5-base) n'entre pas dans le score d'une requête e5-large…
    assert!(
        r.hits.is_empty(),
        "un vecteur incomparable ne rapporte aucun candidat"
    );
    // …et le refus est dit nommément, les deux estampilles.
    match r.degraded {
        Some(Degrade::LexicalOnly { raison }) => {
            assert!(raison.contains("e5-base"), "raison : {raison}");
            assert!(raison.contains("e5-large"), "raison : {raison}");
        }
        autre => panic!("un repli lexical nommé était attendu, obtenu {autre:?}"),
    }
}

#[test]
fn le_depot_compare_seulement_a_l_estampille_demandee() {
    let repo = depot();
    let ecrivain = Catalog::with_embed(repo.clone(), Rc::new(plongeur("e5-base")));
    block_on(ecrivain.create(
        outil(
            "panier_semaine",
            "Achats hebdomadaires à l'épicerie",
            "meteo",
        ),
        &pas_d_etape,
    ))
    .unwrap();

    let erreur = block_on(repo.semantic_neighbors(&[1.0, 0.0], &modele("e5-large"), 5))
        .expect_err("deux estampilles différentes : refus");
    assert!(
        erreur.contains("e5-base") && erreur.contains("e5-large"),
        "{erreur}"
    );

    let noms = block_on(repo.semantic_candidates(&[1.0, 0.0], &modele("e5-base"), 5)).unwrap();
    assert_eq!(noms, ["panier_semaine"]);
    let bon = block_on(repo.semantic_neighbors(&[1.0, 0.0], &modele("e5-base"), 5))
        .unwrap()
        .expect("MemRepo a une recherche vectorielle");
    let bons: Vec<&str> = bon.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(bons, ["panier_semaine"]);
}

// ----- seuls les outils actifs sont candidats -----------------------------------------

#[test]
fn outil_retire_absent_de_la_recherche_vectorielle() {
    let repo = depot();
    let ecrivain = Catalog::with_embed(repo.clone(), Rc::new(plongeur("e5-base")));
    block_on(ecrivain.create(
        outil(
            "panier_semaine",
            "Achats hebdomadaires à l'épicerie",
            "meteo",
        ),
        &pas_d_etape,
    ))
    .unwrap();
    block_on(ecrivain.retire("panier_semaine", "remplacé", None)).unwrap();

    let r = block_on(ecrivain.search_detailed("courses", 5)).unwrap();
    assert!(r.hits.is_empty(), "un outil retiré n'est jamais candidat");
    assert_eq!(r.degraded, None);
    // La définition reste lisible : rien n'est perdu.
    assert!(block_on(repo.get("panier_semaine")).unwrap().is_some());
}

// ----- le vecteur suit les versions : édition, retour arrière -------------------------

#[test]
fn edit_revectorise_et_rollback_copie_le_vecteur() {
    let repo = depot();
    let c = Catalog::with_embed(repo.clone(), Rc::new(plongeur("e5-base")));
    block_on(c.create(
        outil("liste_hebdo", "Achats hebdomadaires à l'épicerie", "meteo"),
        &pas_d_etape,
    ))
    .unwrap();

    let v2 = block_on(c.edit(
        "liste_hebdo",
        1,
        ToolChange {
            description: Some("Vaisselle et aspirateur".to_string()),
            note: "passe au ménage".to_string(),
            ..ToolChange::default()
        },
        &pas_d_etape,
    ))
    .unwrap();
    assert_eq!(v2, 2);

    let vec1 = block_on(repo.get_vector("liste_hebdo", 1))
        .unwrap()
        .expect("v1 vectorisée");
    let vec2 = block_on(repo.get_vector("liste_hebdo", 2))
        .unwrap()
        .expect("édition re-vectorisée");
    assert_ne!(
        vec1.values, vec2.values,
        "la nouvelle version a son propre vecteur"
    );

    // La recherche suit la version courante : « courses » ne trouve plus cet outil.
    assert!(
        block_on(c.search_detailed("courses", 5))
            .unwrap()
            .hits
            .is_empty()
    );

    let v3 = block_on(c.rollback("liste_hebdo", 1, 2, &pas_d_etape)).unwrap();
    assert_eq!(v3, 3);
    let vec3 = block_on(repo.get_vector("liste_hebdo", 3))
        .unwrap()
        .expect("retour copié");
    assert_eq!(
        vec3, vec1,
        "le retour arrière COPIE le vecteur de la version copiée"
    );
    assert_eq!(
        noms(&block_on(c.search_detailed("courses", 5)).unwrap().hits),
        vec!["liste_hebdo".to_string()]
    );
}

// ----- repli nommé : dimension fausse, échec réseau, sans blocage à l'écriture --------

#[test]
fn dimension_fausse_degrade_nommement_la_recherche() {
    let repo = depot();
    let bon = Catalog::with_embed(repo.clone(), Rc::new(plongeur("e5-base")));
    block_on(bon.create(
        outil(
            "panier_semaine",
            "Achats hebdomadaires à l'épicerie",
            "meteo",
        ),
        &pas_d_etape,
    ))
    .unwrap();

    let fautif = Plongeur {
        modele: Some(modele("e5-base")),
        dim_rendue: Some(3),
        echec: false,
    };
    let lecteur = Catalog::with_embed(repo.clone(), Rc::new(fautif));
    let r = block_on(lecteur.search_detailed("courses", 5)).unwrap();
    match r.degraded {
        Some(Degrade::LexicalOnly { raison }) => assert!(raison.contains("dimension"), "{raison}"),
        autre => panic!("repli attendu, obtenu {autre:?}"),
    }
    assert!(r.hits.is_empty(), "pas de vecteur fautif dans le score");
}

#[test]
fn echec_d_embed_n_empeche_pas_la_creation() {
    let repo = depot();
    let coupe = Plongeur {
        modele: Some(modele("e5-base")),
        dim_rendue: None,
        echec: true,
    };
    let c = Catalog::with_embed(repo.clone(), Rc::new(coupe));
    block_on(c.create(
        outil(
            "panier_semaine",
            "Achats hebdomadaires à l'épicerie",
            "meteo",
        ),
        &pas_d_etape,
    ))
    .expect("un réseau coupé ne bloque pas une écriture du catalogue");

    assert!(
        block_on(repo.get_vector("panier_semaine", 1))
            .unwrap()
            .is_none()
    );
    // Le lexique marche encore : un mot commun suffit.
    let lexical = block_on(c.search("panier", 5)).unwrap();
    assert_eq!(noms(&lexical), vec!["panier_semaine".to_string()]);
}

// ----- anciennes données relisibles, format de l'estampille ---------------------------

#[test]
fn ancienne_definition_sans_champs_recents_se_relit() {
    // Une version écrite avant `steps_hash`, `stats` et `pipeline` : elle se relit.
    let ancienne = json!({
        "version": 1,
        "description": "Panier de courses",
        "parameters": {"type": "object", "properties": {}},
        "steps": [{"tool": "meteo", "args": {}}],
        "tags": [],
        "note": "création",
        "seq": 3
    });
    let def: ToolDef = serde_json::from_value(ancienne).expect("ancien ToolDef relisible");
    assert_eq!(def.version, 1);
    assert_eq!(def.steps[0].pipeline, None);
}

#[test]
fn estampille_se_serialise_en_aller_retour() {
    let m = EmbeddingModel {
        nom: "e5-base".to_string(),
        dimension: 768,
        revision: Some("v2".to_string()),
    };
    let json = serde_json::to_value(&m).unwrap();
    let relu: EmbeddingModel = serde_json::from_value(json).unwrap();
    assert_eq!(relu, m);
    // Le vecteur stocké porte son estampille : c'est elle que le dépôt compare.
    let stocke = StoredVector {
        model: m.clone(),
        values: vec![0.1; 4],
    };
    let relu: StoredVector =
        serde_json::from_value(serde_json::to_value(&stocke).unwrap()).unwrap();
    assert_eq!(relu, stocke);
}
