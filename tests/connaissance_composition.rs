//! RECETTE — une vraie composition persistante exercée par le consommateur (#416).
//!
//! La sous-connaissance AB est référencée par DEUX chemins et rôles ; identité et
//! multiplicité survivent à la réouverture ; la projection est transitive ; un cycle, une
//! cible qui n'est pas une connaissance et une construction interrompue sont refusés.
#![cfg(feature = "obrain")]

use std::collections::{BTreeMap, BTreeSet};

use obrain_common::types::{NodeId, Value};
use obrain_engine::composition::{KEY_CANONICAL, KEY_STATE};
use this::connaissance::{ChildRef, Connaissances, ErreurComposition, KnowledgeSpec, ResolveError};
use this::storage::ObrainStore;

fn enfant(cible: NodeId, role: Option<&str>) -> ChildRef {
    ChildRef {
        target: cible,
        role: role.map(str::to_owned),
    }
}

fn spec(membres: &[NodeId], enfants: &[(ChildRef, usize)]) -> KnowledgeSpec {
    KnowledgeSpec {
        members: membres.iter().copied().collect(),
        children: enfants.iter().cloned().collect::<BTreeMap<_, _>>(),
        relations: BTreeMap::new(),
    }
}

#[test]
fn une_sous_connaissance_deux_chemins_deux_roles_relue_apres_reouverture() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");

    // ── Session 1 : composer ──────────────────────────────────────────────────────
    let (m, ab, p1, p2, p3, t) = {
        let store = ObrainStore::open(&chemin).expect("store");
        let m1 = store.db().create_node(&["membre"]);
        let m2 = store.db().create_node(&["membre"]);
        let m3 = store.db().create_node(&["membre"]);
        let c = Connaissances::sur(&store);

        let ab = c.composer(&spec(&[m1, m2], &[])).expect("AB");
        // Deux chemins, deux rôles : P1 voit AB comme « sujet », P2 comme « objet ».
        let p1 = c
            .composer(&spec(&[m3], &[(enfant(ab.id, Some("sujet")), 1)]))
            .expect("P1");
        let p2 = c
            .composer(&spec(&[], &[(enfant(ab.id, Some("objet")), 1)]))
            .expect("P2");
        // Multiplicité : deux occurrences de la même cible et du même rôle ne fusionnent pas.
        let p3 = c
            .composer(&spec(&[], &[(enfant(ab.id, Some("sujet")), 2)]))
            .expect("P3");
        // Diamant : AB atteint par P1 et par P2.
        let t = c
            .composer(&spec(
                &[],
                &[(enfant(p1.id, None), 1), (enfant(p2.id, None), 1)],
            ))
            .expect("T");

        // Même définition → même nœud (identité canonique), pas de doublon.
        assert_eq!(c.composer(&spec(&[m1, m2], &[])).unwrap(), ab);
        // Rôles ou multiplicités différents → identités différentes.
        assert_ne!(p1.id, p2.id);
        assert_ne!(p1.id, p3.id);
        assert_ne!(p1.cle, p3.cle);
        // Projection transitive (le diamant est toléré, aucun doublon de feuille).
        assert_eq!(c.feuilles(t.id).unwrap(), [m1, m2, m3].into());
        assert_eq!(c.feuilles(p2.id).unwrap(), [m1, m2].into());
        assert_eq!(c.etat(t.id).as_deref(), Some("complete"));

        store.commit_wal().expect("flush");
        ([m1, m2, m3], ab, p1, p2, p3, t)
    };

    // ── Session 2 : réouverture ───────────────────────────────────────────────────
    let store = ObrainStore::open(&chemin).expect("store 2");
    let c = Connaissances::sur(&store);

    // Les définitions directes sont relues à l'identique : rôles et multiplicités compris.
    assert_eq!(c.definition(ab.id).unwrap(), spec(&[m[0], m[1]], &[]));
    assert_eq!(
        c.definition(p1.id).unwrap(),
        spec(&[m[2]], &[(enfant(ab.id, Some("sujet")), 1)])
    );
    assert_eq!(
        c.definition(p2.id).unwrap(),
        spec(&[], &[(enfant(ab.id, Some("objet")), 1)])
    );
    assert_eq!(
        c.definition(p3.id).unwrap(),
        spec(&[], &[(enfant(ab.id, Some("sujet")), 2)]),
        "la multiplicité 2 survit à la réouverture"
    );
    // L'identité survit : recomposer ne crée aucun doublon.
    assert_eq!(c.composer(&spec(&[m[0], m[1]], &[])).unwrap().id, ab.id);
    assert_eq!(
        c.composer(&spec(&[], &[(enfant(ab.id, Some("objet")), 1)]))
            .unwrap()
            .id,
        p2.id
    );
    // La projection transitive est identique après réouverture.
    assert_eq!(
        c.feuilles(t.id).unwrap(),
        m.iter().copied().collect::<BTreeSet<_>>()
    );

    // ── Négatifs ─────────────────────────────────────────────────────────────────
    // Un cycle est refusé : AB → T alors que T atteint AB.
    store.db().create_edge(ab.id, t.id, "child");
    assert!(
        matches!(
            c.feuilles(t.id),
            Err(ErreurComposition::Moteur(ResolveError::Cycle(_)))
        ),
        "cycle refusé"
    );

    // Une multiplicité nulle n'est pas une définition.
    let nulle = spec(&[], &[(enfant(p1.id, None), 0)]);
    assert_eq!(
        c.composer(&nulle),
        Err(ErreurComposition::Moteur(ResolveError::InvalidMultiplicity))
    );

    // Une construction interrompue occupe la clé : signalée, jamais abandonnée.
    let en_cours = spec(&[m[2]], &[]);
    let orphelin = store.db().create_node(&["structure"]);
    store.db().set_node_property(
        orphelin,
        KEY_CANONICAL,
        Value::from(en_cours.structural_key()),
    );
    store
        .db()
        .set_node_property(orphelin, KEY_STATE, Value::from("pending"));
    assert_eq!(
        c.composer(&en_cours),
        Err(ErreurComposition::Incomplete(orphelin)),
        "occupation signalée"
    );
    assert_eq!(
        c.etat(orphelin).as_deref(),
        Some("pending"),
        "le nœud n'est pas supprimé"
    );
}

