//! Les défauts trouvés par la revue indépendante de this#520 (au SHA bb9ac3c0), un test par
//! comportement observable.

use std::cell::RefCell;
use std::rc::Rc;

use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::{Value, json};

use this_harness::{
    AUTHOR, Catalog, CatalogToolbox, Embed, EmbedError, EmbeddingModel, FIND, MAX_VERSIONS,
    MemRepo, Outcome, RecipeStep, StoredVector, ToolCall, ToolChange, ToolDraft, ToolRecord,
    ToolRepo, ToolSpec, Toolbox, Usage, Voisin,
};

// ----- un plongement scripté ------------------------------------------------------------

type Action = Box<dyn FnOnce() -> futures::future::LocalBoxFuture<'static, ()>>;

/// Rend, pour chaque texte, le vecteur associé au premier mot-clé qu'il contient. Une action
/// armée s'exécute PENDANT l'attente du prochain appel : c'est l'écriture concurrente.
#[derive(Default)]
struct Scripte {
    modele: Option<EmbeddingModel>,
    table: Vec<(&'static str, Vec<f32>)>,
    pendant: RefCell<Option<Action>>,
    /// Rend un vecteur de moins (ou de plus) que demandé.
    lot_faux: bool,
    echec: RefCell<bool>,
}

impl Scripte {
    fn new(table: &[(&'static str, &[f32])]) -> Rc<Self> {
        Rc::new(Self {
            modele: Some(modele()),
            table: table.iter().map(|(m, v)| (*m, v.to_vec())).collect(),
            ..Self::default()
        })
    }
}

fn modele() -> EmbeddingModel {
    EmbeddingModel {
        nom: "jouet".to_string(),
        dimension: 2,
        revision: None,
    }
}

#[async_trait(?Send)]
impl Embed for Scripte {
    fn modele(&self) -> Option<&EmbeddingModel> {
        self.modele.as_ref()
    }

    async fn embed(&self, textes: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        let action = self.pendant.borrow_mut().take();
        if let Some(action) = action {
            action().await;
        }
        if *self.echec.borrow() {
            return Err(EmbedError::Failed("réseau coupé".to_string()));
        }
        let mut out: Vec<Vec<f32>> = textes
            .iter()
            .map(|t| {
                self.table
                    .iter()
                    .find(|(m, _)| t.contains(m))
                    .map_or_else(|| vec![0.0, 1.0], |(_, v)| v.clone())
            })
            .collect();
        if self.lot_faux {
            out.push(vec![1.0, 0.0]);
        }
        Ok(out)
    }
}

fn libre(_: &str) -> Result<(), String> {
    Ok(())
}

fn outil(nom: &str, description: &str) -> ToolDraft {
    ToolDraft {
        name: nom.to_string(),
        description: description.to_string(),
        parameters: json!({"type": "object", "properties": {}}),
        steps: vec![RecipeStep {
            tool: "meteo".to_string(),
            args: json!({ "q": nom }),
            pipeline: None,
        }],
        tags: Vec::new(),
        confirm_distinct: true,
    }
}

fn change(description: &str) -> ToolChange {
    ToolChange {
        description: Some(description.to_string()),
        ..ToolChange::default()
    }
}

fn noms(hits: &[this_harness::CatalogHit]) -> Vec<String> {
    hits.iter().map(|h| h.name.clone()).collect()
}

fn monde(table: &[(&'static str, &[f32])]) -> (Rc<MemRepo>, Rc<Scripte>, Catalog, Catalog) {
    let repo = Rc::new(MemRepo::default());
    let embed = Scripte::new(table);
    let vectoriel = Catalog::with_embed(repo.clone(), embed.clone());
    let nu = Catalog::with_repo(repo.clone());
    (repo, embed, vectoriel, nu)
}

fn lire(repo: &MemRepo, nom: &str) -> ToolRecord {
    block_on(repo.get(nom)).unwrap().expect("outil présent")
}

// ----- 1. écriture concurrente pendant Embed --------------------------------------------

#[test]
fn un_retrait_pendant_l_edition_n_est_pas_annule() {
    let (repo, embed, c, nu) = monde(&[]);
    block_on(c.create(outil("alpha_un", "Premier texte"), &libre)).unwrap();

    let autre = nu.clone();
    *embed.pendant.borrow_mut() = Some(Box::new(move || {
        Box::pin(async move { autre.retire("alpha_un", "dangereux", None).await.unwrap() })
    }));
    let r = block_on(c.edit("alpha_un", 1, change("Second texte"), &libre));

    assert!(!lire(&repo, "alpha_un").is_active(), "le retrait tient");
    assert_eq!(r.expect_err("l'appelant est prévenu").code(), "retired");
}

#[test]
fn une_version_ecrite_pendant_l_edition_n_est_pas_ecrasee() {
    let (repo, embed, c, nu) = monde(&[]);
    block_on(c.create(outil("alpha_un", "Premier texte"), &libre)).unwrap();

    let autre = nu.clone();
    *embed.pendant.borrow_mut() = Some(Box::new(move || {
        Box::pin(async move {
            autre
                .edit("alpha_un", 1, change("Texte de l'autre"), &libre)
                .await
                .unwrap();
        })
    }));
    let r = block_on(c.edit("alpha_un", 1, change("Mon texte"), &libre));

    assert_eq!(
        lire(&repo, "alpha_un").current().description,
        "Texte de l'autre"
    );
    assert_eq!(r.expect_err("version périmée").code(), "stale");
}

#[test]
fn un_nom_pris_pendant_la_creation_n_est_pas_ecrase() {
    let (repo, embed, c, nu) = monde(&[]);
    let autre = nu.clone();
    *embed.pendant.borrow_mut() = Some(Box::new(move || {
        Box::pin(async move {
            autre
                .create(outil("alpha_un", "Le premier arrivé"), &libre)
                .await
                .unwrap();
        })
    }));
    let r = block_on(c.create(outil("alpha_un", "Le second"), &libre));

    assert_eq!(
        lire(&repo, "alpha_un").current().description,
        "Le premier arrivé"
    );
    assert_eq!(r.expect_err("nom pris").code(), "name_taken");
}

#[test]
fn les_usages_comptes_pendant_l_edition_ne_se_perdent_pas() {
    let (repo, embed, c, nu) = monde(&[]);
    block_on(c.create(outil("alpha_un", "Premier texte"), &libre)).unwrap();
    let autre = nu.clone();
    *embed.pendant.borrow_mut() = Some(Box::new(move || {
        Box::pin(async move { autre.record_use("alpha_un", 1, Usage::Ok).await })
    }));
    block_on(c.edit("alpha_un", 1, change("Second texte"), &libre)).unwrap();
    assert_eq!(lire(&repo, "alpha_un").version(1).unwrap().stats.uses, 1);
}

// ----- 2. la fusion ne mélange pas deux états -------------------------------------------

#[test]
fn une_edition_pendant_la_requete_ne_melange_pas_deux_versions() {
    let (repo, embed, c, nu) = monde(&[("courses", &[1.0, 0.0]), ("panier", &[1.0, 0.0])]);
    block_on(c.create(outil("alpha_un", "courses du lundi"), &libre)).unwrap();
    let autre = nu.clone();
    *embed.pendant.borrow_mut() = Some(Box::new(move || {
        Box::pin(async move {
            autre
                .edit("alpha_un", 1, change("panier du mardi"), &libre)
                .await
                .unwrap();
        })
    }));
    let r = block_on(c.search_detailed("courses", 5)).unwrap();
    assert_eq!(lire(&repo, "alpha_un").current().version, 2);
    assert!(
        r.hits.is_empty(),
        "ni mot commun en v2 ni vecteur pour cette version"
    );
}

#[test]
fn des_outils_jamais_actifs_ensemble_ne_sont_pas_rendus_ensemble() {
    let (_repo, embed, c, _nu) = monde(&[("courses", &[1.0, 0.0]), ("panier", &[1.0, 0.0])]);
    block_on(c.create(outil("ancien_un", "courses"), &libre)).unwrap();
    let autre = c.clone();
    *embed.pendant.borrow_mut() = Some(Box::new(move || {
        Box::pin(async move {
            autre.retire("ancien_un", "remplacé", None).await.unwrap();
            autre
                .create(outil("neuf_deux", "panier"), &libre)
                .await
                .unwrap();
        })
    }));
    let r = block_on(c.search_detailed("courses", 5)).unwrap();
    assert_eq!(noms(&r.hits), ["neuf_deux"]);
}

// ----- 3. l'ordre est le RRF ------------------------------------------------------------

#[test]
fn la_fiabilite_n_inverse_pas_deux_candidats_seulement_vectoriels() {
    let (_repo, _e, c, _nu) = monde(&[
        ("proche", &[1.0, 0.0]),
        ("loin", &[1.0, 0.8]),
        ("zzz", &[1.0, 0.0]),
    ]);
    block_on(c.create(outil("alpha_un", "proche"), &libre)).unwrap();
    block_on(c.create(outil("bravo_deux", "loin"), &libre)).unwrap();
    for _ in 0..10 {
        block_on(c.record_use("alpha_un", 1, Usage::Failed));
        block_on(c.record_use("bravo_deux", 1, Usage::Ok));
    }
    let r = block_on(c.search_detailed("zzz", 5)).unwrap();
    assert_eq!(noms(&r.hits), ["alpha_un", "bravo_deux"]);
}

// ----- 4. capacité absente signalée -----------------------------------------------------

/// Un dépôt qui ne sait rien des vecteurs : il hérite des défauts du port.
struct SansVecteurs {
    inner: Rc<MemRepo>,
    instantane: bool,
}

#[async_trait(?Send)]
impl ToolRepo for SansVecteurs {
    fn atomic(&self) -> Option<&dyn this_harness::AtomicToolRepo> {
        self.instantane.then_some(self.inner.as_ref())
    }
    async fn get(&self, n: &str) -> Result<Option<ToolRecord>, String> {
        self.inner.get(n).await
    }
    async fn put(&self, r: &ToolRecord) -> Result<(), String> {
        self.inner.put(r).await
    }
    async fn len(&self) -> Result<usize, String> {
        self.inner.len().await
    }
    async fn active_len(&self) -> Result<usize, String> {
        self.inner.active_len().await
    }
    async fn active_with_steps(&self, h: &str, e: Option<&str>) -> Result<Option<String>, String> {
        self.inner.active_with_steps(h, e).await
    }
    async fn candidates(&self, q: &str, k: usize) -> Result<Vec<String>, String> {
        self.inner.candidates(q, k).await
    }
    async fn recent(&self, n: usize) -> Result<Vec<(String, u64)>, String> {
        self.inner.recent(n).await
    }
    async fn tick(&self) -> Result<u64, String> {
        self.inner.tick().await
    }
}

#[test]
fn un_depot_sans_vecteurs_est_signale() {
    for instantane in [false, true] {
        let repo = Rc::new(SansVecteurs {
            inner: Rc::new(MemRepo::default()),
            instantane,
        });
        let embed = Scripte::new(&[]);
        if !instantane {
            *embed.pendant.borrow_mut() = Some(Box::new(|| {
                panic!("aucun appel au fournisseur pour ce dépôt lexical")
            }));
        }
        let c = Catalog::with_embed(repo, embed);
        let ecrit = block_on(c.create_detailed(outil("alpha_un", "courses"), &libre)).unwrap();
        assert!(ecrit.sans_vecteur.is_some());
        let r = block_on(c.search_detailed("courses", 5)).unwrap();
        assert_eq!(noms(&r.hits), ["alpha_un"]);
        let Some(this_harness::Degrade::LexicalOnly { raison }) = r.degraded else {
            panic!("capacité absente, pas « aucun voisin »");
        };
        assert!(raison.contains(if instantane {
            "pas de recherche vectorielle"
        } else {
            "pas d'instantané"
        }));
    }
}

// ----- 5. validation des vecteurs -------------------------------------------------------

#[test]
fn une_requete_de_mauvaise_dimension_est_refusee_par_le_depot() {
    let (repo, _e, c, _nu) = monde(&[("courses", &[1.0, 0.0])]);
    block_on(c.create(outil("alpha_un", "courses"), &libre)).unwrap();
    for requete in [&[1.0_f32][..], &[1.0, 0.0, 0.0], &[]] {
        assert!(
            block_on(repo.semantic_neighbors(requete, &modele(), 5)).is_err(),
            "{requete:?}"
        );
    }
}

#[test]
fn un_vecteur_non_fini_ou_nul_est_refuse_et_signale() {
    for faux in [[f32::NAN, 0.0], [f32::INFINITY, 0.0], [0.0, 0.0]] {
        let repo = Rc::new(MemRepo::default());
        let bon = Catalog::with_embed(repo.clone(), Scripte::new(&[("courses", &[1.0, 0.0])]));
        block_on(bon.create(outil("alpha_un", "courses"), &libre)).unwrap();
        let fautif = Catalog::with_embed(repo.clone(), Scripte::new(&[("courses", &faux)]));
        let r = block_on(fautif.search_detailed("courses", 5)).unwrap();
        assert!(r.degraded.is_some(), "{faux:?}");
        block_on(fautif.create(outil("bravo_deux", "courses aussi"), &libre)).unwrap();
        assert!(
            block_on(repo.get_vector("bravo_deux", 1))
                .unwrap()
                .is_none(),
            "vecteur fautif gardé : {faux:?}"
        );
    }
}

#[test]
fn un_lot_de_taille_incorrecte_est_refuse() {
    let mut s = Scripte {
        modele: Some(modele()),
        ..Scripte::default()
    };
    s.lot_faux = true;
    let r = block_on(this_harness::vectoriser(&s, &["a".to_string()]));
    assert!(r.is_err(), "deux vecteurs pour un texte : {r:?}");
}

// ----- la boîte à outils ----------------------------------------------------------------

struct Hote;

#[async_trait(?Send)]
impl Toolbox for Hote {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "meteo".to_string(),
            description: "météo".to_string(),
            parameters: json!({"type": "object"}),
            parallel_safe: false,
        }]
    }
    async fn call(&self, _call: &ToolCall) -> Outcome {
        Outcome::ok("ok")
    }
}

fn appel(tb: &CatalogToolbox, nom: &str, arguments: Value) -> Outcome {
    block_on(tb.call(&ToolCall {
        id: "c".into(),
        name: nom.into(),
        arguments,
    }))
}

#[test]
fn tools_find_signale_l_echec_d_embed() {
    let (_repo, embed, c, _nu) = monde(&[]);
    let tb = CatalogToolbox::new(Rc::new(Hote), c.clone());
    block_on(c.create(outil("alpha_un", "courses"), &libre)).unwrap();
    *embed.echec.borrow_mut() = true;
    for requete in ["courses", "zzzz"] {
        let out = appel(&tb, FIND, json!({"action": "search", "query": requete}));
        assert!(out.text.contains("lexical_only"), "{}", out.text);
    }
}

#[test]
fn create_et_edit_signalent_l_absence_de_vecteur() {
    let (_repo, embed, c, _nu) = monde(&[]);
    let tb = CatalogToolbox::new(Rc::new(Hote), c);
    *embed.echec.borrow_mut() = true;
    let out = appel(
        &tb,
        AUTHOR,
        json!({"action": "create", "name": "alpha_un", "description": "courses",
               "steps": [{"tool": "meteo", "args": {}}]}),
    );
    assert!(out.text.contains("sans vecteur"), "{}", out.text);
    let out = appel(
        &tb,
        AUTHOR,
        json!({"action": "edit", "name": "alpha_un", "expected_version": 1,
               "description": "panier"}),
    );
    assert!(out.text.contains("sans vecteur"), "{}", out.text);
}

// ----- 6. seuil d'admission -------------------------------------------------------------

#[test]
fn un_voisin_presque_orthogonal_n_est_ni_rendu_ni_charge() {
    let (_repo, _e, c, _nu) = monde(&[("courses", &[1.0e-8, 1.0]), ("zzz", &[1.0, 0.0])]);
    let tb = CatalogToolbox::new(Rc::new(Hote), c.clone());
    block_on(c.create(outil("alpha_un", "courses"), &libre)).unwrap();
    assert!(block_on(c.search("zzz", 5)).unwrap().is_empty());
    appel(&tb, FIND, json!({"action": "search", "query": "zzz"}));
    assert!(tb.loaded().is_empty(), "chargé : {:?}", tb.loaded());
}

// ----- 7. les vecteurs suivent les versions ---------------------------------------------

#[test]
fn les_vecteurs_des_versions_elaguees_sont_elagues() {
    let (repo, _e, c, _nu) = monde(&[]);
    block_on(c.create(outil("alpha_un", "texte 0"), &libre)).unwrap();
    for v in 1..=(MAX_VERSIONS as u32 + 2) {
        block_on(c.edit("alpha_un", v, change(&format!("texte {v}")), &libre)).unwrap();
    }
    for vieux in 1..=3 {
        assert!(
            block_on(repo.get_vector("alpha_un", vieux))
                .unwrap()
                .is_none(),
            "vecteur de la version {vieux} élaguée gardé"
        );
    }
    assert!(block_on(repo.get_vector("alpha_un", 4)).unwrap().is_some());
}

// ----- un dépôt instrumenté : écrire entre deux lectures, ou répondre des doublons ------

#[derive(Default)]
struct Instrumente {
    inner: Rc<MemRepo>,
    pendant_get_vector: RefCell<Option<Action>>,
    pendant_voisins: RefCell<Option<Action>>,
    voisins: RefCell<Option<Vec<&'static str>>>,
}

#[async_trait(?Send)]
impl ToolRepo for Instrumente {
    async fn get(&self, n: &str) -> Result<Option<ToolRecord>, String> {
        self.inner.get(n).await
    }
    async fn put(&self, r: &ToolRecord) -> Result<(), String> {
        self.inner.put(r).await
    }
    fn atomic(&self) -> Option<&dyn this_harness::AtomicToolRepo> {
        self.inner.atomic()
    }
    async fn len(&self) -> Result<usize, String> {
        self.inner.len().await
    }
    async fn active_len(&self) -> Result<usize, String> {
        self.inner.active_len().await
    }
    async fn active_with_steps(&self, h: &str, e: Option<&str>) -> Result<Option<String>, String> {
        self.inner.active_with_steps(h, e).await
    }
    async fn candidates(&self, q: &str, k: usize) -> Result<Vec<String>, String> {
        self.inner.candidates(q, k).await
    }
    async fn recent(&self, n: usize) -> Result<Vec<(String, u64)>, String> {
        self.inner.recent(n).await
    }
    async fn tick(&self) -> Result<u64, String> {
        self.inner.tick().await
    }
    async fn get_vector(&self, n: &str, v: u32) -> Result<Option<StoredVector>, String> {
        let action = self.pendant_get_vector.borrow_mut().take();
        if let Some(action) = action {
            action().await;
        }
        self.inner.get_vector(n, v).await
    }
    async fn store_vector(&self, n: &str, v: u32, s: &StoredVector) -> Result<bool, String> {
        self.inner.store_vector(n, v, s).await
    }
    async fn semantic_neighbors(
        &self,
        q: &[f32],
        m: &EmbeddingModel,
        k: usize,
    ) -> Result<Option<Vec<Voisin>>, String> {
        let action = self.pendant_voisins.borrow_mut().take();
        if let Some(action) = action {
            action().await;
        }
        let forces = self.voisins.borrow().clone();
        match forces {
            Some(f) => Ok(Some(
                f.into_iter()
                    .map(|n| Voisin {
                        name: n.to_string(),
                        version: 1,
                        similarite: 0.9,
                    })
                    .collect(),
            )),
            None => self.inner.semantic_neighbors(q, m, k).await,
        }
    }
}

fn instrumente() -> (Rc<Instrumente>, Catalog, Catalog) {
    let repo = Rc::new(Instrumente::default());
    let c = Catalog::with_embed(repo.clone(), Scripte::new(&[]));
    let nu = Catalog::with_repo(repo.inner.clone());
    (repo, c, nu)
}

#[test]
fn un_retrait_pendant_le_retour_arriere_n_est_pas_annule() {
    let (repo, c, nu) = instrumente();
    block_on(c.create(outil("alpha_un", "Premier"), &libre)).unwrap();
    block_on(c.edit("alpha_un", 1, change("Second"), &libre)).unwrap();
    *repo.pendant_get_vector.borrow_mut() = Some(Box::new(move || {
        Box::pin(async move { nu.retire("alpha_un", "dangereux", None).await.unwrap() })
    }));
    let r = block_on(c.rollback("alpha_un", 1, 2, &libre));
    assert!(!lire(&repo.inner, "alpha_un").is_active());
    assert_eq!(r.expect_err("prévenu").code(), "retired");
}

#[test]
fn une_edition_entre_les_deux_lectures_ne_melange_pas_deux_versions() {
    let (repo, c, nu) = instrumente();
    block_on(c.create(outil("alpha_un", "courses du lundi"), &libre)).unwrap();
    *repo.pendant_voisins.borrow_mut() = Some(Box::new(move || {
        Box::pin(async move {
            nu.edit("alpha_un", 1, change("courses du mardi"), &libre)
                .await
                .unwrap();
        })
    }));
    let r = block_on(c.search_detailed("courses", 5)).unwrap();
    assert_eq!(noms(&r.hits), ["alpha_un"]);
    assert_eq!(r.hits[0].version, 2);
}

#[test]
fn les_doublons_du_depot_ne_consomment_pas_de_rang() {
    let (repo, c, _nu) = instrumente();
    // Lexique : alpha avant bravo (même texte pertinent, bravo en dit plus).
    block_on(c.create(outil("alpha_un", "courses"), &libre)).unwrap();
    block_on(c.create(
        outil("bravo_deux", "courses et encore bien autre chose"),
        &libre,
    ))
    .unwrap();
    // bravo premier voisin, répété : alpha reste le DEUXIÈME voisin, donc devant au total.
    *repo.voisins.borrow_mut() = Some(vec!["bravo_deux", "bravo_deux", "bravo_deux", "alpha_un"]);
    let r = block_on(c.search_detailed("courses", 5)).unwrap();
    assert_eq!(noms(&r.hits), ["alpha_un", "bravo_deux"]);
}

#[test]
fn la_derniere_place_prise_pendant_embed_reste_prise() {
    let repo = Rc::new(MemRepo::with_capacity(1));
    let embed = Scripte::new(&[]);
    let c = Catalog::with_embed(repo.clone(), embed.clone());
    let autre = Catalog::with_repo(repo.clone());
    *embed.pendant.borrow_mut() = Some(Box::new(move || {
        Box::pin(async move {
            autre
                .create(outil("bravo_deux", "Texte concurrent"), &libre)
                .await
                .unwrap();
        })
    }));
    assert_eq!(
        block_on(c.create(outil("alpha_un", "Premier texte"), &libre))
            .unwrap_err()
            .code(),
        "full"
    );
    assert_eq!(block_on(repo.len()).unwrap(), 1);
    assert_eq!(
        noms(&block_on(c.search("concurrent", usize::MAX)).unwrap()),
        ["bravo_deux"]
    );
}

#[test]
fn un_rang_vectoriel_ancienne_version_ne_fait_pas_remonter_la_nouvelle() {
    let (repo, c, nu) = instrumente();
    block_on(c.create(outil("alpha_un", "banane"), &libre)).unwrap();
    *repo.voisins.borrow_mut() = Some(vec!["alpha_un"]); // réponse pour la v1
    *repo.pendant_voisins.borrow_mut() = Some(Box::new(move || {
        Box::pin(async move {
            nu.edit("alpha_un", 1, change("melon"), &libre)
                .await
                .unwrap();
        })
    }));
    let r = block_on(c.search_detailed("cyclisme", 3)).unwrap();
    assert!(r.degraded.is_none());
    assert!(r.hits.is_empty());
}

#[test]
fn un_outil_proche_apparu_pendant_embed_demande_confirmation() {
    let (repo, embed, c, autre) = monde(&[]);
    *embed.pendant.borrow_mut() = Some(Box::new(move || {
        Box::pin(async move {
            autre
                .create(
                    outil("list_open_tasks", "Liste les tâches ouvertes du plan"),
                    &libre,
                )
                .await
                .unwrap();
        })
    }));
    let mut nouveau = outil("show_open_tasks", "Affiche les tâches ouvertes du plan");
    nouveau.confirm_distinct = false;
    assert_eq!(
        block_on(c.create(nouveau, &libre)).unwrap_err().code(),
        "similar"
    );
    assert_eq!(block_on(repo.len()).unwrap(), 1);
}
