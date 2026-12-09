//! Ce que fait l'app qui branche le client : lister les commandes dans SON
//! `generate_handler!` (avec ses autres commandes) et gérer un `ClientCompte`.
#![cfg(feature = "tauri")]

use this_account_client::tauri as compte;

/// L'app mêle ses propres commandes à celles du compte : doit compiler pour tout runtime.
// Compilé, jamais appelé : la preuve est que le `generate_handler!` ci-dessous se construit.
#[allow(dead_code)]
#[tauri::command]
fn commande_de_l_app() -> u32 {
    1
}

#[allow(dead_code)]
fn gestionnaire_de_l_app<R: tauri::Runtime>()
-> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        compte::compte_demarrer,
        compte::compte_verifier,
        compte::compte_inscrire,
        compte::compte_etat,
        compte::compte_valider,
        compte::compte_deconnecter,
        compte::compte_profil_lire,
        compte::compte_profil_ecrire,
        compte::compte_profil_resoudre,
        compte::compte_appareils,
        compte::compte_pseudo_disponible,
        compte::compte_revoquer_appareil,
        compte::compte_moi,
        compte::compte_renvoyer,
        compte::compte_abandonner,
        compte::compte_services,
        commande_de_l_app,
    ]
}

#[test]
fn le_gestionnaire_prêt_à_l_emploi_existe() {
    fn _prend<R: tauri::Runtime>() {
        let _ = compte::gestionnaire::<R>();
    }
}