// ── La PREUVE par le point d'entrée RÉEL du harnais ─────────────────────────
//
// Ce qui manquait : la façade n'était exercée que par appel direct depuis un test.
// Ici la citation traverse la grammaire du harnais (`anchors`) puis son vrai point
// d'entrée de rappel (`rappel`), et revient en message synthétique. Et le rappel
// ne publie RIEN : `construct` ne promet ni atomicité ni sérialisation, donc un
// tour ne compose jamais — il consulte.

use futures::executor::block_on;
use this::connaissance::{PREFIXE_ID, RappelCompose, id_de, id_vers_noeud};
use this_harness::Message;
use this_harness::{anchors, rappel};

/// Compose le diamant AB ← P1/P2 ← T dans `chemin`, persiste, et rend l'id de T ainsi
/// que l'id de P1 (celui qui porte un rôle).
fn composer_le_diamant(chemin: &std::path::Path) -> (NodeId, NodeId) {
    let store = ObrainStore::open(chemin).expect("store");
    let m1 = store.db().create_node(&["membre"]);
    let m2 = store.db().create_node(&["membre"]);
    let m3 = store.db().create_node(&["membre"]);
    let c = Connaissances::sur(&store);
    let ab = c.composer(&spec(&[m1, m2], &[])).expect("AB");
    let p1 = c
        .composer(&spec(&[m3], &[(enfant(ab.id, Some("sujet")), 1)]))
        .expect("P1");
    let p2 = c
        .composer(&spec(&[], &[(enfant(ab.id, Some("objet")), 1)]))
        .expect("P2");
    let t = c
        .composer(&spec(
            &[],
            &[(enfant(p1.id, None), 1), (enfant(p2.id, None), 1)],
        ))
        .expect("T");
    store.commit_wal().expect("flush");
    (t.id, p1.id)
}

#[test]
fn le_rappel_du_harnais_sert_une_connaissance_composee_sans_rien_publier() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");

    // 1. L'HÔTE compose — acte explicite, hors du cycle d'un tour.
    let (id_t, id_p1) = composer_le_diamant(&chemin);

    // 2. Réouverture : la connaissance persiste.
    let store = ObrainStore::open(&chemin).expect("réouverture");
    let avant = store.db().node_count();

    // 3. La conversation cite ; le harnais reconnaît et rappelle.
    let messages = vec![Message::user(format!(
        "où en sont {} et {} ?",
        id_de(id_t),
        id_de(id_p1)
    ))];
    let ancres = anchors(&messages);
    assert_eq!(ancres.cited.len(), 2, "grammaire de citation du harnais");

    let msg = block_on(rappel(&ancres, &RappelCompose::sur(&store))).expect("un message de rappel");
    let texte = msg.text();

    // 4. Ce qui est servi : la composition, ses occurrences, ses rôles, ses feuilles.
    assert!(texte.contains(&id_de(id_t)), "{texte}");
    assert!(texte.contains(&id_de(id_p1)), "{texte}");
    assert!(texte.contains("connaissance composée"), "{texte}");
    // T : deux sous-connaissances distinctes, une occurrence de chacune.
    assert!(
        texte.contains("2 enfant(s) distincts en 2 occurrence(s)"),
        "{texte}"
    );
    // P1 : son occurrence porte un rôle, T n'en porte aucun.
    assert!(texte.contains("rôles sujet"), "{texte}");
    // Les feuilles sont RÉSOLUES transitivement : m1, m2 (via AB) et m3.
    assert!(texte.contains("3 feuille(s) résolues"), "{texte}");
    assert!(texte.contains("obrain"), "la source est dite : {texte}");
    assert!(!texte.contains("INTROUVABLE"), "{texte}");
    assert!(
        msg.is_synthetic(),
        "un rappel n'est jamais présenté comme la question de la personne"
    );

    // 5. LA PREUVE : un rappel ne publie rien. Aucun nœud créé.
    assert_eq!(
        store.db().node_count(),
        avant,
        "le chemin de rappel a écrit dans le graphe"
    );
}

#[test]
fn un_id_inconnu_ou_d_une_autre_espece_n_est_pas_servi() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");
    let (id_t, _) = composer_le_diamant(&chemin);
    let store = ObrainStore::open(&chemin).expect("réouverture");

    // Un nœud qui existe mais n'est PAS une connaissance composée : le port ne le
    // sert pas (il ne fabrique pas un fait à partir d'un nœud quelconque).
    let quelconque = store.db().create_node(&["membre"]);
    // Une connaissance inexistante, et une d'une autre espèce.
    let absente = PREFIXE_ID.to_string() + "ffffffff-ffff-ffff-0000-000000000000";
    let autre_espece = "#note:11111111-2222-3333-4444-555555555555";

    let messages = vec![Message::user(format!(
        "{} {} {} {}",
        id_de(id_t),
        id_de(quelconque),
        absente,
        autre_espece
    ))];
    let ancres = anchors(&messages);
    let msg = block_on(rappel(&ancres, &RappelCompose::sur(&store))).expect("message");
    let texte = msg.text();

    assert!(texte.contains(&id_de(id_t)), "{texte}");
    for absents in [id_de(quelconque), absente.clone(), autre_espece.to_string()] {
        let ligne = texte
            .lines()
            .find(|l| l.starts_with(&format!("- {absents}")))
            .unwrap_or_else(|| panic!("aucune ligne pour {absents} : {texte}"));
        assert!(ligne.contains("INTROUVABLE"), "{ligne}");
    }
}

