//! # La suite de conformité d'un [`ToolRepo`]
//!
//! Un dépôt d'outils a deux implémentations qui doivent se comporter à l'identique : la
//! version en mémoire ([`MemRepo`](crate::MemRepo)) et celle de l'hôte (un graphe). Sans un
//! contrat exécutable, elles dérivent — et le catalogue, qui ne voit que le port, se met à
//! donner des réponses différentes selon l'endroit où il range ses outils.
//!
//! [`check_repo`] joue ce contrat sur n'importe quelle implémentation. Il PANIQUE à la
//! première violation, avec le nom de la règle : c'est un banc d'essai, pas une API
//! d'exécution. Un hôte l'appelle depuis ses tests, sur un dépôt **vide** :
//!
//! ```ignore
//! this_harness::conformance::check_repo(&|| Rc::new(MonDepot::temporaire()));
//! ```
//!
//! `make` est appelée une fois par règle : chaque règle part d'un dépôt neuf.

use std::rc::Rc;

use serde_json::json;

use crate::catalogue::{
    RecipeStep, StoredVector, ToolDef, ToolRecord, ToolRepo, ToolStats, ToolStatus, steps_hash,
};
use crate::embed::EmbeddingModel;

fn record(name: &str, description: &str, n: u32, seq: u64) -> ToolRecord {
    let steps = vec![RecipeStep {
        tool: "task_list".to_string(),
        args: json!({ "n": n }),
        pipeline: None,
    }];
    ToolRecord {
        name: name.to_string(),
        versions: vec![ToolDef {
            version: 1,
            description: description.to_string(),
            parameters: json!({"type": "object", "properties": {}, "required": []}),
            steps_hash: steps_hash(&steps),
            steps,
            tags: vec!["conformite".to_string()],
            note: "création".to_string(),
            seq,
            stats: ToolStats::default(),
        }],
        status: ToolStatus::Active,
        dropped: 0,
    }
}

fn retired(mut record: ToolRecord) -> ToolRecord {
    record.status = ToolStatus::Retired {
        reason: "test".to_string(),
        replaced_by: None,
    };
    record
}

