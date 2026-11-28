//! T02 — le plus petit témoin de la direction : `priority: i32` + `sortable`.
//!
//! Ce fichier ne vérifie pas « ça marche ». Il mesure **la seule propriété qui compte**
//! (critère décisif d'O-MODULE-PLAN) : ajouter un champ triable ne coûte QUE le
//! manifeste — ni le `handle`, ni l'écran, ni le stockage.
//!
//! Trois mesures, dans cet ordre :
//!
//! 1. **Le champ et le drapeau** — `task.priority` est `I32` et `sortable` dans le
//!    descripteur relu par le vrai `ModuleDescriptor`.
//! 2. **Le contre-épreuve** — le MÊME descripteur, drapeau éteint, ne produit plus la
//!    colonne. Une seule valeur booléenne sépare les deux écrans : rien d'autre n'a
//!    bougé (aucune ligne de `ecran.rs`, de `lib.rs` du module ou de `plan-store`).
//! 3. **Le tri est la même source que l'affichage** — l'ordre rendu par
//!    `handle(list)` est exactement celui qu'implique le `sort` déclaré dans la vue.
//!
//! Et le **delta de l'adaptateur** : `MemoryBackend` ci-dessous est la forme exacte que
//! prendra l'adaptateur `GraphStore` de PO — quatre primitives de ligne
//! (`read_one`, `read_all`, `upsert`, `delete`), aucun nom d'entité ni de champ. Le
//! second domaine (`Journal`), inventé ici, passe par le même adaptateur sans qu'une
//! seule ligne change : c'est la preuve que le coût de l'adaptateur ne croît pas avec le
//! domaine (5 entités, 37 champs déclarés).

use std::collections::BTreeMap;

use serde_json::{Value, json};
use this_descriptor::{CheckProfile, CustomRegistry, FieldType, ModuleDescriptor};
use this_module_plan::{PlanModule, ecran};
use this_module_sdk::{Effect, Entity, Field, Manifest, Module, Op, Request, Response};
// Le SDK et le descripteur ont CHACUN leur `FieldType` (deux types distincts, mesuré ici) :
// le module déclare avec celui du SDK, l'hôte relit avec celui du descripteur.
use this_module_sdk::FieldType as SdkFieldType;

// --------------------------------------------------------------------------------------
// Outils partagés
// --------------------------------------------------------------------------------------

fn req(v: Value) -> Request {
    serde_json::from_value(v).expect("requête valide")
}

/// Le manifeste du module tel qu'il part sur le fil (même source que l'hôte et le front).
fn manifeste_json() -> Value {
    serde_json::to_value(PlanModule::manifest()).expect("manifeste sérialisable")
}

fn descripteur_de(m: &Value) -> ModuleDescriptor {
    let d = ModuleDescriptor::from_json(&serde_json::to_string(m).unwrap())
        .expect("manifeste relu par le vrai descripteur");
    d.check(
        &CustomRegistry::default(),
        CheckProfile::Stored {
            allow_public: false,
        },
    )
    .unwrap_or_else(|e| panic!("check(Stored) : {e:?}"));
    d
}

fn descripteur() -> ModuleDescriptor {
    descripteur_de(&manifeste_json())
}