#[test]
fn l_id_de_citation_est_une_bijection_sur_nodeid() {
    // Forme exigée par la grammaire du harnais : 8-4-4-4-12 hexa.
    for n in [0u64, 1, 42, u32::MAX as u64, 1 << 32, u64::MAX] {
        let id = id_de(NodeId::new(n));
        let uuid = id.strip_prefix(PREFIXE_ID).expect("préfixe");
        let parts: Vec<&str> = uuid.split('-').collect();
        assert_eq!(
            parts.iter().map(|p| p.len()).collect::<Vec<_>>(),
            [8, 4, 4, 4, 12],
            "{id}"
        );
        // Bijection : l'aller-retour rend exactement le même nœud, sans troncature.
        assert_eq!(id_vers_noeud(&id), Some(NodeId::new(n)), "{id}");
        // Et le harnais reconnaît l'id qu'on lui donne à lire.
        assert_eq!(anchors(&[Message::user(id)]).cited.len(), 1, "{n}");
    }
    // Réciproque stricte : ni une autre espèce, ni une forme tronquée.
    assert_eq!(
        id_vers_noeud("#note:11111111-2222-3333-4444-555555555555"),
        None
    );
    assert_eq!(id_vers_noeud("#connaissance:42"), None);
    assert_eq!(
        id_vers_noeud("#connaissance:00000000000000000000000000"),
        None
    );
}

/// Un refus de résolution n'est JAMAIS servi comme une connaissance vide.
///
/// Ce que ce témoin ferme : `feuilles()` en échec (cycle, référence absente,
/// construction `pending`) était converti en zéro feuille, et le rappel servait
/// alors un fait « connaissance composée … 0 feuille(s) » — une connaissance
/// présentée complète alors qu'elle n'était pas résolue. Le refus remonte
/// maintenant au niveau du port : rien n'est servi, le harnais dit INTROUVABLE.
#[test]
fn un_refus_de_resolution_n_est_jamais_servi_comme_une_connaissance_vide() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");
    let (id_t, _) = composer_le_diamant(&chemin);
    let store = ObrainStore::open(&chemin).expect("réouverture");

    // (a) Un CYCLE : AB → T alors que T atteint AB.
    let id_ab = {
        let c = Connaissances::sur(&store);
        // AB est retrouvée par les DÉFINITIONS (T → P1/P2 → AB), sans recomposer :
        // aucune écriture dans ce témoin.
        let t = c.definition(id_t).expect("définition de T");
        let p1 = t.children.keys().next().expect("T a un enfant").target;
        c.definition(p1)
            .expect("définition de P1")
            .children
            .keys()
            .next()
            .expect("P1 a un enfant")
            .target
    };
    store.db().create_edge(id_ab, id_t, "child");
    {
        let c = Connaissances::sur(&store);
        assert!(
            matches!(
                c.feuilles(id_t),
                Err(ErreurComposition::Moteur(ResolveError::Cycle(_)))
            ),
            "le cycle est bien refusé par la façade"
        );
    }

    // (b) Une construction interrompue : la clé est occupée, l'état est `pending`.
    let en_cours = spec(&[store.db().create_node(&["membre"])], &[]);
    let orphelin = store.db().create_node(&["structure"]);
    store.db().set_node_property(
        orphelin,
        KEY_CANONICAL,
        Value::from(en_cours.structural_key()),
    );
    store
        .db()
        .set_node_property(orphelin, KEY_STATE, Value::from("pending"));

    // Les deux passent par le point de rappel du harnais.
    let ids = [id_de(id_t), id_de(orphelin)];
    let messages = vec![Message::user(format!("{} {}", ids[0], ids[1]))];
    let ancres = anchors(&messages);
    assert_eq!(ancres.cited.len(), 2, "les deux ids sont citables");

    let msg = block_on(rappel(&ancres, &RappelCompose::sur(&store))).expect("message");
    let texte = msg.text();

    for id in &ids {
        let ligne = texte
            .lines()
            .find(|l| l.starts_with(&format!("- {id}")))
            .unwrap_or_else(|| panic!("aucune ligne pour {id} : {texte}"));
        assert!(
            ligne.contains("INTROUVABLE"),
            "un refus doit être dit introuvable, pas servi : {ligne}"
        );
        assert!(
            !texte.contains("connaissance composée · 0 membre(s) · 0 enfant(s)"),
            "aucune connaissance vide n'est servie : {texte}"
        );
        assert!(
            !ligne.contains("connaissance composée"),
            "aucun fait n'est fabriqué pour {id} : {ligne}"
        );
    }
}

// ── La recette par le VRAI `Harness::send` ─────────────────────────────────
//
// Ce que la preuve par `rappel` seul ne faisait pas : le rappel traverse un tour
// réel — `Harness::new(..).with_turn_context(..)`, un transport qui ENREGISTRE la
// requête, et la vérification dans `Request::thread()`.
//
// Portée, dite exactement : le port `Recall` ne rend que `Vec<Fact>`. Un refus typé
// (cycle, référence absente, construction `pending`) n'a donc aucun motif propre côté
// port : il devient `INTROUVABLE` pour cet id (dernier témoin). Les motifs typés se
// vérifient sur `Connaissances::feuilles`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use this::connaissance::Relation;
use this_harness::{
    Cancel, Delta, Failure, Finish, Harness, Limits, Outcome, Reply, Request, ToolCall, ToolSpec,
    Toolbox, Transport, TurnContext,
};

/// Le raccord tel qu'un hôte le pose : il POSSÈDE le magasin et ne fait que LIRE.
struct ContexteCompose(Arc<ObrainStore>);

#[async_trait::async_trait(?Send)]
impl TurnContext for ContexteCompose {
    async fn before_turn(&self, transcript: &[Message]) -> Option<String> {
        let ancres = this_harness::anchors(transcript);
        this_harness::rappel(&ancres, &RappelCompose::sur(&self.0))
            .await
            .map(|m| m.text().to_string())
    }
}

/// Un transport qui garde chaque requête reçue et répond « fini ».
struct Enregistreur {
    vus: RefCell<Vec<Request>>,
}

#[async_trait::async_trait(?Send)]
impl Transport for Enregistreur {
    async fn stream(
        &self,
        request: &Request,
        _cancel: &Cancel,
        delta: Delta,
    ) -> Result<Reply, Failure> {
        self.vus.borrow_mut().push(request.clone());
        let reply = Reply {
            usage: None,
            served: None,
            text: "fini".to_string(),
            calls: vec![],
            finish: Finish::Stop,
        };
        delta(&reply.text);
        Ok(reply)
    }
}

struct AucunOutil;