/// Joue le contrat. `make` rend un dépôt VIDE ; elle est appelée une fois par règle.
pub async fn check_repo(make: &dyn Fn() -> Rc<dyn ToolRepo>) {
    // 1. Un dépôt neuf est vide, et ne rend jamais rien d'inventé.
    let r = make();
    assert_eq!(r.len().await.unwrap(), 0, "vide : len");
    assert!(r.is_empty().await.unwrap(), "vide : is_empty");
    assert_eq!(r.active_len().await.unwrap(), 0, "vide : active_len");
    assert!(r.get("rien").await.unwrap().is_none(), "vide : get");
    assert!(r.recent(5).await.unwrap().is_empty(), "vide : recent");
    assert!(
        r.candidates("n'importe quoi", 5).await.unwrap().is_empty(),
        "vide : candidates"
    );
    assert!(
        r.active_with_steps("deadbeef", None)
            .await
            .unwrap()
            .is_none(),
        "vide : active_with_steps"
    );
    assert!(r.capacity() >= 1, "capacity au moins 1");
    let model = EmbeddingModel {
        nom: "conformite".to_string(),
        dimension: 2,
        revision: None,
    };
    // `None` : pas de recherche vectorielle (déclaré). `Some` : il y en a une, et la règle 12 la
    // joue sur des données PRÉSENTES.
    let vectoriel = r.semantic_neighbors(&[1.0, 0.0], &model, 5).await.unwrap();
    assert!(
        vectoriel.as_ref().is_none_or(Vec::is_empty),
        "vide : semantic_neighbors"
    );
    assert!(r.proposed(5).await.unwrap().is_empty(), "vide : proposed");
    assert!(
        r.stale(u64::MAX, 5).await.unwrap().is_empty(),
        "vide : stale"
    );

    // 2. L'horloge est strictement croissante.
    let r = make();
    let (a, b, c) = (
        r.tick().await.unwrap(),
        r.tick().await.unwrap(),
        r.tick().await.unwrap(),
    );
    assert!(a < b && b < c, "tick strictement croissant : {a} {b} {c}");

    // 3. put puis get rend EXACTEMENT ce qui a été écrit (tous les champs).
    let r = make();
    let rec = record(
        "alpha_un",
        "Liste les factures du mois",
        1,
        r.tick().await.unwrap(),
    );
    r.put(&rec).await.expect("put");
    assert_eq!(
        r.get("alpha_un").await.unwrap(),
        Some(rec.clone()),
        "aller-retour complet"
    );
    assert_eq!(
        (r.len().await.unwrap(), r.active_len().await.unwrap()),
        (1, 1),
        "compteurs après un put"
    );

    // 4. put REMPLACE : même nom, pas de doublon, la nouvelle version est lue.
    let mut two = rec.clone();
    let mut v2 = two.versions[0].clone();
    v2.version = 2;
    v2.description = "Liste les factures, version deux".to_string();
    v2.seq = r.tick().await.unwrap();
    two.versions.push(v2);
    r.put(&two).await.expect("put 2");
    assert_eq!(
        r.len().await.unwrap(),
        1,
        "remplacer ne crée pas un second outil"
    );
    assert_eq!(
        r.get("alpha_un").await.unwrap().unwrap().versions.len(),
        2,
        "les versions suivent"
    );
    assert_eq!(
        r.get("alpha_un").await.unwrap().unwrap().current().version,
        2,
        "la courante est la dernière"
    );

    // 5. active_with_steps : par empreinte, `except` exclu, un outil retiré jamais rendu.
    let r = make();
    let a = record("alpha_un", "Premier outil", 1, r.tick().await.unwrap());
    let b = record("bravo_deux", "Second outil", 2, r.tick().await.unwrap());
    r.put(&a).await.unwrap();
    r.put(&b).await.unwrap();
    let h = a.current().steps_hash.clone();
    assert_eq!(
        r.active_with_steps(&h, None).await.unwrap().as_deref(),
        Some("alpha_un"),
        "trouvé par empreinte"
    );
    assert_eq!(
        r.active_with_steps(&h, Some("alpha_un")).await.unwrap(),
        None,
        "except exclu"
    );
    assert_eq!(
        r.active_with_steps("inconnue", None).await.unwrap(),
        None,
        "empreinte inconnue"
    );
    r.put(&retired(a.clone())).await.unwrap();
    assert_eq!(
        r.active_with_steps(&h, None).await.unwrap(),
        None,
        "un outil retiré n'est jamais un doublon"
    );
    assert_eq!(
        (r.len().await.unwrap(), r.active_len().await.unwrap()),
        (2, 1),
        "retiré : len garde, active_len baisse"
    );

    // 6. recent : seq décroissant, borné, actifs seulement.
    let r = make();
    for (i, name) in ["un_outil", "deux_outil", "trois_outil"].iter().enumerate() {
        r.put(&record(
            name,
            &format!("outil {i}"),
            i as u32,
            r.tick().await.unwrap(),
        ))
        .await
        .unwrap();
    }
    let recent = r.recent(2).await.unwrap();
    assert_eq!(recent.len(), 2, "recent borné");
    assert_eq!(
        recent[0].0, "trois_outil",
        "recent : le plus récent d'abord"
    );
    assert!(recent[0].1 > recent[1].1, "recent : seq décroissant");
    r.put(&retired(record("trois_outil", "outil 2", 2, 99)))
        .await
        .unwrap();
    assert!(
        r.recent(10)
            .await
            .unwrap()
            .iter()
            .all(|(n, _)| n != "trois_outil"),
        "recent n'inclut pas un outil retiré"
    );

    // 7. candidates : actifs seulement, le plus proche d'abord, borné par k.
    let r = make();
    r.put(&record(
        "liste_factures",
        "Liste les factures impayées du mois",
        1,
        r.tick().await.unwrap(),
    ))
    .await
    .unwrap();
    r.put(&record(
        "rotation_cles",
        "Fait tourner les clés de sauvegarde",
        2,
        r.tick().await.unwrap(),
    ))
    .await
    .unwrap();
    r.put(&record(
        "export_notes",
        "Exporte les notes en markdown",
        3,
        r.tick().await.unwrap(),
    ))
    .await
    .unwrap();
    let found = r.candidates("factures impayées", 5).await.unwrap();
    assert_eq!(
        found.first().map(String::as_str),
        Some("liste_factures"),
        "le plus proche d'abord : {found:?}"
    );
    assert!(
        r.candidates("factures", 1).await.unwrap().len() <= 1,
        "k borne le résultat"
    );
    assert!(
        r.candidates("zzzzqqqq", 5).await.unwrap().is_empty(),
        "rien de proche : rien"
    );
    r.put(&retired(record(
        "liste_factures",
        "Liste les factures impayées du mois",
        1,
        50,
    )))
    .await
    .unwrap();
    assert!(
        !r.candidates("factures impayées", 5)
            .await
            .unwrap()
            .iter()
            .any(|n| n == "liste_factures"),
        "candidates n'inclut pas un outil retiré"
    );

    // 8. Les états non actifs (proposé, dormant) : relus EXACTEMENT, comptés dans `len`, et
    //    jamais rendus là où seuls les actifs comptent (active_len, recent, candidates,
    //    active_with_steps).
    let r = make();
    let mut proposed = record(
        "propose_un",
        "Liste les factures proposées",
        1,
        r.tick().await.unwrap(),
    );
    proposed.status = ToolStatus::Proposed;
    let mut dormant = record(
        "dormant_deux",
        "Liste les factures dormantes",
        2,
        r.tick().await.unwrap(),
    );
    dormant.status = ToolStatus::Dormant;
    r.put(&proposed).await.expect("put proposé");
    r.put(&dormant).await.expect("put dormant");
    assert_eq!(
        r.get("propose_un").await.unwrap(),
        Some(proposed.clone()),
        "un outil proposé se relit avec son état"
    );
    assert_eq!(
        r.get("dormant_deux").await.unwrap(),
        Some(dormant.clone()),
        "un outil dormant se relit avec son état"
    );
    assert_eq!(
        (r.len().await.unwrap(), r.active_len().await.unwrap()),
        (2, 0),
        "proposé et dormant : comptés, mais pas actifs"
    );
    assert!(
        r.recent(10).await.unwrap().is_empty(),
        "recent n'inclut ni proposé ni dormant"
    );
    assert!(
        r.candidates("factures", 10).await.unwrap().is_empty(),
        "candidates n'inclut ni proposé ni dormant"
    );
    assert_eq!(
        r.active_with_steps(&proposed.current().steps_hash, None)
            .await
            .unwrap(),
        None,
        "un outil proposé n'est pas un doublon actif"
    );
    assert_eq!(
        r.active_with_steps(&dormant.current().steps_hash, None)
            .await
            .unwrap(),
        None,
        "un outil dormant n'est pas un doublon actif"
    );

    // 9. L'horloge survit aux écritures : jamais de retour en arrière.
    let r = make();
    let before = r.tick().await.unwrap();
    r.put(&record("alpha_un", "d", 1, before)).await.unwrap();
    assert!(r.tick().await.unwrap() > before, "tick continue après put");

    // 10. Une définition ne se perd jamais : un pas d'enchaînement (`pipeline`) se persiste et se
    //     relit tel quel, même si le catalogue refuse de l'exécuter aujourd'hui.
    let r = make();
    let mut piped = record(
        "pipe_un",
        "Enchaîne deux outils",
        1,
        r.tick().await.unwrap(),
    );
    piped.versions[0].steps[0].pipeline = Some(json!([{"tool": "task_list", "args": {}}]));
    piped.versions[0].steps_hash = steps_hash(&piped.versions[0].steps);
    r.put(&piped).await.expect("put avec pipeline");
    assert_eq!(
        r.get("pipe_un").await.unwrap(),
        Some(piped),
        "le pas d'enchaînement survit à l'écriture et à la relecture"
    );

    // 11. put_if : la version ET l'état attendus, sinon rien n'est écrit.
    let r = make();
    let un = record("alpha_un", "Premier", 1, r.tick().await.unwrap());
    if let Some(port) = r.atomic() {
        let mut v2 = un.clone();
        v2.versions[0].version = 2;
        assert!(
            !port.put_if(&un, Some(&un)).await.unwrap(),
            "put_if : l'outil attendu n'existe pas"
        );
        assert!(r.get("alpha_un").await.unwrap().is_none(), "rien d'écrit");
        assert!(port.put_if(&un, None).await.unwrap(), "put_if : création");
        assert!(
            !port.put_if(&un, None).await.unwrap(),
            "put_if : le nom est pris"
        );
        let mut utilise = un.clone();
        utilise.versions[0].stats.uses += 1;
        assert!(
            !port.put_if(&un, Some(&utilise)).await.unwrap(),
            "compteurs différents"
        );
        assert_eq!(
            port.get_many(&[un.name.clone(), "absent".into()])
                .await
                .unwrap(),
            std::slice::from_ref(&un)
        );
        let parti = retired(un.clone());
        assert!(
            !port.put_if(&parti, Some(&v2)).await.unwrap(),
            "put_if : autre version"
        );
        assert!(
            port.put_if(&parti, Some(&un)).await.unwrap(),
            "put_if : attendu"
        );
        assert!(
            !port.put_if(&un, Some(&un)).await.unwrap(),
            "put_if : même version mais retiré entre-temps"
        );
        assert_eq!(r.get("alpha_un").await.unwrap(), Some(parti), "inchangé");
    }
    // 12. Les vecteurs.
    check_vecteurs(make, &model, vectoriel.is_some()).await;
}

