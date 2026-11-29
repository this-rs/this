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
use this::connaissance::{id_de, id_vers_noeud, RappelCompose, PREFIXE_ID};
use this_harness::{anchors, rappel};
use this_harness::Message;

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
    assert_eq!(id_vers_noeud("#note:11111111-2222-3333-4444-555555555555"), None);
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