#[async_trait::async_trait(?Send)]
impl Toolbox for AucunOutil {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }
    async fn call(&self, _call: &ToolCall) -> Outcome {
        Outcome::ok("")
    }
}

/// Les compteurs d'UNE ouverture : nœuds, arêtes, WAL. Comparés dans cette ouverture.
fn compteurs(store: &ObrainStore) -> (usize, usize, usize, u64) {
    let w = store.db().wal_status();
    (
        store.db().node_count(),
        store.db().edge_count(),
        w.record_count,
        w.current_epoch,
    )
}

fn harnais_compose(store: Arc<ObrainStore>, transport: Rc<Enregistreur>) -> Harness {
    Harness::new(
        "tu es l'atelier",
        Limits::default(),
        transport,
        Rc::new(AucunOutil),
        |_| {},
    )
    .with_turn_context(Rc::new(ContexteCompose(store)))
}

/// Une valeur texte d'un `RETURN ... AS x` à UNE colonne.
fn colonne(store: &ObrainStore, requete: &str) -> String {
    let reponse = store
        .execute_query("gql", requete, 10)
        .unwrap_or_else(|e| panic!("gql « {requete} » : {e}"));
    reponse
        .get("rows")
        .and_then(|r| r.as_array())
        .and_then(|lignes| lignes.first())
        .and_then(|ligne| ligne.get(0))
        .and_then(|v| v.as_str())
        .unwrap_or_else(|| panic!("gql « {requete} » n'a rendu aucune valeur : {reponse}"))
        .to_string()
}

/// Ce que le GQL dit de la relation : type, rôle, ET les deux extrémités (par le nom
/// porté par les participants). C'est ce quadruplet qu'on confronte à la définition
/// NATIVE, dans les DEUX ouvertures — sinon une inversion `src`/`dst` resterait verte.
fn relation_vue_par_gql(store: &ObrainStore) -> (String, String, String, String) {
    (
        colonne(
            store,
            "MATCH (r:relation_occurrence) RETURN r.rel_type AS t",
        ),
        colonne(store, "MATCH (r:relation_occurrence) RETURN r.role AS role"),
        colonne(
            store,
            "MATCH (r:relation_occurrence)-[:src]->(s) RETURN s.nom AS nom",
        ),
        colonne(
            store,
            "MATCH (r:relation_occurrence)-[:dst]->(s) RETURN s.nom AS nom",
        ),
    )
}

fn envoyer(h: &Harness, texte: &str) -> this_harness::Running {
    futures::executor::block_on(h.send(texte))
}

/// Le rappel d'un vrai tour : le texte capturé dans la requête du transport.
fn rappel_du_tour(h: &Harness, transport: &Rc<Enregistreur>, texte: &str) -> String {
    let fin = envoyer(h, texte);
    assert!(
        matches!(fin, this_harness::Running::Ran(this_harness::Stop::Done)),
        "{fin:?}"
    );
    let vus = transport.vus.borrow();
    assert_eq!(vus.len(), 1, "un seul appel au modèle : {vus:?}");
    let fil = vus[0].thread();
    fil.iter()
        .find(|m| matches!(m, Message::System { .. }) && m.text().contains("connaissance composée"))
        .unwrap_or_else(|| panic!("aucun rappel dans la requête : {fil:?}"))
        .text()
        .to_string()
}

#[test]
fn le_rappel_traverse_un_vrai_send_et_les_deux_payloads_sont_identiques() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");

    // ── L'hôte compose le diamant, avec une RELATION ORIENTÉE A→B dans AB ──────
    let (id_t, id_p1, id_ab, relation_attendue) = {
        let store = ObrainStore::open(&chemin).expect("ouverture");
        let m1 = store.db().create_node(&["membre"]);
        let m2 = store.db().create_node(&["membre"]);
        let m3 = store.db().create_node(&["membre"]);
        // Des noms : c'est par eux que le GQL rendra les extrémités de la relation.
        store.db().set_node_property(m1, "nom", Value::from("A"));
        store.db().set_node_property(m2, "nom", Value::from("B"));
        let c = Connaissances::sur(&store);

        let relation = Relation {
            rel_type: "cite".to_string(),
            src: m1,
            dst: m2,
            role: Some("a-vers-b".to_string()),
        };
        let mut ab_spec = spec(&[m1, m2], &[]);
        ab_spec.relations.insert(relation.clone(), 1);
        let ab = c.composer(&ab_spec).expect("AB + relation");

        // La DÉFINITION NATIVE rend la relation orientée, complète.
        let relue = c.definition(ab.id).expect("définition d'AB");
        assert_eq!(
            relue, ab_spec,
            "définition native relue == définition demandée"
        );
        assert_eq!(relue.structural_key(), ab_spec.structural_key());

        // Et le GQL la voit, extrémités comprises.
        assert_eq!(
            relation_vue_par_gql(&store),
            (
                "cite".to_string(),
                "a-vers-b".to_string(),
                "A".to_string(),
                "B".to_string()
            ),
            "A→B au GQL, pas B→A"
        );

        let p1 = c
            .composer(&spec(&[m3], &[(enfant(ab.id, Some("sujet")), 1)]))
            .expect("P1");
        let p2 = c
            .composer(&spec(&[], &[(enfant(ab.id, Some("objet")), 1)]))
            .expect("P2");
        let t = c
            .composer(&spec(
                &[],
                &[(enfant(p1.id, None), 1), (enfant(p2.id, None), 1)],
            ))
            .expect("T");
        store.commit_wal().expect("flush");
        (t.id, p1.id, ab.id, relation)
    };

    let citation = format!("où en sont {} et {} ?", id_de(id_t), id_de(id_p1));

    // ── PREMIÈRE ouverture : le tour part, le rappel entre dans la requête ────
    let (avant1, apres1, payload1) = {
        let store = ObrainStore::open(&chemin).expect("réouverture 1");
        let transport = Rc::new(Enregistreur {
            vus: RefCell::new(Vec::new()),
        });
        let harness = harnais_compose(store.clone(), transport.clone());
        harness.seed(vec![Message::user(citation.clone())]);

        let avant = compteurs(&store);
        let payload = rappel_du_tour(&harness, &transport, "et ensuite ?");
        let apres = compteurs(&store);
        (avant, apres, payload)
    };

    // Le rappel a servi la connaissance : identité, occurrences, rôles, feuilles.
    assert!(payload1.contains(&id_de(id_t)), "{payload1}");
    assert!(payload1.contains(&id_de(id_p1)), "{payload1}");
    assert!(
        payload1.contains("2 enfant(s) distincts en 2 occurrence(s)"),
        "{payload1}"
    );
    assert!(payload1.contains("rôles sujet"), "{payload1}");
    assert!(payload1.contains("3 feuille(s) résolues"), "{payload1}");
    assert!(!payload1.contains("INTROUVABLE"), "{payload1}");

    // LA PREUVE : un tour qui RAPPELLE n'écrit rien.
    assert_eq!(
        avant1, apres1,
        "le rappel a écrit dans le graphe pendant le tour"
    );

    // ── Le premier Harness et son Arc sont libérés, puis réouverture ──────────
    let store2 = ObrainStore::open(&chemin).expect("réouverture 2");
    let transport2 = Rc::new(Enregistreur {
        vus: RefCell::new(Vec::new()),
    });
    let harness2 = harnais_compose(store2.clone(), transport2.clone());
    harness2.seed(vec![Message::user(citation.clone())]);

    let avant2 = compteurs(&store2);
    let payload2 = rappel_du_tour(&harness2, &transport2, "et après réouverture ?");
    let apres2 = compteurs(&store2);

    // LE MÊME PAYLOAD, mot pour mot : même identité, mêmes rôles, mêmes multiplicités.
    // C'est plus fort que « les 3 feuilles se recomptent sur la façade » : c'est ce que
    // le modèle aurait lu au tour suivant, après fermeture/réouverture.
    assert_eq!(
        payload2, payload1,
        "le rappel après réouverture doit être identique"
    );

    // Et la relation native COMPLÈTE a survécu — orientation comprise.
    let ab2 = Connaissances::sur(&store2)
        .definition(id_ab)
        .expect("définition AB après réouverture");
    assert_eq!(
        ab2.relations.keys().next().cloned(),
        Some(relation_attendue),
        "A→B, rel_type et rôle conservés après réouverture"
    );
    // Le GQL dit la même chose, dans cette ouverture aussi.
    assert_eq!(
        relation_vue_par_gql(&store2),
        (
            "cite".to_string(),
            "a-vers-b".to_string(),
            "A".to_string(),
            "B".to_string()
        ),
        "le GQL rend la même relation orientée après réouverture"
    );
    // Trois feuilles uniques, dont deux vues à travers AB.
    assert_eq!(
        Connaissances::sur(&store2)
            .feuilles(id_t)
            .expect("feuilles")
            .len(),
        3
    );
    assert_eq!(avant2, apres2, "la réouverture non plus n'écrit pas");
}

