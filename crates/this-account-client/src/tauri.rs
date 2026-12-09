//! Les commandes Tauri génériques du compte (feature `tauri`).
//!
//! L'app gère un [`ClientCompte`] (`app.manage(client)`) et liste ces commandes dans son
//! propre `generate_handler!` :
//!
//! ```ignore
//! use this_account_client::tauri as compte;
//! tauri::Builder::default()
//!     .manage(client)
//!     .invoke_handler(tauri::generate_handler![
//!         compte::compte_demarrer, compte::compte_verifier, compte::compte_inscrire,
//!         compte::compte_etat, compte::compte_valider, compte::compte_deconnecter,
//!         compte::compte_profil_lire, compte::compte_profil_ecrire, compte::compte_profil_resoudre,
//!         compte::compte_appareils, compte::compte_pseudo_disponible,
//!         compte::compte_revoquer_appareil, compte::compte_moi, compte::compte_renvoyer,
//!         compte::compte_abandonner, compte::compte_services,
//!         // … les commandes de l'app
//!     ])
//! ```
//!
//! Une app sans autre commande peut prendre [`gestionnaire`] tel quel.
//!
//! Chaque commande rend un [`EtatCompte`] (ou un [`ErreurPage`]) : **jamais un jeton**. Le
//! jeton de service ([`compte_jeton_service`]) n'est PAS une commande : la coquille l'obtient
//! en Rust et injecte elle-même l'en-tête `Authorization`.

use chrono::NaiveDate;
use serde_json::Value;
use tauri::State;
use this_account::EntreeAnnuaire;

use crate::client::{ClientCompte, ErreurPage, EtatCompte, JetonService};

type Rendu = Result<EtatCompte, ErreurPage>;

/// Demande un code pour un identifiant (téléphone ou email). `indicatif` : `"33"`, `"+33"`…
#[tauri::command]
pub async fn compte_demarrer(
    client: State<'_, ClientCompte>,
    identifiant: String,
    indicatif: Option<String>,
) -> Rendu {
    Ok(client.demarrer(&identifiant, indicatif.as_deref()).await?)
}

/// Vérifie le code. Le code transite par cette commande native, jamais par un état de page.
#[tauri::command]
pub async fn compte_verifier(client: State<'_, ClientCompte>, code: String) -> Rendu {
    Ok(client.verifier(&code).await?)
}

/// Crée le compte après une vérification qui a demandé l'inscription.
#[tauri::command]
pub async fn compte_inscrire(
    client: State<'_, ClientCompte>,
    pseudo: String,
    naissance: Option<NaiveDate>,
) -> Rendu {
    Ok(client.inscrire(&pseudo, naissance).await?)
}

/// L'état local, sans réseau.
#[tauri::command]
pub async fn compte_etat(client: State<'_, ClientCompte>) -> Rendu {
    Ok(client.etat_local()?)
}

/// Le validateur au retour au premier plan : garde la session si le serveur est
/// injoignable, rend l'état déconnecté si le refresh est révoqué.
#[tauri::command]
pub async fn compte_valider(client: State<'_, ClientCompte>) -> Rendu {
    Ok(client.valider_au_premier_plan().await)
}

/// Déconnexion avec révocation côté serveur.
#[tauri::command]
pub async fn compte_deconnecter(client: State<'_, ClientCompte>) -> Rendu {
    Ok(client.deconnecter().await)
}

#[tauri::command]
pub async fn compte_profil_lire(client: State<'_, ClientCompte>) -> Rendu {
    Ok(client.profil_lire().await?)
}

/// Écrit le profil (version optimiste : `revision` lue, ou la dernière lue par la coquille).
#[tauri::command]
pub async fn compte_profil_ecrire(
    client: State<'_, ClientCompte>,
    profil: Value,
    revision: Option<u64>,
) -> Rendu {
    Ok(client.profil_ecrire(profil, revision).await?)
}

/// Tranche un conflit de profil : `garder_local` réécrit la modification de la personne sur
/// la version actuelle du serveur ; sinon elle est abandonnée (le serveur reste).
#[tauri::command]
pub async fn compte_profil_resoudre(client: State<'_, ClientCompte>, garder_local: bool) -> Rendu {
    Ok(client.resoudre_conflit(garder_local).await?)
}

/// Relit les appareils du compte.
#[tauri::command]
pub async fn compte_appareils(client: State<'_, ClientCompte>) -> Rendu {
    client.appareils().await?;
    Ok(client.etat_local()?)
}

/// Révoque un appareil du compte. Celui-ci : déconnexion.
#[tauri::command]
pub async fn compte_revoquer_appareil(client: State<'_, ClientCompte>, id: String) -> Rendu {
    Ok(client.revoquer_appareil(&id).await?)
}

/// Relit l'identité du compte (pseudo, identifiants, identités rattachées) et ses appareils.
#[tauri::command]
pub async fn compte_moi(client: State<'_, ClientCompte>) -> Rendu {
    client.moi().await?;
    client.appareils().await?;
    Ok(client.etat_local()?)
}

/// Redemande un code pour l'identifiant en cours (délai imposé par le serveur).
#[tauri::command]
pub async fn compte_renvoyer(client: State<'_, ClientCompte>) -> Rendu {
    Ok(client.renvoyer().await?)
}

/// Abandonne le parcours en cours (changer d'identifiant).
#[tauri::command]
pub async fn compte_abandonner(client: State<'_, ClientCompte>) -> Rendu {
    Ok(client.abandonner_parcours()?)
}

#[tauri::command]
pub async fn compte_pseudo_disponible(
    client: State<'_, ClientCompte>,
    pseudo: String,
) -> Result<bool, ErreurPage> {
    Ok(client.pseudo_disponible(&pseudo).await?)
}

/// L'annuaire des services du compte (adresses et audiences : aucun secret).
#[tauri::command]
pub async fn compte_services(
    client: State<'_, ClientCompte>,
) -> Result<Vec<EntreeAnnuaire>, ErreurPage> {
    Ok(client.services().await?)
}

/// Un jeton de service pour la coquille (`voix`, `atrium`). PAS une commande Tauri.
pub async fn compte_jeton_service(
    client: &ClientCompte,
    aud: &str,
) -> Result<JetonService, crate::client::ErreurCompte> {
    client.jeton_service(aud).await
}

/// Le gestionnaire prêt à l'emploi, pour une app qui n'a pas d'autre commande.
pub fn gestionnaire<R: tauri::Runtime>()
-> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        compte_demarrer,
        compte_verifier,
        compte_inscrire,
        compte_etat,
        compte_valider,
        compte_deconnecter,
        compte_profil_lire,
        compte_profil_ecrire,
        compte_profil_resoudre,
        compte_appareils,
        compte_pseudo_disponible,
        compte_revoquer_appareil,
        compte_moi,
        compte_renvoyer,
        compte_abandonner,
        compte_services,
    ]
}
