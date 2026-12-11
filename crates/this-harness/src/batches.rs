//! Regroupement d'appels d'outils en lots parallélisables.
//!
//! [`plan_batches`] est une **fonction pure** : elle reçoit les appels demandés par le
//! modèle et les spécifications enrichies (dont [`ToolSpec::parallel_safe`]), et rend
//! des lots ordonnés. Le harnais les exécute ensuite lot par lot, en parallèle au sein
//! de chaque lot (voir C2 — `join_all` dans `pump`).
//!
//! Règles de découpe :
//! 1. Un outil non `parallel_safe` forme toujours un lot de taille 1.
//! 2. Des appels consécutifs `parallel_safe` sont groupés dans le même lot.
//! 3. Si un appel `parallel_safe` référence l'`id` d'un appel antérieur du même lot
//!    dans ses arguments (dépendance de données), le lot est coupé avant lui.

use this_agent::evidence::{Declaration, Effect};

use crate::wire::{ToolCall, ToolSpec};

/// Un outil dont l'effet est `Read` ou `Note` peut tourner en parallèle sans risque :
/// il ne modifie pas le monde.
pub fn is_parallel_safe(tool: &str, declarations: &[Declaration]) -> bool {
    declarations
        .iter()
        .find(|d| d.tool == tool)
        .map(|d| matches!(d.effect, Effect::Read | Effect::Note))
        .unwrap_or(false)
}

/// Un lot d'appels à exécuter ensemble. Les indices sont des positions dans le slice
/// `calls` d'origine.
#[derive(Clone, Debug, PartialEq)]
pub struct Batch {
    /// Indices des appels dans le slice d'origine, dans l'ordre du modèle.
    pub indices: Vec<usize>,
}

/// Regroupe les `calls` en lots exécutables en parallèle.
///
/// `specs` sert à consulter `parallel_safe` par nom d'outil. Un outil sans spec
/// correspondante est considéré non parallélisable (défaut fermé).
pub fn plan_batches(calls: &[ToolCall], specs: &[ToolSpec]) -> Vec<Batch> {
    if calls.is_empty() {
        return Vec::new();
    }

    let safe = |name: &str| -> bool { specs.iter().any(|s| s.name == name && s.parallel_safe) };

    let mut batches: Vec<Batch> = Vec::new();
    let mut current = Batch {
        indices: Vec::new(),
    };
    // Les ids déjà dans le lot courant : un argument qui les cite est une dépendance.
    let mut ids_in_batch: Vec<&str> = Vec::new();

    for (i, call) in calls.iter().enumerate() {
        let call_safe = safe(&call.name);

        if !call_safe {
            // Un outil non-safe : d'abord, flush le lot courant s'il est non vide.
            if !current.indices.is_empty() {
                batches.push(current);
                current = Batch {
                    indices: Vec::new(),
                };
                ids_in_batch.clear();
            }
            // Puis, un lot de taille 1 pour cet appel.
            batches.push(Batch { indices: vec![i] });
            // ids_in_batch reste vide : le prochain lot repart à zéro.
        } else {
            // Appel safe : vérifie la dépendance d'arguments.
            let has_dep = has_argument_dependency(call, &ids_in_batch);
            if has_dep && !current.indices.is_empty() {
                // Coupe : flush le lot courant, et ce call démarre un nouveau lot.
                batches.push(current);
                current = Batch {
                    indices: Vec::new(),
                };
                ids_in_batch.clear();
            }
            current.indices.push(i);
            ids_in_batch.push(&call.id);
        }
    }

    if !current.indices.is_empty() {
        batches.push(current);
    }

    batches
}