/// Le même id, refusé typé côté façade, devient `INTROUVABLE` côté port.
///
/// C'est une LIMITE du port, énoncée et non masquée : `Recall` ne sait rendre que
/// `Vec<Fact>`, donc un cycle, une référence absente et une construction `pending`
/// n'ont pas de motif distinct dans le rappel.
#[test]
fn un_refus_type_devient_introuvable_au_port_et_le_motif_reste_sur_la_facade() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");
    let (id_t, _) = composer_le_diamant(&chemin);
    let store = ObrainStore::open(&chemin).expect("réouverture");

    let id_ab = {
        let c = Connaissances::sur(&store);
        let t = c.definition(id_t).expect("T");
        let p1 = t.children.keys().next().expect("enfant").target;
        c.definition(p1)
            .expect("P1")
            .children
            .keys()
            .next()
            .expect("AB")
            .target
    };
    store.db().create_edge(id_ab, id_t, "child");

    assert!(
        matches!(
            Connaissances::sur(&store).feuilles(id_t),
            Err(ErreurComposition::Moteur(ResolveError::Cycle(_)))
        ),
        "le motif vit sur la façade"
    );

    let id = id_de(id_t);
    let ancres = this_harness::anchors(&[Message::user(id.clone())]);
    let msg =
        futures::executor::block_on(this_harness::rappel(&ancres, &RappelCompose::sur(&store)))
            .expect("message de rappel");
    let texte = msg.text();
    let ligne = texte
        .lines()
        .find(|l| l.starts_with(&format!("- {id}")))
        .unwrap_or_else(|| panic!("aucune ligne pour {id} : {texte}"));
    assert!(ligne.contains("INTROUVABLE"), "{ligne}");
    assert!(
        !ligne.contains("connaissance composée"),
        "aucun fait fabriqué : {ligne}"
    );
}