/// Un dépôt qui se déclare compatible (`Some` à vide) est jugé sur des données présentes ; un
/// dépôt qui ne l'est pas ne doit rien prétendre garder.
async fn check_vecteurs(
    make: &dyn Fn() -> Rc<dyn ToolRepo>,
    model: &EmbeddingModel,
    compatible: bool,
) {
    let vecteur = |a: f32, b: f32| StoredVector {
        model: model.clone(),
        values: vec![a, b],
    };
    let r = make();
    for (i, name) in ["proche_un", "loin_deux", "retire_trois"]
        .iter()
        .enumerate()
    {
        let rec = record(name, "d", i as u32, r.tick().await.unwrap());
        r.put(&rec).await.unwrap();
    }
    if !compatible {
        assert!(
            !r.store_vector("proche_un", 1, &vecteur(1.0, 0.0))
                .await
                .unwrap(),
            "sans recherche vectorielle : aucun vecteur gardé"
        );
        assert!(
            r.semantic_neighbors(&[1.0, 0.0], model, 5)
                .await
                .unwrap()
                .is_none(),
            "capacité absente, peuplé comme à vide"
        );
        return;
    }
    for (name, v) in [
        ("proche_un", vecteur(1.0, 0.0)),
        ("loin_deux", vecteur(1.0, 1.0)),
        ("retire_trois", vecteur(1.0, 0.0)),
    ] {
        assert!(r.store_vector(name, 1, &v).await.unwrap(), "store_vector");
        assert_eq!(
            r.get_vector(name, 1).await.unwrap(),
            Some(v),
            "get_vector rend exactement"
        );
    }
    let trois = r.get("retire_trois").await.unwrap().unwrap();
    r.put(&retired(trois)).await.unwrap();

    let voisins = |k: usize| {
        let r = r.clone();
        async move {
            r.semantic_neighbors(&[1.0, 0.0], model, k)
                .await
                .unwrap()
                .expect("capacité déclarée")
                .into_iter()
                .map(|v| (v.name, v.version, (v.similarite * 1000.0).round() as i64))
                .collect::<Vec<_>>()
        }
    };
    let attendu = |n: &str, v: u32, s: i64| (n.to_string(), v, s);
    assert_eq!(
        voisins(5).await,
        [attendu("proche_un", 1, 1000), attendu("loin_deux", 1, 707)],
        "cosinus décroissant, version courante, actifs seulement"
    );
    assert_eq!(voisins(1).await.len(), 1, "k borne le résultat");

    // Une version nouvelle sans vecteur : l'ancien vecteur ne parle plus pour l'outil.
    let mut deux = r.get("proche_un").await.unwrap().unwrap();
    let mut v2 = deux.versions[0].clone();
    v2.version = 2;
    v2.seq = r.tick().await.unwrap();
    deux.versions.push(v2);
    r.put(&deux).await.unwrap();
    assert_eq!(voisins(5).await, [attendu("loin_deux", 1, 707)]);
    assert!(
        r.get_vector("proche_un", 1).await.unwrap().is_some(),
        "put garde les vecteurs des versions restantes"
    );
    assert!(
        r.store_vector("proche_un", 2, &vecteur(1.0, 0.0))
            .await
            .unwrap()
    );
    assert_eq!(voisins(1).await, [attendu("proche_un", 2, 1000)]);

    // La version 1 sort : son vecteur aussi, et ne revient pas.
    deux.versions.remove(0);
    deux.dropped = 1;
    r.put(&deux).await.unwrap();
    assert!(
        r.get_vector("proche_un", 1).await.unwrap().is_none(),
        "vecteur d'une version élaguée"
    );
    assert!(r.get_vector("proche_un", 2).await.unwrap().is_some());
    for (name, version) in [("proche_un", 1), ("fantome", 1)] {
        assert!(
            !r.store_vector(name, version, &vecteur(1.0, 0.0))
                .await
                .unwrap(),
            "version inconnue : rien de gardé"
        );
        assert!(r.get_vector(name, version).await.unwrap().is_none());
    }

    // Refus : estampille, dimension, nombres.
    let autre = EmbeddingModel {
        nom: "autre".to_string(),
        ..model.clone()
    };
    assert!(
        r.semantic_neighbors(&[1.0, 0.0], &autre, 5).await.is_err(),
        "deux espaces ne se comparent pas"
    );
    for requete in [
        &[1.0_f32][..],
        &[1.0, 0.0, 0.0],
        &[],
        &[0.0, 0.0],
        &[f32::NAN, 0.0],
        &[f32::INFINITY, 0.0],
    ] {
        assert!(
            r.semantic_neighbors(requete, model, 5).await.is_err(),
            "requête invalide acceptée : {requete:?}"
        );
    }
    for faux in [vecteur(f32::NAN, 0.0), vecteur(0.0, 0.0)] {
        assert!(
            r.store_vector("loin_deux", 1, &faux).await.is_err(),
            "vecteur invalide accepté"
        );
    }
    assert_eq!(
        r.get_vector("loin_deux", 1).await.unwrap(),
        Some(vecteur(1.0, 1.0)),
        "un refus ne change rien"
    );
}
