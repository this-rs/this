//! # Les noms réservés — une seule liste
//!
//! Le harnais compose des outils de deux façons : une **recette** du catalogue
//! ([`CatalogToolbox`](crate::CatalogToolbox), une étape = un outil de l'hôte) et un
//! **pipeline** d'[`execute`](crate::exec::ExecToolbox) (un pas = un outil de l'hôte). Dans
//! les deux cas, certains noms ne sont JAMAIS une cible de composition :
//!
//! - `tools_*` et `custom_*` : le catalogue lui-même et ses outils d'auteur — une recette qui
//!   en appelle une autre est une récursion ;
//! - `execute` : l'enchaînement lui-même — un pipeline dans un pipeline aussi ;
//! - `mcp_*` : les méta-outils de la fédération MCP (proposer, demander une activation,
//!   mettre en quarantaine) — une fédération se change par une personne, pas depuis une
//!   recette ;
//! - `delegate` : la délégation à un sous-agent — elle se décide au tour, pas dans une recette.
//!
//! Deux listes qui dérivent donnent deux politiques ; c'est pourquoi `step_check` (le contrôle
//! des étapes d'une recette) et le filtre de pipeline lisent CETTE liste, et aucune autre.

/// Les noms réservés, exacts.
pub const RESERVED_NAMES: &[&str] = &["execute", "delegate"];

/// Les préfixes réservés : tout nom qui commence par l'un d'eux est réservé, SAUF un nom qui
/// porte `__` (la forme `serveur__outil` des outils MCP : un serveur nommé `mcp_x` ou `tools_x`
/// ne réserve pas ses outils). Voir [`reserved_reason`].
pub const RESERVED_PREFIXES: &[&str] = &["tools_", "custom_", "mcp_"];

/// Pourquoi `name` ne peut être ni l'étape d'une recette ni le pas d'un pipeline ; `None` si
/// le nom est libre. Le motif se lit tel quel dans un refus.
///
/// Les noms EXACTS (`execute`, `delegate`) sont réservés tels quels. Les préfixes ne s'appliquent
/// qu'aux noms sans `__` : `mcp_x__tool` est l'outil `tool` du serveur `mcp_x`, pas un méta-outil.
pub fn reserved_reason(name: &str) -> Option<&'static str> {
    if name == "execute" {
        return Some("`execute` ne se compose pas (pas de récursion)");
    }
    if name == "delegate" {
        return Some("`delegate` ne se compose pas : une délégation se décide au tour");
    }
    if name.contains("__") {
        return None;
    }
    if name.starts_with("tools_") || name.starts_with("custom_") {
        return Some("un outil du catalogue ne se compose pas (pas de récursion)");
    }
    if name.starts_with("mcp_") {
        return Some(
            "un méta-outil `mcp_*` ne se compose pas : la fédération se change par une personne",
        );
    }
    None
}

/// Vrai si `name` est réservé (voir [`reserved_reason`]).
pub fn is_reserved(name: &str) -> bool {
    reserved_reason(name).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_liste_et_les_fonctions_disent_la_meme_chose() {
        for name in RESERVED_NAMES {
            assert!(is_reserved(name), "{name}");
        }
        for prefix in RESERVED_PREFIXES {
            assert!(is_reserved(prefix), "{prefix}");
            assert!(is_reserved(&format!("{prefix}x")), "{prefix}x");
        }
        for libre in [
            "task_list",
            "tool",
            "custom",
            "mcp",
            "executer",
            "delegated",
            "",
        ] {
            assert!(!is_reserved(libre), "{libre}");
            assert_eq!(reserved_reason(libre), None);
        }
    }

    #[test]
    fn chaque_nom_reserve_a_un_motif_lisible() {
        for name in [
            "tools_find",
            "custom_x",
            "execute",
            "mcp_propose",
            "delegate",
        ] {
            let reason = reserved_reason(name).expect(name);
            assert!(!reason.is_empty());
        }
        assert!(
            reserved_reason("custom_x")
                .unwrap()
                .contains("pas de récursion")
        );
    }

    #[test]
    fn un_nom_serveur_outil_n_est_pas_reserve_par_son_prefixe() {
        // `server__tool` : un serveur nommé `mcp_x`, `tools_x` ou `custom_x` ne réserve pas
        // ses outils (découverts avant le socle, visibles depuis ExecToolbox).
        for libre in [
            "mcp_x__tool",
            "tools_x__find",
            "custom_x__go",
            "executes__x",
        ] {
            assert_eq!(reserved_reason(libre), None, "{libre}");
        }
        // Les noms exacts, eux, restent réservés.
        assert!(is_reserved("execute"));
        assert!(is_reserved("delegate"));
        // Et un préfixe nu, sans `__`, reste réservé.
        assert!(is_reserved("tools_find"));
    }
}