/// Une construction `pending` **COHÉRENTE** n'est ni servie ni projetée.
///
/// C'était le trou : `read_spec` et `resolve` réussissent sur un `pending` dès que la
/// dernière arête est écrite, avant le marqueur `complete`. Un témoin qui omettait
/// l'arête tombait sur `KeyDivergence` — un autre refus, qui ne prouvait rien. Ici le
/// `pending` est bâti avec EXACTEMENT les écritures de `construct`, moins la dernière :
/// il est lisible et résoluble, et doit pourtant être refusé.
#[test]
fn une_construction_pending_coherente_n_est_ni_servie_ni_projetee() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");

    let (id_pending, id_complete) = {
        let store = ObrainStore::open(&chemin).expect("ouverture");
        let m1 = store.db().create_node(&["membre"]);
        let m2 = store.db().create_node(&["membre"]);

        // Les écritures de `construct`, dans le même ordre, SANS le marqueur final.
        let p = spec(&[m1, m2], &[]);
        let racine = store.db().create_node(&["structure"]);
        store
            .db()
            .set_node_property(racine, KEY_CANONICAL, Value::from(p.structural_key()));
        store
            .db()
            .set_node_property(racine, KEY_STATE, Value::from("pending"));
        for membre in &p.members {
            store.db().create_edge(racine, *membre, "member");
        }

        // Une connaissance COMPLÈTE à côté : la non-régression se prouve dans le MÊME magasin.
        let complete = Connaissances::sur(&store)
            .composer(&spec(&[m1], &[]))
            .expect("complète");
        store.commit_wal().expect("flush");
        (racine, complete.id)
    };

    let store = ObrainStore::open(&chemin).expect("réouverture");
    let c = Connaissances::sur(&store);

    // L'état est VISIBLE et n'est pas « inconnu » : `pending`, publié jamais.
    assert_eq!(c.etat(id_pending).as_deref(), Some("pending"));
    assert_eq!(c.etat(id_complete).as_deref(), Some("complete"));

    // Les projections EXPOSÉES refusent le non-publié — et le refus est nommé, pas vide.
    assert!(
        matches!(
            c.feuilles(id_pending),
            Err(ErreurComposition::Incomplete(id)) if id == id_pending
        ),
        "une projection non complète n'est pas exposée"
    );
    // La DÉFINITION reste lisible : c'est une lecture, pas une publication.
    assert!(
        c.definition(id_pending).is_ok(),
        "relire une définition n'est pas la publier"
    );

    // Le PORT ne sert aucun fait pour elle — et n'écrit RIEN.
    let avant = {
        let w = store.db().wal_status();
        (
            store.db().node_count(),
            store.db().edge_count(),
            w.record_count,
            w.current_epoch,
        )
    };
    let ids = [id_de(id_pending), id_de(id_complete)];
    let ancres = this_harness::anchors(&[Message::user(format!("{} {}", ids[0], ids[1]))]);
    let msg =
        futures::executor::block_on(this_harness::rappel(&ancres, &RappelCompose::sur(&store)))
            .expect("message de rappel");
    let texte = msg.text().to_string();
    let apres = {
        let w = store.db().wal_status();
        (
            store.db().node_count(),
            store.db().edge_count(),
            w.record_count,
            w.current_epoch,
        )
    };

    let ligne = |id: &str| {
        texte
            .lines()
            .find(|l| l.starts_with(&format!("- {id}")))
            .unwrap_or_else(|| panic!("aucune ligne pour {id} : {texte}"))
            .to_string()
    };
    let pending = ligne(&ids[0]);
    assert!(
        pending.contains("INTROUVABLE"),
        "un pending cohérent n'est pas un fait : {pending}"
    );
    assert!(
        !pending.contains("connaissance composée"),
        "aucun fait fabriqué pour un non-publié : {pending}"
    );
    // Et la COMPLÈTE, elle, est bien servie : le refus ne casse pas les anciennes.
    let complete = ligne(&ids[1]);
    assert!(
        complete.contains("connaissance composée") && complete.contains("structure complète"),
        "une connaissance complète reste servie : {complete}"
    );
    assert_eq!(avant, apres, "le rappel n'écrit pas (WAL compris)");
}

/// Sur un magasin NON ÉCRIVABLE, rien n'est écrit ni servi.
///
/// Ce témoin prouve EXACTEMENT ceci : `construct` ne rend aucune erreur d'écriture
/// (`create_node` du substrat rend un identifiant brut) et `read_spec` relit l'état EN
/// MÉMOIRE, donc sans garde la façade aurait rendu une composition jamais écrite, que le
/// rappel aurait servie comme un fait — disparue à la réouverture suivante.
///
/// Il ne prouve PAS la durabilité après un échec d'`append` WAL sur un magasin
/// INSCRIPTIBLE : le pin `459e3c02` n'offre aucun verdict de publication par `NodeId`
/// (limite nommée dans le module, contre-épreuve native f741 côté Obrain).
#[test]
fn un_magasin_non_ecrivable_n_ecrit_rien_ni_ne_sert() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");

    // Un magasin réel, écrit puis refermé : la base existe sur disque.
    let membres = {
        let store = ObrainStore::open(&chemin).expect("ouverture");
        let m1 = store.db().create_node(&["membre"]);
        let m2 = store.db().create_node(&["membre"]);
        store.commit_wal().expect("flush");
        (m1, m2)
    };

    // Réouverture en LECTURE SEULE : toute écriture de `construct` resterait en mémoire.
    let store = ObrainStore::open_read_only(&chemin).expect("ouverture lecture seule");
    assert!(
        store.is_read_only(),
        "le magasin de ce témoin est bien non écrivable"
    );

    // La base des compteurs se prend DANS CETTE ouverture : comparer au WAL d'une AUTRE
    // ouverture ne mesure rien (ses compteurs y repartent de zéro).
    let avant = {
        let w = store.db().wal_status();
        (
            store.db().node_count(),
            store.db().edge_count(),
            w.record_count,
            w.current_epoch,
        )
    };

    let c = Connaissances::sur(&store);
    assert_eq!(
        c.composer(&spec(&[membres.0, membres.1], &[])),
        Err(ErreurComposition::NonEcrivable),
        "un magasin non écrivable n'écrit rien"
    );
    // Les projections d'un id qu'on n'a jamais publié ne sont pas exposées non plus.
    let apres = {
        let w = store.db().wal_status();
        (
            store.db().node_count(),
            store.db().edge_count(),
            w.record_count,
            w.current_epoch,
        )
    };
    assert_eq!(avant, apres, "la garde refuse AVANT d'écrire");
}

