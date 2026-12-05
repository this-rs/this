//! Où tourne l'app, et comment elle parle au domaine.

use serde::{Deserialize, Serialize};

/// Où tourne l'app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Surface {
    Desktop,
    Mobile,
    Web,
}

impl Surface {
    /// Nom court affiché dans l'en-tête.
    pub fn id(self) -> &'static str {
        match self {
            Surface::Desktop => "desktop",
            Surface::Mobile => "mobile",
            Surface::Web => "web",
        }
    }

    /// Comment cette surface parle au domaine.
    pub fn transport(self) -> &'static str {
        match self {
            Surface::Desktop | Surface::Mobile => "Tauri invoke",
            Surface::Web => "HTTP /api",
        }
    }

    /// Une coquille native (fenêtre, app installée) plutôt qu'un onglet.
    pub fn is_native(self) -> bool {
        !matches!(self, Surface::Web)
    }
}

/// La cible déclarée au moment du build : `THIS_SURFACE`, lue une seule fois à la compilation.
///
/// `option_env!` et **non** `cfg!(feature = …)` : les features Cargo sont additives et unifiées
/// entre les membres d'un workspace, donc deux features de cible actives dans le même graphe se
/// cumulent — un `cfg!(feature = "target-desktop")` répondrait « bureau » dans un binaire
/// mobile. Une variable d'environnement porte une valeur UNIQUE, qui ne peut pas se cumuler.
///
/// C'est l'app qui la pose (`THIS_SURFACE=desktop cargo …`). Le framework apporte ici le nom et
/// la lecture, pas la décision : une app qui ne dit rien construit pour le web.
pub const BUILD_TARGET: Option<&str> = option_env!("THIS_SURFACE");

/// Vérifie à la COMPILATION que la cible déclarée est connue.
///
/// Un `const fn` n'est évalué que là où il est appelé en contexte constant : sans cette
/// assertion, `THIS_SURFACE=dektop` (faute de frappe) compilait sans broncher et ne paniquait
/// qu'à l'exécution — donc potentiellement jamais, sur un chemin non emprunté. Mesuré le
/// 04/12/2026 : `THIS_SURFACE=dektop cargo check -p this-app` sortait `EXIT=0`.
const _: () = {
    let nom: &[u8] = match BUILD_TARGET {
        Some(valeur) => valeur.as_bytes(),
        None => b"web",
    };
    match depuis_nom(nom) {
        Some(_) => (),
        None => panic!("THIS_SURFACE doit valoir `desktop`, `mobile` ou `web`"),
    }
};

/// La cible d'un nom déclaré. Un nom inconnu n'est **pas** deviné : `None`.
const fn depuis_nom(nom: &[u8]) -> Option<Surface> {
    match nom {
        b"desktop" => Some(Surface::Desktop),
        b"mobile" => Some(Surface::Mobile),
        b"web" => Some(Surface::Web),
        _ => None,
    }
}

impl Surface {
    /// Pour quelle cible ce binaire a-t-il été construit.
    ///
    /// Sans `THIS_SURFACE`, la cible est [`Surface::Web`]. Une valeur **inconnue ne compile
    /// pas** : deviner « web » sur une faute de frappe livrerait un binaire qui se croit web et
    /// parle en HTTP à un domaine qu'il devrait joindre par `invoke`.
    pub const fn from_build() -> Surface {
        let nom: &[u8] = match BUILD_TARGET {
            Some(valeur) => valeur.as_bytes(),
            None => b"web",
        };
        match depuis_nom(nom) {
            Some(surface) => surface,
            None => panic!("THIS_SURFACE doit valoir `desktop`, `mobile` ou `web`"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transports_differ_by_surface() {
        assert_eq!(Surface::Desktop.transport(), "Tauri invoke");
        assert_eq!(Surface::Mobile.transport(), "Tauri invoke");
        assert_eq!(Surface::Web.transport(), "HTTP /api");
    }

    #[test]
    fn web_is_not_native() {
        assert!(!Surface::Web.is_native());
        assert!(Surface::Desktop.is_native());
        assert!(Surface::Mobile.is_native());
    }
    #[test]
    fn la_cible_du_build_se_lit_ou_vaut_le_web() {
        // Vrai que THIS_SURFACE soit posée au build ou non : ce test ne dépend pas de
        // l'environnement de la machine qui le joue.
        let attendu = match BUILD_TARGET {
            None => Surface::Web,
            Some(nom) => depuis_nom(nom.as_bytes()).expect("THIS_SURFACE déclaré mais inconnu"),
        };
        assert_eq!(Surface::from_build(), attendu);
    }

    #[test]
    fn les_trois_noms_declares_sont_reconnus_et_rien_d_autre() {
        assert_eq!(depuis_nom(b"desktop"), Some(Surface::Desktop));
        assert_eq!(depuis_nom(b"mobile"), Some(Surface::Mobile));
        assert_eq!(depuis_nom(b"web"), Some(Surface::Web));
        // Un nom inconnu n'est pas deviné : `from_build` refuse de compiler sur ces valeurs.
        assert_eq!(depuis_nom(b"Desktop"), None, "la casse compte");
        assert_eq!(
            depuis_nom(b"dektop"),
            None,
            "une faute de frappe ne devient pas web"
        );
        assert_eq!(depuis_nom(b""), None);
    }
}