/// Cherche si les arguments de `call` contiennent l'id d'un des appels du lot courant
/// (signe d'une dépendance de données entre appels parallèles).
fn has_argument_dependency(call: &ToolCall, ids_in_batch: &[&str]) -> bool {
    if ids_in_batch.is_empty() {
        return false;
    }
    let args_str = call.arguments.to_string();
    ids_in_batch.iter().any(|id| args_str.contains(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn decl_read(name: &str) -> Declaration {
        Declaration::reads(name)
    }

    fn decl_write(name: &str) -> Declaration {
        Declaration::writes(name)
    }

    fn spec(name: &str, parallel_safe: bool) -> ToolSpec {
        ToolSpec {
            name: name.into(),
            description: String::new(),
            parameters: json!({}),
            parallel_safe,
        }
    }

    fn call(id: &str, name: &str) -> ToolCall {
        ToolCall {
            id: id.into(),
            name: name.into(),
            arguments: json!({}),
        }
    }

    fn call_with_args(id: &str, name: &str, arguments: serde_json::Value) -> ToolCall {
        ToolCall {
            id: id.into(),
            name: name.into(),
            arguments,
        }
    }

    // ── is_parallel_safe ────────────────────────────────────────

    #[test]
    fn read_est_safe() {
        let decls = [decl_read("lire_fichier")];
        assert!(is_parallel_safe("lire_fichier", &decls));
    }

    #[test]
    fn note_est_safe() {
        let decls = [Declaration::notes("memo")];
        assert!(is_parallel_safe("memo", &decls));
    }

    #[test]
    fn write_n_est_pas_safe() {
        let decls = [decl_write("ecrire")];
        assert!(!is_parallel_safe("ecrire", &decls));
    }

    #[test]
    fn exec_n_est_pas_safe() {
        let decls = [Declaration::execs("shell")];
        assert!(!is_parallel_safe("shell", &decls));
    }

    #[test]
    fn network_n_est_pas_safe() {
        let decls = [Declaration::networks("http")];
        assert!(!is_parallel_safe("http", &decls));
    }

    #[test]
    fn sans_declaration_pas_safe() {
        let decls: Vec<Declaration> = vec![];
        assert!(!is_parallel_safe("inconnu", &decls));
    }

    // ── plan_batches ────────────────────────────────────────────

    #[test]
    fn vide_donne_rien() {
        assert_eq!(plan_batches(&[], &[]), Vec::<Batch>::new());
    }

    #[test]
    fn un_seul_appel_safe_donne_un_lot() {
        let specs = [spec("lire", true)];
        let calls = [call("c1", "lire")];
        let lots = plan_batches(&calls, &specs);
        assert_eq!(lots, vec![Batch { indices: vec![0] }]);
    }

    #[test]
    fn un_seul_appel_non_safe_donne_un_lot() {
        let specs = [spec("ecrire", false)];
        let calls = [call("c1", "ecrire")];
        let lots = plan_batches(&calls, &specs);
        assert_eq!(lots, vec![Batch { indices: vec![0] }]);
    }

    #[test]
    fn appels_safe_contigus_groupes() {
        let specs = [spec("lire", true)];
        let calls = [call("c1", "lire"), call("c2", "lire"), call("c3", "lire")];
        let lots = plan_batches(&calls, &specs);
        assert_eq!(
            lots,
            vec![Batch {
                indices: vec![0, 1, 2],
            }]
        );
    }

    #[test]
    fn ecriture_isole() {
        let specs = [spec("lire", true), spec("ecrire", false)];
        let calls = [
            call("c1", "lire"),
            call("c2", "lire"),
            call("c3", "ecrire"),
            call("c4", "lire"),
        ];
        let lots = plan_batches(&calls, &specs);
        assert_eq!(
            lots,
            vec![
                Batch {
                    indices: vec![0, 1],
                },
                Batch { indices: vec![2] },
                Batch { indices: vec![3] },
            ]
        );
    }

    #[test]
    fn deux_ecritures_consecutives_deux_lots() {
        let specs = [spec("ecrire", false)];
        let calls = [call("c1", "ecrire"), call("c2", "ecrire")];
        let lots = plan_batches(&calls, &specs);
        assert_eq!(
            lots,
            vec![Batch { indices: vec![0] }, Batch { indices: vec![1] },]
        );
    }

    #[test]
    fn outil_inconnu_non_safe() {
        let specs: Vec<ToolSpec> = vec![];
        let calls = [call("c1", "mystere")];
        let lots = plan_batches(&calls, &specs);
        assert_eq!(lots, vec![Batch { indices: vec![0] }]);
    }

    #[test]
    fn dependance_argument_coupe_le_lot() {
        let specs = [spec("lire", true)];
        let calls = [
            call("c1", "lire"),
            call_with_args("c2", "lire", json!({"ref": "c1"})),
        ];
        let lots = plan_batches(&calls, &specs);
        // c2 cite c1 dans ses arguments → lot coupé
        assert_eq!(
            lots,
            vec![Batch { indices: vec![0] }, Batch { indices: vec![1] },]
        );
    }

    #[test]
    fn pas_de_dependance_pas_de_coupure() {
        let specs = [spec("lire", true)];
        let calls = [
            call("c1", "lire"),
            call_with_args("c2", "lire", json!({"path": "/tmp/x"})),
        ];
        let lots = plan_batches(&calls, &specs);
        assert_eq!(
            lots,
            vec![Batch {
                indices: vec![0, 1],
            }]
        );
    }

    #[test]
    fn scenario_mixte_complet() {
        // R R W R R R W W R
        let specs = [spec("lire", true), spec("ecrire", false)];
        let calls = [
            call("c1", "lire"),
            call("c2", "lire"),
            call("c3", "ecrire"),
            call("c4", "lire"),
            call("c5", "lire"),
            call("c6", "lire"),
            call("c7", "ecrire"),
            call("c8", "ecrire"),
            call("c9", "lire"),
        ];
        let lots = plan_batches(&calls, &specs);
        assert_eq!(
            lots,
            vec![
                Batch {
                    indices: vec![0, 1],
                }, // R R
                Batch { indices: vec![2] }, // W
                Batch {
                    indices: vec![3, 4, 5],
                }, // R R R
                Batch { indices: vec![6] }, // W
                Batch { indices: vec![7] }, // W
                Batch { indices: vec![8] }, // R
            ]
        );
    }

    // ── is_parallel_safe intégré au enrichissement ──────────────

    #[test]
    fn enrichissement_depuis_declarations() {
        let decls = [decl_read("lire"), decl_write("ecrire")];
        assert!(is_parallel_safe("lire", &decls));
        assert!(!is_parallel_safe("ecrire", &decls));
        assert!(!is_parallel_safe("absent", &decls));
    }
}