/// Cas (1) : `construct` RÉUTILISE un `pending` cohérent sans le compléter.
///
/// Un nœud dont la clé canonique et toutes les arêtes existent, mais qui n'a jamais reçu
/// le marqueur `complete`, est rendu tel quel par `construct`. `composer` ne doit pas le
/// présenter comme une connaissance : la relance d'une composition interrompue est un
/// REFUS NOMMÉ, pas une publication.
#[test]
fn composer_sur_un_pending_existant_le_refuse_au_lieu_de_le_publier() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");

    let (p, racine) = {
        let store = ObrainStore::open(&chemin).expect("ouverture");
        let m1 = store.db().create_node(&["membre"]);
        let m2 = store.db().create_node(&["membre"]);
        let p = spec(&[m1, m2], &[]);
        let racine = store.db().create_node(&["structure"]);
        store
            .db()
            .set_node_property(racine, KEY_CANONICAL, Value::from(p.structural_key()));
        store
            .db()
            .set_node_property(racine, KEY_STATE, Value::from("pending"));
        for membre in &p.members {
            store.db().create_edge(racine, *membre, "member");
        }
        // Le `pending` est LISIBLE et RÉSOLUBLE : c'est ce qui piège `construct`.
        store.commit_wal().expect("flush");
        (p, racine)
    };

    let store = ObrainStore::open(&chemin).expect("réouverture");
    let c = Connaissances::sur(&store);
    assert!(c.definition(racine).is_ok(), "le pending est lisible");
    assert_eq!(c.etat(racine).as_deref(), Some("pending"));

    // La relance de la MÊME définition ne publie rien : elle rend l'occupation.
    assert_eq!(
        c.composer(&p),
        Err(ErreurComposition::Incomplete(racine)),
        "un pending existant n'est pas publié par une relance"
    );
    assert_eq!(
        c.etat(racine).as_deref(),
        Some("pending"),
        "rien n'a été complété"
    );
}
/// Cas (2a) : le parent qui référence un enfant `pending` est refusé AVANT toute écriture.
///
/// La façade vérifie les sous-connaissances FOURNIES avant `construct` : composer un
/// parent sur une structure inachevée n'écrit ni nœud, ni arête, ni WAL.
#[test]
fn un_enfant_pending_rend_le_parent_refuse_avant_toute_ecriture() {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");

    let (id_enfant, m2) = {
        let store = ObrainStore::open(&chemin).expect("ouverture");
        let m1 = store.db().create_node(&["membre"]);
        let m2 = store.db().create_node(&["membre"]);
        let p = spec(&[m1], &[]);
        let id_enfant = store.db().create_node(&["structure"]);
        store
            .db()
            .set_node_property(id_enfant, KEY_CANONICAL, Value::from(p.structural_key()));
        store
            .db()
            .set_node_property(id_enfant, KEY_STATE, Value::from("pending"));
        store.db().create_edge(id_enfant, m1, "member");
        store.commit_wal().expect("flush");
        (id_enfant, m2)
    };

    let store = ObrainStore::open(&chemin).expect("réouverture");
    let c = Connaissances::sur(&store);
    let compteurs = || {
        let w = store.db().wal_status();
        (
            store.db().node_count(),
            store.db().edge_count(),
            w.record_count,
            w.current_epoch,
        )
    };

    let avant = compteurs();
    assert_eq!(
        c.composer(&spec(&[m2], &[(enfant(id_enfant, None), 1)])),
        Err(ErreurComposition::Incomplete(id_enfant)),
        "un parent sur une structure inachevée est refusé par la façade"
    );
    assert_eq!(avant, compteurs(), "le refus n'écrit RIEN");
}

/// Cas (2b) : un enfant CORROMPU ne masque pas un petit-enfant `pending`.
///
/// `read_spec` refuse une clé persistée divergente (`KeyDivergence`) ; la DFS de
/// `resolve` ne vérifie PAS cette clé. Sans propagation du refus de LECTURE, un enfant
/// marqué `complete` mais corrompu masquerait un petit-enfant `pending`, et la projection
/// serait servie. La fixture défectueuse est écrite par l'API NATIVE BRUTE : c'est
/// exactement ce que la façade refuse désormais de composer.
fn enfant_corrompu_refuse(etat_petit: &str, attendu: impl FnOnce(NodeId) -> ErreurComposition) {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");

    let (id_parent, petit) = {
        use obrain_engine::composition::Composition;

        let store = ObrainStore::open(&chemin).expect("ouverture");
        let m1 = store.db().create_node(&["membre"]);
        let m2 = store.db().create_node(&["membre"]);

        // Petit-enfant : `pending` cohérent.
        let pg = spec(&[m1], &[]);
        let petit = store.db().create_node(&["structure"]);
        store
            .db()
            .set_node_property(petit, KEY_CANONICAL, Value::from(pg.structural_key()));
        store
            .db()
            .set_node_property(petit, KEY_STATE, Value::from(etat_petit));
        store.db().create_edge(petit, m1, "member");

        // Enfant : marqué `complete`, mais sa clé persistée NE CORRESPOND PAS à sa
        // structure (le petit-enfant `pending` y est accroché).
        let id_enfant = store.db().create_node(&["structure"]);
        store.db().set_node_property(
            id_enfant,
            KEY_CANONICAL,
            Value::from("cle-qui-ne-correspond-pas"),
        );
        store
            .db()
            .set_node_property(id_enfant, KEY_STATE, Value::from("complete"));
        store.db().create_edge(id_enfant, petit, "child");

        // Parent écrit par l'API NATIVE : `construct` ne vérifie pas les descendants.
        let parent = Composition::new(store.db())
            .construct(&spec(&[m2], &[(enfant(id_enfant, None), 1)]))
            .expect("parent écrit par l'API brute");
        store.commit_wal().expect("flush");
        (parent, petit)
    };

    let store = ObrainStore::open(&chemin).expect("réouverture");
    let c = Connaissances::sur(&store);

    // `resolve` seul passerait : la façade refuse AVANT, sur le refus de lecture.
    assert_eq!(
        c.feuilles(id_parent),
        Err(attendu(petit)),
        "un enfant corrompu est refusé, il ne masque pas son descendant"
    );

    // Et le port ne sert pas le parent — sans écrire.
    let compteurs = || {
        let w = store.db().wal_status();
        (
            store.db().node_count(),
            store.db().edge_count(),
            w.record_count,
            w.current_epoch,
        )
    };
    let id = id_de(id_parent);
    let avant = compteurs();
    let ancres = this_harness::anchors(&[Message::user(id.clone())]);
    let msg =
        futures::executor::block_on(this_harness::rappel(&ancres, &RappelCompose::sur(&store)))
            .expect("message");
    let apres = compteurs();
    let texte = msg.text();
    let ligne = texte
        .lines()
        .find(|l| l.starts_with(&format!("- {id}")))
        .unwrap_or_else(|| panic!("aucune ligne pour {id} : {texte}"));
    assert!(ligne.contains("INTROUVABLE"), "{ligne}");
    assert!(!ligne.contains("connaissance composée"), "{ligne}");
    assert_eq!(avant, apres, "le rappel n'écrit rien");
}