/// Le contre-épreuve : le manifeste réel, avec `task.priority.sortable` forcé.
/// Aucun autre octet ne change.
fn manifeste_priority(triable: bool) -> Value {
    let mut m = manifeste_json();
    let task = m["entities"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|e| e["name"] == "task")
        .expect("entité `task`");
    let champ = task["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|f| f["name"] == "priority")
        .expect("champ `priority`");
    champ["sortable"] = json!(triable);
    m
}

/// Le `sort` déclaré par la vue `taches` — la donnée dont dépendent à la fois l'en-tête
/// du tableau et l'ordre rendu par `handle(list)`.
fn tri_declare(m: &Value) -> Vec<(String, String)> {
    m["views"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == "taches")
        .expect("vue `taches`")["root"]["brick"]["sort"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["field"].as_str().unwrap().to_owned(),
                c["dir"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// L'ordre qu'implique un tri déclaré, calculé indépendamment du module.
fn ordre_attendu(tri: &[(String, String)], lignes: &[Value]) -> Vec<String> {
    let mut v: Vec<&Value> = lignes.iter().collect();
    for (champ, _) in tri.iter().rev() {
        v.sort_by(|a, b| match (a.get(champ), b.get(champ)) {
            (Some(Value::Number(x)), Some(Value::Number(y))) => x
                .as_f64()
                .partial_cmp(&y.as_f64())
                .unwrap_or(std::cmp::Ordering::Equal),
            (Some(Value::String(x)), Some(Value::String(y))) => x.cmp(y),
            (None, Some(_)) => std::cmp::Ordering::Less,
            (Some(_), None) => std::cmp::Ordering::Greater,
            _ => std::cmp::Ordering::Equal,
        });
    }
    v.iter()
        .map(|l| l["id"].as_str().unwrap().to_owned())
        .collect()
}

fn ids(resp: &Response) -> Vec<String> {
    match resp {
        Response::Ok { output, .. } => output["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["id"].as_str().unwrap().to_owned())
            .collect(),
        Response::Err(e) => panic!("liste attendue : {e:?}"),
    }
}

// --------------------------------------------------------------------------------------
// 1. Le champ : déclaré `i32`, déclaré triable — une seule ligne de descripteur
// --------------------------------------------------------------------------------------

#[test]
fn priority_est_declare_i32_et_triable_dans_le_manifeste() {
    let d = descripteur();
    let task = d
        .entities
        .iter()
        .find(|e| e.name == "task")
        .expect("entité `task`");
    let p = task.field("priority").expect("champ `priority`");

    assert_eq!(p.ty, FieldType::I32, "priority est bien un i32");
    assert!(p.sortable, "priority porte le marqueur `sortable`");
    // Optionnel : une tâche sans priorité reste une tâche (compatibilité PO).
    assert!(p.optional);
}

// --------------------------------------------------------------------------------------
// 2. Le contre-épreuve : un booléen sépare les deux écrans
// --------------------------------------------------------------------------------------

#[test]
fn un_seul_drapeau_produit_la_colonne_sans_toucher_a_rien() {
    let avec = descripteur_de(&manifeste_priority(true));
    let sans = descripteur_de(&manifeste_priority(false));

    let ecran_avec = ecran::liste(&avec, "taches").expect("vue `taches`");
    let ecran_sans = ecran::liste(&sans, "taches").expect("vue `taches`");

    // Avec le drapeau : colonne présente, entière (alignée à droite).
    assert_eq!(
        ecran_avec
            .colonnes
            .iter()
            .map(|c| c.champ.as_str())
            .collect::<Vec<_>>(),
        ["priority", "due_date"]
    );
    assert_eq!(ecran_avec.colonnes[0].nature, ecran::Nature::Entier);

    // Sans le drapeau : la colonne disparaît, `due_date` reste. C'est le MÊME code.
    assert_eq!(
        ecran_sans
            .colonnes
            .iter()
            .map(|c| c.champ.as_str())
            .collect::<Vec<_>>(),
        ["due_date"]
    );

    // Et l'en-tête réel du tableau suit : identité + colonnes triables.
    assert_eq!(
        ecran_avec
            .en_tete()
            .iter()
            .map(|c| c.champ.as_str())
            .collect::<Vec<_>>(),
        ["title", "priority", "due_date"]
    );
    assert_eq!(
        ecran_sans
            .en_tete()
            .iter()
            .map(|c| c.champ.as_str())
            .collect::<Vec<_>>(),
        ["title", "due_date"]
    );
}

// --------------------------------------------------------------------------------------
// 3. Le tri et l'affichage sortent de la même déclaration
// --------------------------------------------------------------------------------------

#[test]
fn l_ordre_rendu_est_celui_du_tri_declare() {
    let m = manifeste_json();
    let tri = tri_declare(&m);
    assert_eq!(
        tri,
        vec![
            ("priority".to_owned(), "asc".to_owned()),
            ("due_date".to_owned(), "asc".to_owned())
        ]
    );

    // Des lignes où priorité ET échéance départagent : l'ordre ne peut pas être un hasard.
    let lignes = json!([
        {"id": "a", "title": "cinq",  "priority": 5, "due_date": "2026-11-10"},
        {"id": "b", "title": "un",    "priority": 1, "due_date": "2026-11-05"},
        {"id": "c", "title": "trois", "priority": 3, "due_date": "2026-11-15"},
        {"id": "d", "title": "un+",   "priority": 1, "due_date": "2026-11-20"}
    ]);

    let resp = PlanModule::handle(req(json!({
        "op": "list", "entity": "task", "rows": lignes.clone()
    })));
    assert_eq!(ids(&resp), ordre_attendu(&tri, lignes.as_array().unwrap()));
    assert_eq!(ids(&resp), ["b", "d", "c", "a"]);
}

// --------------------------------------------------------------------------------------
// 4. Le delta de l'adaptateur : quatre primitives, indépendantes du domaine
// --------------------------------------------------------------------------------------

/// La forme exacte de l'adaptateur `GraphStore` à venir : tout ce qu'un module exige de
/// son hôte tient en quatre opérations de ligne. Aucune ne connaît une entité, un champ
/// ou un type du domaine — le nom d'entité est une **donnée** de l'appel.
trait Backend {
    /// Read path, `get`/`update` : la ligne d'`id`, si elle existe.
    fn read_one(&self, entity: &str, id: &str) -> Option<Value>;
    /// Read path, `list` : toutes les lignes de l'entité.
    fn read_all(&self, entity: &str) -> Vec<Value>;
    /// Write path, `create`/`update` : insère ou remplace, rend l'id retenu.
    fn upsert(&mut self, entity: &str, body: Value) -> String;
    /// Write path, `delete`.
    fn delete(&mut self, entity: &str, id: &str);
}

/// Une implémentation quelconque (ici en mémoire). L'adaptateur PO remplacera le
/// `BTreeMap` par `GraphStore`, sans changer un seul appel de ce pilote.
#[derive(Default)]
struct MemoryBackend {
    tables: BTreeMap<(String, String), Value>,
    seq: BTreeMap<String, u64>,
}

impl Backend for MemoryBackend {
    fn read_one(&self, entity: &str, id: &str) -> Option<Value> {
        self.tables
            .get(&(entity.to_owned(), id.to_owned()))
            .cloned()
    }
    fn read_all(&self, entity: &str) -> Vec<Value> {
        self.tables
            .iter()
            .filter(|((e, _), _)| e == entity)
            .map(|(_, v)| v.clone())
            .collect()
    }
    fn upsert(&mut self, entity: &str, body: Value) -> String {
        let id = body
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| {
                let n = self.seq.entry(entity.to_owned()).or_default();
                *n += 1;
                format!("{entity}-{n}")
            });
        let mut row = body.clone();
        row["id"] = json!(id);
        self.tables.insert((entity.to_owned(), id.clone()), row);
        id
    }
    fn delete(&mut self, entity: &str, id: &str) {
        self.tables.remove(&(entity.to_owned(), id.to_owned()));
    }
}

impl MemoryBackend {
    /// Le nombre de lignes stockées, toutes entités confondues.
    fn vues(&self) -> usize {
        self.tables.len()
    }
}

/// Le pilote : `populate` → `handle` → `apply`, la composition de `plan_store::Store`.
fn driver<M: Module>(b: &mut MemoryBackend, mut req: Request) -> Response {
    match req.op {
        Op::Get | Op::Update => {
            let entity = req.entity.clone().unwrap_or_default();
            if let Some(id) = req.input.get("id").and_then(Value::as_str)
                && let Some(row) = b.read_one(&entity, id)
            {
                req.rows = vec![row];
            }
        }
        Op::List => {
            let entity = req.entity.clone().unwrap_or_default();
            req.rows = b.read_all(&entity);
        }
        Op::Create | Op::Delete | Op::Call => {}
    }
    let resp = M::handle(req);
    if let Response::Ok { effects, .. } = &resp {
        for e in effects {
            match e {
                Effect::Put { entity, body } => {
                    b.upsert(entity, body.clone());
                }
                Effect::Delete { entity, id } => b.delete(entity, id),
                Effect::Emit { .. } | Effect::Log { .. } => {}
            }
        }
    }
    resp
}

/// Le journal des primitives du pilote, tenu hors du backend pour rester lisible.
fn journaliser(resp: &Response) -> Vec<&'static str> {
    match resp {
        Response::Ok { effects, .. } => effects
            .iter()
            .map(|e| match e {
                Effect::Put { .. } => "upsert",
                Effect::Delete { .. } => "delete",
                Effect::Emit { .. } => "emit",
                Effect::Log { .. } => "log",
            })
            .collect(),
        Response::Err(_) => vec![],
    }
}

#[test]
fn quatre_primitives_pour_cinq_entites_et_un_second_domaine() {
    let mut b = MemoryBackend::default();

    // Les cinq entités du domaine passent par les MÊMES quatre primitives.
    let cas: [(&str, Value); 5] = [
        ("plan", json!({"title": "p", "description": "d"})),
        (
            "task",
            json!({"plan": "plan-1", "title": "t", "description": "d", "priority": 3}),
        ),
        ("step", json!({"task": "task-1", "description": "d"})),
        (
            "decision",
            json!({"task": "task-1", "description": "d", "rationale": "r", "alternatives": ["a"]}),
        ),
        (
            "constraint",
            json!({"plan": "plan-1", "constraint_type": "security", "description": "d"}),
        ),
    ];

    for (entite, input) in cas {
        let resp = driver::<PlanModule>(
            &mut b,
            req(json!({"op": "create", "entity": entite, "input": input})),
        );
        assert!(
            matches!(resp, Response::Ok { .. }),
            "create {entite} a échoué : {resp:?}"
        );
        assert_eq!(
            journaliser(&resp),
            ["upsert"],
            "une seule écriture par create"
        );
    }
    assert_eq!(
        b.vues(),
        5,
        "cinq lignes, cinq entités, zéro code par entité"
    );

    // Le second domaine, inventé ici : `entree`, un `priority` triable, un `titre`.
    struct Journal;
    impl Module for Journal {
        fn manifest() -> Manifest {
            let mut m = Manifest::new("journal", "0.1.0");
            m.entities = vec![
                Entity::new("entree", "entrees")
                    .field(Field::string("titre"))
                    .field(
                        Field::new("priority", SdkFieldType::I32)
                            .optional()
                            .sortable(),
                    ),
            ];
            m.views = vec![json!({
                "name": "entrees",
                "surface": "main",
                "title": "Entrées",
                "root": { "type": "leaf", "brick": {
                    "type": "list", "entity": "entree", "label": "titre"
                }}
            })];
            m
        }
        fn handle(r: Request) -> Response {
            let entite = r.entity.clone().unwrap_or_default();
            match r.op {
                Op::Create => Response::ok(r.input.clone()).effect(Effect::put(entite, r.input)),
                Op::List => {
                    // Le jouet trie comme le vrai : d'après le champ qu'il a déclaré
                    // triable (`priority`), pas d'après un nom venu du dehors.
                    let mut rows = r.rows.clone();
                    rows.sort_by_key(|l| l.get("priority").and_then(Value::as_i64).unwrap_or(0));
                    Response::ok(json!({"items": rows}))
                }
                _ => Response::err("inconnu", "op non gérée"),
            }
        }
    }

    let d = descripteur_de(&serde_json::to_value(Journal::manifest()).unwrap());
    let e = ecran::liste(&d, "entrees").expect("vue `entrees`");
    assert_eq!(e.colonnes.len(), 1);
    assert_eq!(e.colonnes[0].champ, "priority");
    assert_eq!(e.colonnes[0].nature, ecran::Nature::Entier);

    // Mêmes primitives, aucun changement dans `driver`, `MemoryBackend` ni l'écran.
    driver::<Journal>(
        &mut b,
        req(json!({"op": "create", "entity": "entree", "input": {"titre": "b", "priority": 9}})),
    );
    driver::<Journal>(
        &mut b,
        req(json!({"op": "create", "entity": "entree", "input": {"titre": "a", "priority": 2}})),
    );
    let liste = driver::<Journal>(&mut b, req(json!({"op": "list", "entity": "entree"})));
    assert_eq!(ids(&liste), ["entree-2", "entree-1"], "trié par priority");
}

// --------------------------------------------------------------------------------------
// 5. Les comptes de lignes — « le module doit être petit »
// --------------------------------------------------------------------------------------

/// Les quatre briques, mesurées à la compilation. Ce sont les chiffres du rapport T02 :
/// ils tiennent dans un test pour qu'une dérive se voie dans la CI, pas dans une revue.
#[test]
fn les_briques_ont_la_taille_annoncee() {
    let module = include_str!("../../this-module-plan/src/lib.rs");
    let ecran_src = include_str!("../../this-module-plan/src/ecran.rs");
    let store = include_str!("../../plan-store/src/lib.rs");

    // Hors `#[cfg(test)]` : ce que le produit embarque réellement.
    let hors_tests = |s: &str| s.lines().take_while(|l| l.trim() != "#[cfg(test)]").count();

    let n_module = hors_tests(module);
    let n_ecran = hors_tests(ecran_src);
    let n_store = hors_tests(store);
    println!(
        "T02 — lignes hors tests : module={n_module} ecran={n_ecran} adaptateur={n_store} \
         (total {} + {} + {} = {})",
        module.lines().count(),
        ecran_src.lines().count(),
        store.lines().count(),
        module.lines().count() + ecran_src.lines().count() + store.lines().count()
    );

    // Plafonds : un module qui doublerait devient visible ici, pas en production.
    assert!(n_module < 420, "module {n_module} lignes");
    assert!(n_ecran < 320, "ecran {n_ecran} lignes");
    assert!(n_store < 180, "adaptateur {n_store} lignes");
}