/// Depuis Obrain #469 (« complete ≠ publié »), `resolve` refuse lui-même un descendant
/// `pending` (`NotPublished`) : il passe AVANT la vérification de complétude de la
/// façade. Le refus reste obligatoire, et il NOMME le petit-enfant — le même variant que
/// celui de la façade (`Incomplete`), pas un `Moteur(...)` qui obligerait chaque
/// consommateur à connaître un détail du moteur pour nommer le nœud.
#[test]
fn un_enfant_corrompu_ne_masque_pas_un_petit_enfant_pending() {
    enfant_corrompu_refuse("pending", ErreurComposition::Incomplete);
}

/// Sans petit-enfant `pending`, `resolve` passe et c'est la LECTURE de la définition de
/// l'enfant qui refuse : la clé persistée divergente est rendue, jamais masquée.
#[test]
fn un_enfant_corrompu_est_refuse_par_la_lecture_meme_sans_petit_enfant_pending() {
    enfant_corrompu_refuse("complete", |_| {
        ErreurComposition::Moteur(ResolveError::KeyDivergence)
    });
}

/// Un rôle NON TEXTUEL ne masque pas un descendant `pending`.
///
/// `read_spec` refuse une arête `child` dont le rôle n'est pas textuel (459e3c02:435-439) ;
/// la DFS de `resolve` la traverse sans contrôler ce rôle. Si la garde sautait le nœud au
/// lieu de propager le refus, le petit-enfant `pending` resterait invisible et la
/// projection serait servie. La fixture défectueuse est écrite par l'API NATIVE BRUTE.
fn role_non_textuel_refuse(
    etat_petit: &str,
    attendu_feuilles: impl FnOnce(NodeId) -> ErreurComposition,
) {
    let td = tempfile::tempdir().unwrap();
    let chemin = td.path().join("kb");

    let (id_parent, id_enfant, m3, petit) = {
        use obrain_engine::composition::Composition;

        let store = ObrainStore::open(&chemin).expect("ouverture");
        let m1 = store.db().create_node(&["membre"]);
        let m2 = store.db().create_node(&["membre"]);
        let m3 = store.db().create_node(&["membre"]);

        // Petit-enfant : `pending` cohérent.
        let pg = spec(&[m1], &[]);
        let petit = store.db().create_node(&["structure"]);
        store
            .db()
            .set_node_property(petit, KEY_CANONICAL, Value::from(pg.structural_key()));
        store
            .db()
            .set_node_property(petit, KEY_STATE, Value::from(etat_petit));
        store.db().create_edge(petit, m1, "member");

        // Enfant marqué `complete`, dont l'arête `child` porte un rôle NON TEXTUEL.
        let spec_enfant = spec(&[m2], &[(enfant(petit, None), 1)]);
        let id_enfant = store.db().create_node(&["structure"]);
        store.db().set_node_property(
            id_enfant,
            KEY_CANONICAL,
            Value::from(spec_enfant.structural_key()),
        );
        store
            .db()
            .set_node_property(id_enfant, KEY_STATE, Value::from("complete"));
        store.db().create_edge(id_enfant, m2, "member");
        let arete = store.db().create_edge(id_enfant, petit, "child");
        store.db().set_edge_property(arete, "role", Value::Int64(7));

        // Parent écrit par l'API NATIVE : `construct` ne vérifie pas les descendants.
        let parent = Composition::new(store.db())
            .construct(&spec(&[m3], &[(enfant(id_enfant, None), 1)]))
            .expect("parent écrit par l'API brute");
        store.commit_wal().expect("flush");
        (parent, id_enfant, m3, petit)
    };

    let store = ObrainStore::open(&chemin).expect("réouverture");
    let c = Connaissances::sur(&store);
    let compteurs = || {
        let w = store.db().wal_status();
        (
            store.db().node_count(),
            store.db().edge_count(),
            w.record_count,
            w.current_epoch,
        )
    };

    // La projection refuse : `resolve` seul serait passé.
    assert_eq!(
        c.feuilles(id_parent),
        Err(attendu_feuilles(petit)),
        "un rôle non textuel est refusé, il ne masque pas son descendant"
    );

    // Le port ne sert pas le parent — sans écrire.
    let id = id_de(id_parent);
    let ancres = this_harness::anchors(&[Message::user(id.clone())]);
    let avant = compteurs();
    let msg =
        futures::executor::block_on(this_harness::rappel(&ancres, &RappelCompose::sur(&store)))
            .expect("message");
    let apres = compteurs();
    let texte = msg.text();
    let ligne = texte
        .lines()
        .find(|l| l.starts_with(&format!("- {id}")))
        .unwrap_or_else(|| panic!("aucune ligne pour {id} : {texte}"));
    assert!(ligne.contains("INTROUVABLE"), "{ligne}");
    assert!(!ligne.contains("connaissance composée"), "{ligne}");
    assert_eq!(avant, apres, "le rappel n'écrit rien");

    // Et `composer` refuse de bâtir dessus, SANS écrire.
    let avant = compteurs();
    assert_eq!(
        c.composer(&spec(&[m3], &[(enfant(id_enfant, None), 1)])),
        Err(ErreurComposition::Moteur(ResolveError::NonTextualRole)),
        "on ne compose pas sur un descendant illisible"
    );
    assert_eq!(avant, compteurs(), "le refus n'écrit rien");
}

/// Depuis Obrain #469, `resolve` refuse d'abord le descendant `pending` : `feuilles` rend
/// `NotPublished`. `composer` refuse par son pré-contrôle, qui ne passe pas par `resolve` :
/// il rend toujours `NonTextualRole`.
#[test]
fn un_role_non_textuel_ne_masque_pas_un_descendant_pending() {
    role_non_textuel_refuse("pending", ErreurComposition::Incomplete);
}

/// Sans descendant `pending`, la LECTURE de l'enfant refuse le rôle non textuel.
#[test]
fn un_role_non_textuel_est_refuse_par_la_lecture_meme_sans_descendant_pending() {
    role_non_textuel_refuse("complete", |_| {
        ErreurComposition::Moteur(ResolveError::NonTextualRole)
    });
}
