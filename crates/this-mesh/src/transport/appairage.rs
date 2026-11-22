//! Appairage par le réseau : mène deux appareils qui ne se connaissent pas
//! jusqu'à une [`Admission`], **sans rien écrire** avant les deux confirmations.
//!
//! # Déroulé (façon Bluetooth SSP « Numeric Comparison »)
//!
//! Sur une connexion QUIC négociée en [`ALPN_APPAIRAGE`], un seul flux
//! bidirectionnel, des messages cadrés en petit JSON (plafond [`PLAFOND`]) :
//!
//! ```text
//! I (client)                                  R (serveur)
//!   tire nI ; engage h = SHA256(D ‖ nI)  ──▶
//!                                        ◀──  tire nR ; nonce nR   (après l'engagement)
//!   revele nI                            ──▶  vérifie h, sinon abandon
//!   code = sas(moi, pair, nI ‖ nR)            code = sas(moi, pair, nI ‖ nR)
//!   confirme{lien} | refuse              ◀─▶  confirme{lien} | refuse
//! ```
//!
//! `D` est [`ENGAGEMENT_DOMAIN`]. L'engagement fige nI avant que R ne choisisse
//! nR, et R ne révèle rien qui dépende de nI : aucun des deux ne peut orienter le
//! code. Les deux clés du SAS sont **celles du canal** (la mienne, et celle du
//! certificat TLS du pair, dont la poignée de main a prouvé la détention) ; aucune
//! clé n'est jamais lue dans un message. Un homme du milieu tient deux canaux, donc
//! deux paires de clés différentes, donc (sauf 1 chance sur 10⁶) deux codes
//! différents : l'humain qui compare les codes le démasque.
//!
//! L'[`Admission`] n'est rendue que si la décision locale ET celle du pair sont
//! « oui », dans le délai. Le transport n'écrit jamais au registre : l'appelant
//! inscrit l'admission ([`Admission::inscrire_verifie`]).
//!
//! # Collision d'identifiant
//!
//! [`DeviceId::de_cle`] ne garde que 4 octets de la clé : une clé dont
//! l'identifiant est celui d'un appareil connu se fabrique en 2³² essais. Le
//! répondeur refuse donc, **avant tout nonce** (donc avant le code), une clé dont
//! l'identifiant dérivé est déjà porté par une autre clé du registre, active ou
//! révoquée (fermeture `CODE_COLLISION`), et le revérifie à la décision.
//! L'initiateur n'a pas de registre ([`appairer_vers`]) : chez lui, c'est
//! [`Admission::inscrire_verifie`] qui refuse l'écriture.
//!
//! # Le code sur le fil
//!
//! Chaque « oui » porte aussi le code SAS **de sa propre session** :
//! `{"t":"confirme","lien":…,"code":"123456"}`. À la réception, le code du pair doit
//! être égal au nôtre ([`SasAttendu::confirmer_pair_avec`]) ; sinon on refuse
//! (fermeture `CODE_SAS`), sans rien écrire. Un pair qui n'envoie pas de `code`
//! (version ancienne) est refusé de la même façon : sans code, rien ne se vérifie.
//!
//! Limite : ce contrôle attrape un pair dont le code diverge du canal réel, par
//! exemple un intrus qui relaie le fil sans le modifier. Un intermédiaire qui
//! réécrit le code de chaque côté pour qu'il corresponde à celui de son vis-à-vis
//! n'est pas détecté par le fil : seule la comparaison humaine des deux écrans le
//! démasque (voir le test `p10`, qui couvre le relais fidèle).
//!
//! # Le lien
//!
//! Chaque « oui » porte le [`Lien`] choisi de ce côté :
//! `{"t":"confirme","lien":"moi"|"autre"}`. Le lien final ne vaut [`Lien::Moi`]
//! que si les deux côtés ont dit `moi` ([`Lien::combiner`]), et il fixe le rôle de
//! l'admission (`Moi` → `Ownership`, `Autre` → `Shared`). Un `confirme` sans
//! champ `lien` (pair plus ancien) vaut `autre` ; un pair ancien qui reçoit le
//! champ `lien` l'ignore (variante unitaire d'une énumération étiquetée).

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use ed25519_dalek::VerifyingKey;
use rustls::crypto::CryptoProvider;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use this_vfs::layout::{AnchorKeyRole, AnchorKeyState};
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout_at};

use super::{ALPN_APPAIRAGE, CadrageError, Identite, TransportError, alpn_negocie, cadrage, tls};
use crate::envelope::{from_hex, to_hex};
use crate::invitation::Jetons;
use crate::{Admission, DeviceId, Lien, Peers, Rencontre, SasAttendu};

/// Préfixe de domaine de l'engagement : `SHA256(ENGAGEMENT_DOMAIN ‖ nI)`.
pub const ENGAGEMENT_DOMAIN: &[u8] = b"this-mesh/pair/commit/v1";

/// Délai global par défaut d'un appairage, de la connexion à la décision du pair.
pub const DELAI_APPAIRAGE: Duration = Duration::from_secs(120);

/// Nombre de demandes entrantes en attente de décision : au-delà, fermées.
pub const CAPACITE_DEMANDES: usize = 4;

/// Plafond d'un message d'appairage, vérifié avant allocation.
pub(super) const PLAFOND: usize = 1024;

/// Taille de chaque demi-nonce (nI, nR).
const TAILLE_NONCE: usize = 32;

/// Codes de fermeture QUIC de l'appairage (lisibles dans une trace réseau).
const CODE_APPAIRE: u32 = 0;
const CODE_REFUS: u32 = 10;
const CODE_ABANDON: u32 = 11;
const CODE_PROTOCOLE: u32 = 12;
const CODE_REVOQUEE: u32 = 13;
const CODE_FILE_PLEINE: u32 = 14;
/// La clé du pair donne un identifiant déjà porté par une autre clé du registre.
const CODE_COLLISION: u32 = 15;
/// Le jeton de l'invitation est inconnu, déjà consommé, révoqué, périmé — ou absent
/// alors que l'écran affiche un QR.
const CODE_JETON: u32 = 16;
/// L'appareil joint n'est pas celui dont le QR portait la clé.
const CODE_CLE: u32 = 17;
/// Le code SAS annoncé par le pair (ou son absence) n'est pas celui de cette session.
const CODE_SAS: u32 = 18;

/// Un message de l'appairage sur le fil : `{"t":"engage","h":…}`, etc.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "t", rename_all = "lowercase")]
pub(super) enum Echange {
    /// I → R : engagement sur nI (hex du SHA-256), et le jeton de l'invitation
    /// quand l'appelant en a un (`atelier://appairer`, donc un QR scanné).
    Engage {
        h: String,
        /// Absent (et non `null`) quand il n'y a pas d'invitation : la forme d'un
        /// appairage de proximité ne bouge pas, donc un pair d'une version voisine
        /// continue de se comprendre.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        j: Option<String>,
    },
    /// R → I : nR en hex, envoyé seulement après l'engagement.
    Nonce { n: String },
    /// I → R : nI en hex, à comparer à l'engagement.
    Revele { n: String },
    /// Décision humaine : oui, avec le lien choisi de ce côté (absent = `autre`) et
    /// le code SAS de **cette** session. Le pair n'accepte la confirmation que si ce
    /// code est le sien ([`SasAttendu::confirmer_pair_avec`]). Absent (pair ancien) :
    /// vaut `""`, qui n'est jamais un code, donc refusé.
    Confirme {
        #[serde(default)]
        lien: Lien,
        #[serde(default)]
        code: String,
    },
    /// Décision humaine : non.
    Refuse,
}

/// L'engagement sur un demi-nonce : `SHA256(ENGAGEMENT_DOMAIN ‖ n)`.
pub(super) fn engagement(n: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(ENGAGEMENT_DOMAIN);
    h.update(n);
    h.finalize().into()
}

/// Un appairage dont le code est affiché, en attente de la décision locale.
///
/// Lâché sans [`AppairageEnCours::decider`], il ferme sa connexion : le pair voit
/// un abandon et rien n'est écrit d'aucun côté.
///
/// Le rôle passé à [`appairer_vers`] ou à `ecouter_avec_appairage` est conservé
/// ici mais n'est plus qu'**indicatif** : le rôle de l'admission découle du
/// [`Lien`] final (voir [`AppairageEnCours::decider_avec_lien`]).
pub struct AppairageEnCours {
    sas: SasAttendu,
    pair_id: DeviceId,
    pair_cle: VerifyingKey,
    role: AnchorKeyRole,
    connexion: quinn::Connection,
    send: quinn::SendStream,
    recv: quinn::RecvStream,
    echeance: Instant,
    /// Côté répondeur : le registre, pour revérifier la révocation à la décision.
    peers: Option<Peers>,
    /// Côté initiateur : l'endpoint client doit vivre avec la connexion.
    _endpoint: Option<quinn::Endpoint>,
    termine: bool,
}

impl std::fmt::Debug for AppairageEnCours {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppairageEnCours")
            .field("code", &self.sas.code())
            .field("pair", &self.pair_id)
            .field("role", &self.role)
            .finish_non_exhaustive()
    }
}

impl AppairageEnCours {
    /// Le code court à comparer avec celui qu'affiche le pair.
    pub fn code(&self) -> &str {
        self.sas.code()
    }

    /// L'identifiant du pair : celui que le registre lui connaît déjà (ré-appairage
    /// côté répondeur), sinon dérivé de sa clé TLS ([`DeviceId::de_cle`]).
    pub fn pair(&self) -> &DeviceId {
        &self.pair_id
    }

    /// La clé publique du pair, extraite de son certificat TLS (jamais d'un message).
    pub fn cle_pair(&self) -> VerifyingKey {
        self.pair_cle
    }

    /// Le rôle passé à l'ouverture de l'appairage. **Indicatif** : le rôle de
    /// l'admission découle du lien final.
    pub fn role_indicatif(&self) -> AnchorKeyRole {
        self.role
    }

    /// Envoie la décision locale, attend celle du pair. `Ok(Admission)` seulement
    /// si les deux disent oui avant l'échéance ; un refus (local ou du pair), un
    /// abandon ou le délai dépassé rendent une erreur, et rien n'est écrit.
    ///
    /// `code_saisi` est le code que la personne a **lu sur l'autre appareil et saisi
    /// ici**. Un « oui » n'est envoyé que si ce code égale le code SAS de cette
    /// session. Un code faux est refusé : le pair reçoit un refus, rien n'est écrit.
    /// Un refus (`accepte == false`) ignore `code_saisi`.
    ///
    /// Le lien final vaut [`Lien::Moi`] si et seulement si le pair a lui aussi
    /// envoyé `moi` ; sinon [`Lien::Autre`]. Le rôle de l'admission en découle et
    /// l'emporte sur le rôle (indicatif) passé à l'ouverture de l'appairage.
    pub async fn decider_avec_lien(
        mut self,
        accepte: bool,
        lien: Lien,
        code_saisi: &str,
    ) -> Result<Admission, TransportError> {
        // Le « oui » exige la saisie du bon code ; sinon c'est un refus, signalé comme tel.
        let saisie_fausse = accepte && code_saisi != self.sas.code();
        let accepte = accepte && !saisie_fausse;
        let echeance = self.echeance;
        let mot = if accepte {
            Echange::Confirme {
                lien,
                code: self.sas.code().to_owned(),
            }
        } else {
            Echange::Refuse
        };
        let envoi = ecrire(&mut self.send, &mot, echeance).await;
        let _ = self.send.finish();

        if !accepte {
            // On laisse partir le refus (attente bornée de l'acquittement) avant
            // de fermer : le pair lit « refuse » plutôt qu'une coupure.
            let borne = echeance.min(Instant::now() + Duration::from_secs(2));
            let _ = timeout_at(borne, self.send.stopped()).await;
            self.fermer(CODE_REFUS, b"refus");
            return Err(TransportError::Refuse(if saisie_fausse {
                "appairage : les codes ne concordent pas, le code saisi n'est pas celui de cet appareil : rien n'est écrit"
                    .into()
            } else {
                "appairage refusé localement".into()
            }));
        }
        if let Err(e) = envoi {
            self.fermer(CODE_ABANDON, b"abandon");
            return Err(abandon_du_pair(e));
        }

        let (lien_du_pair, code_du_pair) = match lire(&mut self.recv, echeance).await {
            Ok(Echange::Confirme { lien, code }) => (lien, code),
            Ok(Echange::Refuse) => {
                self.fermer(CODE_REFUS, b"refus");
                return Err(TransportError::Refuse(
                    "le pair a refusé l'appairage".into(),
                ));
            }
            Ok(autre) => {
                self.fermer(CODE_PROTOCOLE, b"protocole");
                return Err(TransportError::Connexion(format!(
                    "appairage : décision attendue, reçu {autre:?}"
                )));
            }
            Err(e) => {
                self.fermer(CODE_ABANDON, b"abandon");
                return Err(abandon_du_pair(e));
            }
        };

        // Notre confirmation doit être reçue avant la fermeture : attente bornée
        // de son acquittement (le pair a peut-être déjà fermé, c'est sans effet).
        let _ = timeout_at(echeance, self.send.stopped()).await;

        // Le code du pair doit être celui de NOTRE session. Un code différent (un
        // intrus qui a substitué sa clé sur son canal) ou absent (pair ancien) ne
        // confirme rien : refus sur le fil, avant toute écriture.
        if !self.sas.confirmer_pair_avec(&code_du_pair) {
            self.fermer(CODE_SAS, b"codes");
            return Err(TransportError::Refuse(
                "appairage : les codes ne concordent pas, rien n'est écrit".into(),
            ));
        }

        // Côté répondeur : une révocation survenue pendant l'appairage l'emporte.
        if let Some(peers) = &self.peers
            && let Some(id) = peers.id_de_cle(&self.pair_cle)
            && peers.state(&id) == Some(AnchorKeyState::Revoked)
        {
            self.fermer(CODE_REVOQUEE, b"cle revoquee");
            return Err(TransportError::Refuse(format!("clé révoquée : {id}")));
        }
        // Côté répondeur : une autre clé inscrite sous cet identifiant pendant
        // l'appairage l'emporte aussi (l'inscription serait refusée).
        if let Some(peers) = &self.peers
            && let Err(e) = peers.verifier_libre(&self.pair_id, &self.pair_cle)
        {
            self.fermer(CODE_COLLISION, b"collision");
            return Err(TransportError::Refuse(format!("appairage : {e}")));
        }

        self.sas.confirmer_local();
        // Le lien final (et donc le rôle) l'emporte sur le rôle indicatif.
        let admission = self
            .sas
            .appairer()
            .ok_or_else(|| TransportError::Refuse("appairage incomplet".into()))?
            .avec_lien(lien.combiner(lien_du_pair));
        self.fermer(CODE_APPAIRE, b"appaire");
        Ok(admission)
    }

    fn fermer(&mut self, code: u32, raison: &[u8]) {
        self.termine = true;
        self.connexion.close(quinn::VarInt::from_u32(code), raison);
    }
}

impl Drop for AppairageEnCours {
    fn drop(&mut self) {
        // Lâché sans décision : le pair voit un abandon, rien n'est écrit.
        if !self.termine {
            self.connexion
                .close(quinn::VarInt::from_u32(CODE_ABANDON), b"abandon");
        }
    }
}

/// Côté initiateur : se connecte à `adresse` en ALPN d'appairage, mène
/// l'engagement-révélation et rend l'appairage dont le code est affiché.
///
/// `role` est **indicatif** (gardé pour la compatibilité, lisible par
/// [`AppairageEnCours::role_indicatif`]) : le rôle porté par l'[`Admission`]
/// découle du [`Lien`] choisi des deux côtés. `delai` borne tout l'appairage,
/// décision du pair comprise.
pub async fn appairer_vers(
    adresse: SocketAddr,
    identite: &Identite,
    role: AnchorKeyRole,
    delai: Duration,
) -> Result<AppairageEnCours, TransportError> {
    appairer_vers_avec(adresse, identite, role, delai, Attente::default()).await
}

/// Ce que l'invitation d'un QR ajoute à un appairage : la clé attendue, et le jeton.
///
/// La clé est celle que l'écran d'en face a montrée. Elle est **épinglée** : si la
/// poignée de main en présente une autre, on refuse avant tout code, parce qu'un
/// intermédiaire tient deux canaux — donc présente sa propre clé des deux côtés.
#[derive(Clone, Copy, Debug, Default)]
pub struct Attente<'a> {
    /// La clé publique annoncée par le QR. `None` : appairage de proximité, sans QR.
    pub cle: Option<&'a VerifyingKey>,
    /// Le jeton à usage unique annoncé par le QR.
    pub jeton: Option<&'a str>,
}

/// Comme [`appairer_vers`], avec la clé attendue et le jeton d'une invitation.
pub async fn appairer_vers_avec(
    adresse: SocketAddr,
    identite: &Identite,
    role: AnchorKeyRole,
    delai: Duration,
    attente: Attente<'_>,
) -> Result<AppairageEnCours, TransportError> {
    let echeance = Instant::now() + delai;
    let locale: SocketAddr = if adresse.is_ipv6() {
        "[::]:0".parse().expect("adresse valide")
    } else {
        "0.0.0.0:0".parse().expect("adresse valide")
    };
    let mut endpoint =
        quinn::Endpoint::client(locale).map_err(|e| TransportError::Connexion(e.to_string()))?;
    endpoint.set_default_client_config(tls::quic_client(tls::config_client_appairage(identite)?)?);

    let connexion = timeout_at(echeance, async {
        endpoint
            .connect(adresse, "this-mesh.local")
            .map_err(|e| TransportError::Connexion(e.to_string()))?
            .await
            .map_err(|e| TransportError::Connexion(e.to_string()))
    })
    .await
    .map_err(|_| delai_depasse())??;

    // Défense en profondeur : rustls l'impose déjà (seul ALPN offert).
    if alpn_negocie(&connexion).as_deref() != Some(ALPN_APPAIRAGE) {
        connexion.close(quinn::VarInt::from_u32(CODE_PROTOCOLE), b"alpn");
        return Err(TransportError::Connexion(
            "appairage : ALPN d'appairage non négocié".into(),
        ));
    }

    let moi = cle_locale(identite)?;
    let pair_cle = cle_verifiante(&connexion)?;
    // La clé épinglée se vérifie AVANT le moindre nonce : un homme du milieu tient
    // deux canaux, donc présente sa clé aux deux bouts. Comparer plus tard laisserait
    // un code s'afficher, et c'est l'humain qui devrait le voir — ici, la machine le dit.
    if let Some(attendue) = attente.cle
        && attendue != &pair_cle
    {
        connexion.close(quinn::VarInt::from_u32(CODE_CLE), b"cle-inattendue");
        return Err(TransportError::Refuse(
            "appairage : l'appareil joint ne présente pas la clé du QR — \
             un intermédiaire s'est peut-être glissé entre les deux"
                .into(),
        ));
    }
    if pair_cle == moi {
        connexion.close(quinn::VarInt::from_u32(CODE_PROTOCOLE), b"soi-meme");
        return Err(TransportError::Refuse("appairage avec soi-même".into()));
    }

    let (mut send, mut recv) = timeout_at(echeance, connexion.open_bi())
        .await
        .map_err(|_| delai_depasse())?
        .map_err(|e| TransportError::Connexion(e.to_string()))?;

    // 1. Engagement sur nI.
    let n_i = tls::aleatoire_32(&identite.provider())?;
    let h = to_hex(&engagement(&n_i));
    ecrire(
        &mut send,
        &Echange::Engage {
            h,
            j: attente.jeton.map(str::to_owned),
        },
        echeance,
    )
    .await?;

    // 2. nR, choisi par R sans connaître nI.
    let n_r = match lire(&mut recv, echeance).await? {
        Echange::Nonce { n } => nonce_de_hex(&n)?,
        autre => {
            connexion.close(quinn::VarInt::from_u32(CODE_PROTOCOLE), b"protocole");
            return Err(TransportError::Connexion(format!(
                "appairage : nonce attendu, reçu {autre:?}"
            )));
        }
    };

    // 3. Révélation de nI.
    ecrire(&mut send, &Echange::Revele { n: to_hex(&n_i) }, echeance).await?;

    let pair_id = DeviceId::de_cle(&pair_cle);
    Ok(en_cours(
        moi,
        pair_id,
        pair_cle,
        nonce_sas(&n_i, &n_r),
        role,
        Canal {
            connexion,
            send,
            recv,
        },
        echeance,
        None,
        Some(endpoint),
    ))
}

/// Ce que le serveur sait pour répondre aux demandes d'appairage.
pub(super) struct RepondeurAppairage {
    moi: VerifyingKey,
    provider: Arc<CryptoProvider>,
    peers: Peers,
    role: AnchorKeyRole,
    delai: Duration,
    tx: mpsc::Sender<AppairageEnCours>,
    /// Les jetons des invitations affichées. `None` : aucun QR n'est montré, donc
    /// l'appairage de proximité (SAS seul) reste ouvert. `Some` avec au moins un
    /// jeton vivant : l'écran montre un QR, et seule une invitation vue peut entrer.
    jetons: Option<Arc<Jetons>>,
}

impl RepondeurAppairage {
    pub(super) fn nouveau(
        identite: &Identite,
        peers: Peers,
        role: AnchorKeyRole,
        delai: Duration,
        tx: mpsc::Sender<AppairageEnCours>,
        jetons: Option<Arc<Jetons>>,
    ) -> Result<Self, TransportError> {
        Ok(Self {
            moi: cle_locale(identite)?,
            provider: identite.provider(),
            peers,
            role,
            delai,
            tx,
            jetons,
        })
    }
}

/// Côté répondeur : mène une connexion d'appairage déjà négociée jusqu'au code,
/// puis la remonte à l'appelant. Ne touche ni la porte ni le flux des messages.
pub(super) async fn repondre(
    connexion: quinn::Connection,
    r: &RepondeurAppairage,
) -> Result<(), TransportError> {
    let echeance = Instant::now() + r.delai;

    let pair_cle = cle_verifiante(&connexion)?;
    if pair_cle == r.moi {
        connexion.close(quinn::VarInt::from_u32(CODE_PROTOCOLE), b"soi-meme");
        return Err(TransportError::Refuse("appairage avec soi-même".into()));
    }
    // Clé révoquée : refusée d'office, jamais remontée. Clé active : ré-appairage
    // sous le même identifiant (l'inscription mettra à jour le rôle).
    let pair_id = match r.peers.id_de_cle(&pair_cle) {
        Some(id) if r.peers.state(&id) != Some(AnchorKeyState::Active) => {
            connexion.close(quinn::VarInt::from_u32(CODE_REVOQUEE), b"cle revoquee");
            return Err(TransportError::Refuse(format!("clé révoquée : {id}")));
        }
        Some(id) => id,
        None => DeviceId::de_cle(&pair_cle),
    };
    // Collision : l'identifiant dérivé de cette clé est déjà porté par une AUTRE
    // clé (active ou révoquée). Jamais légitime (une clé connue a été trouvée
    // ci-dessus par `id_de_cle`) : refusé avant tout nonce, donc avant le code.
    if let Err(e) = r.peers.verifier_libre(&pair_id, &pair_cle) {
        connexion.close(quinn::VarInt::from_u32(CODE_COLLISION), b"collision");
        return Err(TransportError::Refuse(format!("appairage : {e}")));
    }

    let (mut send, mut recv) = match timeout_at(echeance, connexion.accept_bi()).await {
        Ok(Ok(flux)) => flux,
        Ok(Err(e)) => return Err(TransportError::Connexion(e.to_string())),
        Err(_) => {
            connexion.close(quinn::VarInt::from_u32(CODE_ABANDON), b"delai");
            return Err(delai_depasse());
        }
    };

    let resultat = async {
        // 1. Engagement de I, avant tout nonce de notre part.
        let h = match lire(&mut recv, echeance).await? {
            Echange::Engage { h, j } => {
                // Le jeton est le droit d'entrer que l'écran a donné. Il se vérifie
                // ici, avant que le moindre nonce ne sorte : un jeton rejoué, périmé
                // ou révoqué n'apprend rien de nous, pas même le début d'un code.
                if let Some(jetons) = r.jetons.as_ref() {
                    let maintenant = chrono::Utc::now();
                    match j.as_deref() {
                        Some(jeton) => {
                            if let Err(refus) = jetons.consommer(jeton, maintenant) {
                                connexion.close(quinn::VarInt::from_u32(CODE_JETON), b"jeton");
                                return Err(TransportError::Refuse(format!("appairage : {refus}")));
                            }
                        }
                        // Pas de jeton alors qu'un QR est affiché : c'est exactement
                        // l'appairage « à l'aveugle » que le QR existe pour empêcher.
                        None if jetons.vivants(maintenant) > 0 => {
                            connexion.close(quinn::VarInt::from_u32(CODE_JETON), b"jeton");
                            return Err(TransportError::Refuse(
                                "appairage : un QR est affiché, le jeton de l'invitation \
                                 est requis"
                                    .into(),
                            ));
                        }
                        None => {}
                    }
                }
                nonce_de_hex(&h)?
            }
            autre => {
                return Err(TransportError::Connexion(format!(
                    "appairage : engagement attendu, reçu {autre:?}"
                )));
            }
        };
        // 2. Notre nonce.
        let n_r = tls::aleatoire_32(&r.provider)?;
        ecrire(&mut send, &Echange::Nonce { n: to_hex(&n_r) }, echeance).await?;
        // 3. Révélation : doit correspondre à l'engagement.
        let n_i = match lire(&mut recv, echeance).await? {
            Echange::Revele { n } => nonce_de_hex(&n)?,
            autre => {
                return Err(TransportError::Connexion(format!(
                    "appairage : révélation attendue, reçu {autre:?}"
                )));
            }
        };
        if engagement(&n_i) != h {
            return Err(TransportError::Refuse(
                "appairage : la révélation ne correspond pas à l'engagement".into(),
            ));
        }
        Ok((n_i, n_r))
    }
    .await;

    let (n_i, n_r) = match resultat {
        Ok(n) => n,
        Err(e) => {
            connexion.close(quinn::VarInt::from_u32(CODE_PROTOCOLE), b"abandon");
            return Err(e);
        }
    };

    let demande = en_cours(
        r.moi,
        pair_id,
        pair_cle,
        nonce_sas(&n_i, &n_r),
        r.role,
        Canal {
            connexion,
            send,
            recv,
        },
        echeance,
        Some(r.peers.clone()),
        None,
    );
    // File bornée : une demande qui ne tient pas est fermée (par son `Drop`).
    match r.tx.try_send(demande) {
        Ok(()) => Ok(()),
        Err(e) => {
            let mut demande = e.into_inner();
            demande.fermer(CODE_FILE_PLEINE, b"file pleine");
            Err(TransportError::Refuse(
                "appairage : trop de demandes en attente".into(),
            ))
        }
    }
}

/// La connexion d'appairage et son flux unique.
struct Canal {
    connexion: quinn::Connection,
    send: quinn::SendStream,
    recv: quinn::RecvStream,
}

#[allow(clippy::too_many_arguments)]
fn en_cours(
    moi: VerifyingKey,
    pair_id: DeviceId,
    pair_cle: VerifyingKey,
    nonce: Vec<u8>,
    role: AnchorKeyRole,
    canal: Canal,
    echeance: Instant,
    peers: Option<Peers>,
    endpoint: Option<quinn::Endpoint>,
) -> AppairageEnCours {
    // Les fonctions pures de l'appairage dérivent le code : même calcul des deux côtés.
    let sas = Rencontre::nouvelle(moi, pair_id.clone(), pair_cle, nonce).afficher();
    AppairageEnCours {
        sas,
        pair_id,
        pair_cle,
        role,
        connexion: canal.connexion,
        send: canal.send,
        recv: canal.recv,
        echeance,
        peers,
        _endpoint: endpoint,
        termine: false,
    }
}

/// Le nonce du SAS : `nI ‖ nR`, dans cet ordre des deux côtés.
fn nonce_sas(n_i: &[u8; TAILLE_NONCE], n_r: &[u8; TAILLE_NONCE]) -> Vec<u8> {
    let mut nonce = Vec::with_capacity(2 * TAILLE_NONCE);
    nonce.extend_from_slice(n_i);
    nonce.extend_from_slice(n_r);
    nonce
}

fn cle_locale(identite: &Identite) -> Result<VerifyingKey, TransportError> {
    VerifyingKey::from_bytes(&identite.cle_publique())
        .map_err(|e| TransportError::Identite(e.to_string()))
}

fn cle_verifiante(connexion: &quinn::Connection) -> Result<VerifyingKey, TransportError> {
    let cle = super::cle_du_pair(connexion)?;
    VerifyingKey::from_bytes(&cle).map_err(|e| TransportError::Identite(e.to_string()))
}

fn nonce_de_hex(s: &str) -> Result<[u8; TAILLE_NONCE], TransportError> {
    from_hex(s)
        .and_then(|v| <[u8; TAILLE_NONCE]>::try_from(v.as_slice()).ok())
        .ok_or_else(|| TransportError::Connexion("appairage : valeur hexadécimale invalide".into()))
}

fn delai_depasse() -> TransportError {
    TransportError::Refuse("appairage : délai dépassé".into())
}

/// Une coupure pendant l'attente de la décision du pair est un abandon.
fn abandon_du_pair(e: TransportError) -> TransportError {
    match e {
        TransportError::Cadrage(CadrageError::Io(io)) => {
            TransportError::Refuse(format!("appairage abandonné par le pair : {io}"))
        }
        autre => autre,
    }
}

pub(super) async fn ecrire(
    send: &mut quinn::SendStream,
    m: &Echange,
    echeance: Instant,
) -> Result<(), TransportError> {
    let octets = serde_json::to_vec(m).expect("message d'appairage sérialisable");
    timeout_at(echeance, cadrage::ecrire(send, &octets))
        .await
        .map_err(|_| delai_depasse())?
        .map_err(|e| TransportError::Cadrage(CadrageError::Io(e)))
}

pub(super) async fn lire(
    recv: &mut quinn::RecvStream,
    echeance: Instant,
) -> Result<Echange, TransportError> {
    let octets = timeout_at(echeance, cadrage::lire(recv, PLAFOND))
        .await
        .map_err(|_| delai_depasse())??;
    serde_json::from_slice(&octets)
        .map_err(|e| TransportError::Connexion(format!("appairage : message illisible : {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::{Epingle, ecouter, ecouter_avec_appairage, envoyer};
    use crate::{Limits, Message, MessageType, Raison, Verdict};
    use chrono::Utc;
    use ed25519_dalek::SigningKey;
    use serde_json::json;
    use tokio::io::AsyncWriteExt;
    use uuid::Uuid;

    const DELAI: Duration = Duration::from_secs(5);
    /// Attente « rien n'arrive » : assez longue pour qu'une demande eût remonté.
    const SILENCE: Duration = Duration::from_millis(600);

    fn cle(n: u8) -> SigningKey {
        SigningKey::from_bytes(&[n; 32])
    }
    fn vk(n: u8) -> VerifyingKey {
        cle(n).verifying_key()
    }
    fn id(n: u8) -> DeviceId {
        DeviceId::de_cle(&vk(n))
    }
    /// Identité dont l'identifiant est dérivé de la clé, comme dans l'application.
    fn identite(n: u8) -> Identite {
        Identite::de_cle(&cle(n), &id(n)).unwrap()
    }
    fn local() -> SocketAddr {
        "127.0.0.1:0".parse().unwrap()
    }
    fn message(n: u8, a: u8, numero: u128) -> Message {
        Message::signed(
            &cle(n),
            Uuid::from_u128(numero),
            id(n),
            id(a),
            MessageType::EspaceOp,
            1,
            json!({"liste":"courses","op":"add"}),
        )
        .unwrap()
    }

    /// R (clé [1]) écoute avec l'appairage, registre `peers`.
    async fn repondeur(
        peers: Peers,
        delai: Duration,
    ) -> (super::super::Flux, mpsc::Receiver<AppairageEnCours>) {
        ecouter_avec_appairage(
            local(),
            &identite(1),
            peers,
            Limits::default(),
            AnchorKeyRole::Shared,
            delai,
        )
        .await
        .unwrap()
    }

    /// I (clé [2]) lance l'appairage ; rend les deux côtés, codes affichés.
    async fn deux_cotes(
        adresse: SocketAddr,
        rx: &mut mpsc::Receiver<AppairageEnCours>,
        delai: Duration,
    ) -> (AppairageEnCours, AppairageEnCours) {
        let i = appairer_vers(adresse, &identite(2), AnchorKeyRole::Shared, delai)
            .await
            .expect("appairage lancé");
        let r = tokio::time::timeout(DELAI, rx.recv())
            .await
            .expect("aucune demande remontée")
            .expect("récepteur fermé");
        (i, r)
    }

    async fn aucune_demande(rx: &mut mpsc::Receiver<AppairageEnCours>) -> bool {
        tokio::time::timeout(SILENCE, rx.recv()).await.is_err()
    }

    // (1) Les deux disent oui : même code, chacun admet la clé de L'AUTRE, et
    // après inscription un envoi normal (`this-mesh/1`) de I vers R est admis.
    #[tokio::test]
    async fn p1_les_deux_disent_oui_puis_l_envoi_normal_est_admis() {
        let peers = Peers::new();
        let (mut flux, mut rx) = repondeur(peers.clone(), DELAI).await;
        let adresse = flux.local_addr();
        let (i, r) = deux_cotes(adresse, &mut rx, DELAI).await;

        assert_eq!(i.code(), r.code(), "les deux côtés affichent le même code");
        assert_eq!(i.code().len(), 6);
        assert_eq!(i.cle_pair(), vk(1));
        assert_eq!(r.cle_pair(), vk(2));
        assert_eq!(i.pair(), &id(1));
        assert_eq!(r.pair(), &id(2));
        assert!(peers.is_empty(), "rien d'écrit avant les décisions");

        let (ci, cr) = (i.code().to_owned(), r.code().to_owned());
        let (ai, ar) = tokio::join!(
            i.decider_avec_lien(true, Lien::Autre, &cr),
            r.decider_avec_lien(true, Lien::Autre, &ci)
        );
        let (ai, ar) = (ai.unwrap(), ar.unwrap());
        assert_eq!(ai.key, vk(1));
        assert_eq!(ai.id, id(1));
        assert_eq!(ar.key, vk(2));
        assert_eq!(ar.id, id(2));
        assert!(peers.is_empty(), "le transport n'écrit pas au registre");

        ar.inscrire(&peers);
        let m = message(2, 1, 100);
        let verdict = envoyer(adresse, &identite(2), &Epingle::cle(&ai.key), &m).await;
        assert_eq!(verdict.unwrap(), Verdict::Admis(m.clone()));
        let (de, recu) = tokio::time::timeout(DELAI, flux.prochain())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(de, id(2));
        assert_eq!(recu, Verdict::Admis(m));
    }

    async fn refus(i_accepte: bool, r_accepte: bool) {
        let peers = Peers::new();
        let (mut flux, mut rx) = repondeur(peers.clone(), DELAI).await;
        let adresse = flux.local_addr();
        let (i, r) = deux_cotes(adresse, &mut rx, DELAI).await;

        let (ci, cr) = (i.code().to_owned(), r.code().to_owned());
        let (ai, ar) = tokio::join!(
            i.decider_avec_lien(i_accepte, Lien::Autre, &cr),
            r.decider_avec_lien(r_accepte, Lien::Autre, &ci)
        );
        assert!(matches!(ai, Err(TransportError::Refuse(_))), "I : {ai:?}");
        assert!(matches!(ar, Err(TransportError::Refuse(_))), "R : {ar:?}");
        assert!(peers.is_empty());

        let m = message(2, 1, 200);
        let resultat = envoyer(adresse, &identite(2), &Epingle::cle(&vk(1)), &m).await;
        assert!(matches!(resultat, Err(TransportError::Refuse(_))));
        let (_, recu) = tokio::time::timeout(DELAI, flux.prochain())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            recu,
            Verdict::Refuse(Raison::CleInconnue(id(2).to_string()))
        );
    }

    // (2) R refuse : erreur des deux côtés, l'envoi reste `CleInconnue`.
    #[tokio::test]
    async fn p2_r_refuse_aucune_admission() {
        refus(true, false).await;
    }

    // (3) I refuse : symétrique.
    #[tokio::test]
    async fn p3_i_refuse_aucune_admission() {
        refus(false, true).await;
    }

    // (4) Un client qui triche (révèle autre chose que ce qu'il a engagé) : R
    // ferme la connexion et ne remonte aucune demande.
    #[tokio::test]
    async fn p4_revelation_ne_correspondant_pas_a_l_engagement_fait_abandonner_r() {
        let (flux, mut rx) = repondeur(Peers::new(), DELAI).await;
        let echeance = Instant::now() + DELAI;

        let mut endpoint = quinn::Endpoint::client("0.0.0.0:0".parse().unwrap()).unwrap();
        endpoint.set_default_client_config(
            tls::quic_client(tls::config_client_appairage(&identite(2)).unwrap()).unwrap(),
        );
        let connexion = endpoint
            .connect(flux.local_addr(), "this-mesh.local")
            .unwrap()
            .await
            .unwrap();
        let (mut send, mut recv) = connexion.open_bi().await.unwrap();
        let engage = [7u8; 32];
        let revele = [8u8; 32];
        ecrire(
            &mut send,
            &Echange::Engage {
                h: to_hex(&engagement(&engage)),
                j: None,
            },
            echeance,
        )
        .await
        .unwrap();
        assert!(matches!(
            lire(&mut recv, echeance).await.unwrap(),
            Echange::Nonce { .. }
        ));
        ecrire(&mut send, &Echange::Revele { n: to_hex(&revele) }, echeance)
            .await
            .unwrap();

        // R abandonne : la connexion est fermée avec le code de protocole.
        let raison = tokio::time::timeout(DELAI, connexion.closed())
            .await
            .expect("R aurait dû fermer");
        match raison {
            quinn::ConnectionError::ApplicationClosed(c) => {
                assert_eq!(c.error_code, quinn::VarInt::from_u32(CODE_PROTOCOLE))
            }
            autre => panic!("fermeture inattendue : {autre:?}"),
        }
        assert!(lire(&mut recv, echeance).await.is_err());
        assert!(aucune_demande(&mut rx).await);
    }

    // (5) Délai dépassé : un côté ne décide jamais, l'autre échoue en temps borné.
    //
    // L'amorce (connexion, engagement, nonces) se fait avec `DELAI` : la charge
    // de la machine ne peut pas la faire échouer. Puis on ramène l'échéance du
    // côté testé à `court` à partir de maintenant : c'est elle, et elle seule,
    // qui doit faire échouer la décision, avec l'erreur « délai dépassé », pas
    // avant `court` et bien avant que l'autre côté (échéance `DELAI`) ne lâche.
    #[tokio::test]
    async fn p5_delai_depasse_l_autre_cote_echoue_en_temps_borne() {
        let court = Duration::from_millis(300);
        let (flux, mut rx) = repondeur(Peers::new(), DELAI).await;
        let attendu = delai_depasse().to_string();

        // R ne décide jamais : I échoue.
        let (mut i, r) = deux_cotes(flux.local_addr(), &mut rx, DELAI).await;
        let debut = std::time::Instant::now();
        i.echeance = Instant::now() + court;
        let cr = r.code().to_owned();
        let ai = tokio::time::timeout(DELAI, i.decider_avec_lien(true, Lien::Autre, &cr))
            .await
            .expect("I aurait dû échouer avant 5 s");
        let ecoule = debut.elapsed();
        assert_eq!(ai.unwrap_err().to_string(), attendu);
        assert!(ecoule >= court, "{ecoule:?}");
        assert!(ecoule < Duration::from_secs(2), "{ecoule:?}");
        drop(r);

        // I ne décide jamais : R échoue.
        let (i, mut r) = deux_cotes(flux.local_addr(), &mut rx, DELAI).await;
        let debut = std::time::Instant::now();
        r.echeance = Instant::now() + court;
        let ci = i.code().to_owned();
        let ar = tokio::time::timeout(DELAI, r.decider_avec_lien(true, Lien::Autre, &ci))
            .await
            .expect("R aurait dû échouer avant 5 s");
        let ecoule = debut.elapsed();
        assert_eq!(ar.unwrap_err().to_string(), attendu);
        assert!(ecoule >= court, "{ecoule:?}");
        assert!(ecoule < Duration::from_secs(2), "{ecoule:?}");
        drop(i);
    }

    // (6) Une clé révoquée qui demande l'appairage : aucune demande remontée.
    #[tokio::test]
    async fn p6_cle_revoquee_ne_remonte_aucune_demande() {
        let peers = Peers::new();
        peers.admit(&id(2), vk(2), AnchorKeyRole::Shared, Utc::now());
        assert!(peers.revoke(&id(2)));
        let (flux, mut rx) = repondeur(peers.clone(), DELAI).await;

        let resultat = appairer_vers(
            flux.local_addr(),
            &identite(2),
            AnchorKeyRole::Shared,
            DELAI,
        )
        .await;
        assert!(resultat.is_err(), "{resultat:?}");
        assert!(aucune_demande(&mut rx).await);
        assert_eq!(peers.state(&id(2)), Some(AnchorKeyState::Revoked));
    }

    // (6 bis) Collision d'identifiant : la clé de I donne un identifiant déjà
    // porté par une AUTRE clé du registre de R (fabriquée ici en posant la clé 9
    // sous l'identifiant dérivé de la clé 2). R refuse avant tout nonce, donc
    // avant le code : I n'obtient pas d'appairage, aucune demande ne remonte, et
    // la fiche d'origine est intacte.
    #[tokio::test]
    async fn p6_bis_collision_d_identifiant_refusee_avant_le_code() {
        let peers = Peers::new();
        peers
            .try_admit(&id(2), vk(9), AnchorKeyRole::Ownership, Utc::now())
            .unwrap();
        let (flux, mut rx) = repondeur(peers.clone(), DELAI).await;

        let resultat = appairer_vers(
            flux.local_addr(),
            &identite(2),
            AnchorKeyRole::Shared,
            DELAI,
        )
        .await;
        assert!(
            resultat.is_err(),
            "aucun code ne doit s'afficher : {resultat:?}"
        );
        assert!(aucune_demande(&mut rx).await);
        assert_eq!(peers.len(), 1);
        assert_eq!(peers.id_de_cle(&vk(9)), Some(id(2)));
        assert_eq!(peers.id_de_cle(&vk(2)), None);
        assert_eq!(peers.role(&id(2)), Some(AnchorKeyRole::Ownership));

        // Même refus si la fiche d'origine est révoquée.
        assert!(peers.revoke(&id(2)));
        let resultat = appairer_vers(
            flux.local_addr(),
            &identite(2),
            AnchorKeyRole::Shared,
            DELAI,
        )
        .await;
        assert!(resultat.is_err(), "{resultat:?}");
        assert!(aucune_demande(&mut rx).await);
        assert_eq!(peers.id_de_cle(&vk(9)), Some(id(2)));
    }

    /// Un intrus (clé [3]) se place entre I et R : il tient deux canaux, présente sa
    /// clé à chaque bout, et relaie le fil **à l'identique** (aucun octet modifié).
    /// Rend l'adresse où I doit se connecter à la place de R.
    async fn intrus_relais(vers: SocketAddr) -> SocketAddr {
        let intrus = identite(3);
        let serveur = quinn::Endpoint::server(
            tls::quic_server(tls::config_serveur(&intrus, true).unwrap()).unwrap(),
            local(),
        )
        .unwrap();
        let adresse = serveur.local_addr().unwrap();
        tokio::spawn(async move {
            let Some(entrant) = serveur.accept().await else {
                return;
            };
            let Ok(cote_i) = entrant.await else { return };
            let mut client = quinn::Endpoint::client(local()).unwrap();
            client.set_default_client_config(
                tls::quic_client(tls::config_client_appairage(&intrus).unwrap()).unwrap(),
            );
            let Ok(cote_r) = client.connect(vers, "this-mesh.local").unwrap().await else {
                return;
            };
            let (Ok((mut si, mut ri)), Ok((mut sr, mut rr))) =
                (cote_i.accept_bi().await, cote_r.open_bi().await)
            else {
                return;
            };
            tokio::join!(
                async {
                    let _ = tokio::io::copy(&mut ri, &mut sr).await;
                    let _ = sr.shutdown().await;
                },
                async {
                    let _ = tokio::io::copy(&mut rr, &mut si).await;
                    let _ = si.shutdown().await;
                },
            );
            // Ne lâcher les connexions qu'une fois les deux bouts fermés : sinon la
            // fermeture de l'un coupe les octets encore en vol de l'autre.
            tokio::join!(cote_i.closed(), cote_r.closed());
        });
        adresse
    }

    // (10) Un intrus qui substitue sa clé, relais fidèle : chaque bout dérive le code
    // de SON canal, donc deux codes différents. L'humain a dit « oui » des deux côtés
    // (sans comparer) : le fil doit refuser des deux côtés, rien n'est écrit.
    #[tokio::test]
    async fn p10_codes_divergents_par_un_intrus_refuses_des_deux_cotes_sur_le_fil() {
        let peers = Peers::new();
        let (flux, mut rx) = repondeur(peers.clone(), DELAI).await;
        let relais = intrus_relais(flux.local_addr()).await;
        let i = appairer_vers(relais, &identite(2), AnchorKeyRole::Shared, DELAI)
            .await
            .expect("appairage lancé via le relais");
        let r = tokio::time::timeout(DELAI, rx.recv())
            .await
            .expect("aucune demande remontée")
            .expect("récepteur fermé");
        // Non vacant : le relais a bien produit deux codes différents.
        assert_ne!(i.code(), r.code(), "le relais aurait dû diverger les codes");
        // Chacun saisit le code affiché par l'autre : ils ne concordent pas.
        let (ci, cr) = (i.code().to_owned(), r.code().to_owned());
        let (ai, ar) = tokio::join!(
            i.decider_avec_lien(true, Lien::Autre, &cr),
            r.decider_avec_lien(true, Lien::Autre, &ci)
        );
        assert!(ai.is_err(), "I a admis un code divergent : {ai:?}");
        let erreur_r = ar.expect_err("R a admis un code divergent");
        assert!(
            matches!(erreur_r, TransportError::Refuse(_))
                && erreur_r.to_string().contains("codes ne concordent pas"),
            "R doit refuser pour codes divergents : {erreur_r}"
        );
        assert!(peers.is_empty(), "rien ne doit être écrit au registre");
    }

    /// Un code saisi qui ne vaut pas celui de la session : même avec un humain qui
    /// a dit « oui », le noyau refuse ce côté, prévient le pair, et rien n'est écrit.
    /// `qui_se_trompe` : `true` si I saisit mal, `false` si c'est R.
    async fn saisie_fausse_est_refusee(qui_se_trompe: bool) {
        let peers = Peers::new();
        let (flux, mut rx) = repondeur(peers.clone(), DELAI).await;
        let (i, r) = deux_cotes(flux.local_addr(), &mut rx, DELAI).await;
        let (ci, cr) = (i.code().to_owned(), r.code().to_owned());
        // Le code affiché de l'autre, avec un chiffre changé : ce n'est pas le bon.
        let mut faux = cr.clone();
        let premier = faux.remove(0);
        faux.insert(0, if premier == '0' { '1' } else { '0' });
        assert_ne!(faux, cr);
        let (saisi_i, saisi_r) = if qui_se_trompe {
            (faux.as_str(), ci.as_str())
        } else {
            (cr.as_str(), faux.as_str())
        };
        let (ai, ar) = tokio::join!(
            i.decider_avec_lien(true, Lien::Autre, saisi_i),
            r.decider_avec_lien(true, Lien::Autre, saisi_r)
        );
        let (celui, pair) = if qui_se_trompe { (ai, ar) } else { (ar, ai) };
        let erreur = celui.expect_err("le côté qui a mal saisi a été admis");
        assert!(
            matches!(erreur, TransportError::Refuse(_))
                && erreur.to_string().contains("codes ne concordent pas"),
            "{erreur}"
        );
        assert!(pair.is_err(), "le pair a admis malgré le refus : {pair:?}");
        assert!(peers.is_empty(), "rien ne doit être écrit au registre");
    }

    // (11) Le noyau refuse un code saisi faux, de chaque côté, sans rien écrire.
    #[tokio::test]
    async fn p11_saisie_fausse_refusee_et_rien_d_ecrit() {
        saisie_fausse_est_refusee(true).await;
        saisie_fausse_est_refusee(false).await;
    }

    // (7) Une connexion `this-mesh/1` d'une clé inconnue ne crée jamais de demande :
    // elle va à la porte, qui la refuse.
    #[tokio::test]
    async fn p7_connexion_normale_inconnue_ne_cree_pas_de_demande() {
        let (mut flux, mut rx) = repondeur(Peers::new(), DELAI).await;
        let m = message(2, 1, 700);
        let resultat = envoyer(flux.local_addr(), &identite(2), &Epingle::cle(&vk(1)), &m).await;
        assert!(matches!(resultat, Err(TransportError::Refuse(_))));
        let (_, recu) = tokio::time::timeout(DELAI, flux.prochain())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            recu,
            Verdict::Refuse(Raison::CleInconnue(id(2).to_string()))
        );
        assert!(aucune_demande(&mut rx).await);
    }

    // (8) Le vérificateur d'appairage ne sert pas à `this-mesh/1` : par
    // construction, `config_client_appairage` n'offre QUE l'ALPN d'appairage et
    // `VerifierAppairage` n'est construit nulle part ailleurs (voir sa doc). On
    // vérifie (a) qu'un client d'appairage n'aboutit pas sur un serveur qui ne
    // parle que `this-mesh/1`, sans rien produire dans le flux, et (b) que le
    // client normal garde son épinglage face à un serveur qui accepte l'appairage.
    #[tokio::test]
    async fn p8_le_verificateur_d_appairage_ne_sert_pas_a_this_mesh_1() {
        let mut normal = ecouter(local(), &identite(1), Peers::new(), Limits::default())
            .await
            .unwrap();
        let resultat = appairer_vers(
            normal.local_addr(),
            &identite(2),
            AnchorKeyRole::Shared,
            DELAI,
        )
        .await;
        assert!(resultat.is_err(), "{resultat:?}");
        assert!(
            tokio::time::timeout(SILENCE, normal.prochain())
                .await
                .is_err()
        );

        let (mut flux, mut rx) = repondeur(Peers::new(), DELAI).await;
        let m = message(2, 1, 800);
        let mauvaise = Epingle::cle(&vk(9));
        let resultat = envoyer(flux.local_addr(), &identite(2), &mauvaise, &m).await;
        assert!(resultat.is_err(), "l'épinglage aurait dû échouer");
        assert!(
            tokio::time::timeout(SILENCE, flux.prochain())
                .await
                .is_err()
        );
        assert!(aucune_demande(&mut rx).await);
    }

    // (9) Deux appairages successifs : nonces frais, codes différents.
    #[tokio::test]
    async fn p9_deux_appairages_successifs_ont_des_codes_differents() {
        let (flux, mut rx) = repondeur(Peers::new(), DELAI).await;
        let (i1, r1) = deux_cotes(flux.local_addr(), &mut rx, DELAI).await;
        let (i2, r2) = deux_cotes(flux.local_addr(), &mut rx, DELAI).await;
        assert_eq!(i1.code(), r1.code());
        assert_eq!(i2.code(), r2.code());
        // Probabilité de collision 10⁻⁶ : acceptable pour un test.
        assert_ne!(i1.code(), i2.code());
    }

    // Lâcher l'appairage sans décider : le pair voit un abandon, rien n'est écrit.
    #[tokio::test]
    async fn lacher_sans_decider_fait_echouer_le_pair() {
        let peers = Peers::new();
        let (flux, mut rx) = repondeur(peers.clone(), DELAI).await;
        let (i, r) = deux_cotes(flux.local_addr(), &mut rx, DELAI).await;
        let cr = r.code().to_owned();
        drop(r);
        let ai = tokio::time::timeout(DELAI, i.decider_avec_lien(true, Lien::Autre, &cr))
            .await
            .unwrap();
        assert!(matches!(ai, Err(TransportError::Refuse(_))), "{ai:?}");
        assert!(peers.is_empty());
    }

    // File bornée : au-delà de `CAPACITE_DEMANDES` demandes non lues, la suivante
    // est fermée, pas mise en file.
    #[tokio::test]
    async fn une_demande_au_dela_de_la_capacite_est_fermee() {
        let (flux, mut rx) = repondeur(Peers::new(), DELAI).await;
        let mut gardes = Vec::new();
        for _ in 0..CAPACITE_DEMANDES {
            let i = appairer_vers(
                flux.local_addr(),
                &identite(2),
                AnchorKeyRole::Shared,
                DELAI,
            )
            .await
            .unwrap();
            gardes.push(i);
        }
        let surplus = appairer_vers(
            flux.local_addr(),
            &identite(2),
            AnchorKeyRole::Shared,
            DELAI,
        )
        .await
        .unwrap();
        // Le surplus n'est jamais remonté : aucun code d'autre appareil à saisir. Son
        // propre code suffit, l'échec vient de la file pleine, avant toute décision.
        let propre = surplus.code().to_owned();
        let resultat =
            tokio::time::timeout(DELAI, surplus.decider_avec_lien(true, Lien::Autre, &propre))
                .await
                .unwrap();
        assert!(resultat.is_err(), "{resultat:?}");
        let mut remontees = 0;
        while let Ok(Some(_)) = tokio::time::timeout(SILENCE, rx.recv()).await {
            remontees += 1;
        }
        assert_eq!(remontees, CAPACITE_DEMANDES);
    }

    // Ré-appairage d'une clé active : même identifiant, rôle mis à jour à l'inscription.
    // Le rôle découle du lien (moi + moi → Ownership), pas de `role_par_defaut`.
    #[tokio::test]
    async fn re_appairage_d_une_cle_active_garde_l_identifiant() {
        let peers = Peers::new();
        let ancien = DeviceId::parse("device-aaaaaaaa").unwrap();
        peers.admit(&ancien, vk(2), AnchorKeyRole::Shared, Utc::now());
        let (flux, mut rx) = ecouter_avec_appairage(
            local(),
            &identite(1),
            peers.clone(),
            Limits::default(),
            AnchorKeyRole::Ownership,
            DELAI,
        )
        .await
        .unwrap();
        let (i, r) = deux_cotes(flux.local_addr(), &mut rx, DELAI).await;
        assert_eq!(r.pair(), &ancien);
        assert_eq!(r.role_indicatif(), AnchorKeyRole::Ownership);
        let (ci, cr) = (i.code().to_owned(), r.code().to_owned());
        let (ai, ar) = tokio::join!(
            i.decider_avec_lien(true, Lien::Moi, &cr),
            r.decider_avec_lien(true, Lien::Moi, &ci)
        );
        ai.unwrap();
        let ar = ar.unwrap();
        assert_eq!(ar.role, AnchorKeyRole::Ownership);
        ar.inscrire(&peers);
        assert_eq!(peers.len(), 1);
        assert_eq!(peers.role(&ancien), Some(AnchorKeyRole::Ownership));
    }

    #[test]
    fn les_messages_ont_la_forme_attendue_sur_le_fil() {
        let s = |m: &Echange| serde_json::to_string(m).unwrap();
        assert_eq!(
            s(&Echange::Confirme {
                lien: Lien::Moi,
                code: "123456".into()
            }),
            r#"{"t":"confirme","lien":"moi","code":"123456"}"#
        );
        assert_eq!(
            s(&Echange::Confirme {
                lien: Lien::Autre,
                code: "000042".into()
            }),
            r#"{"t":"confirme","lien":"autre","code":"000042"}"#
        );
        assert_eq!(s(&Echange::Refuse), r#"{"t":"refuse"}"#);
        assert_eq!(
            s(&Echange::Engage {
                h: "ab".into(),
                j: None
            }),
            r#"{"t":"engage","h":"ab"}"#
        );
        // Un jeton voyage dans le même message : c'est lui qui prouve que l'écran
        // d'en face a été vu, et non deviné.
        assert_eq!(
            s(&Echange::Engage {
                h: "ab".into(),
                j: Some("cd".into())
            }),
            r#"{"t":"engage","h":"ab","j":"cd"}"#
        );
        assert_eq!(
            s(&Echange::Nonce { n: "cd".into() }),
            r#"{"t":"nonce","n":"cd"}"#
        );
        assert_eq!(
            s(&Echange::Revele { n: "ef".into() }),
            r#"{"t":"revele","n":"ef"}"#
        );
    }

    // Lecture du fil : un `confirme` sans `lien` se lit `autre`, et sans `code` il
    // se lit avec un code vide, qui n'est jamais un code et donc est refusé à la
    // réception (voir `un_confirme_sans_code_est_refuse_sur_le_fil`). Un pair ancien
    // lit notre `confirme` en ignorant les champs qu'il ne connaît pas.
    #[test]
    fn confirme_se_lit_avec_des_valeurs_par_defaut() {
        let lu: Echange = serde_json::from_str(r#"{"t":"confirme"}"#).unwrap();
        assert_eq!(
            lu,
            Echange::Confirme {
                lien: Lien::Autre,
                code: String::new()
            }
        );
        let lu: Echange =
            serde_json::from_str(r#"{"t":"confirme","lien":"moi","code":"123456"}"#).unwrap();
        assert_eq!(
            lu,
            Echange::Confirme {
                lien: Lien::Moi,
                code: "123456".into()
            }
        );

        // L'énumération telle qu'elle était avant le lien.
        #[derive(Debug, Deserialize, PartialEq)]
        #[serde(tag = "t", rename_all = "lowercase")]
        enum Ancien {
            Confirme,
            Refuse,
        }
        let nouveau = serde_json::to_string(&Echange::Confirme {
            lien: Lien::Moi,
            code: "123456".into(),
        })
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Ancien>(&nouveau).unwrap(),
            Ancien::Confirme
        );
        let refus = serde_json::to_string(&Echange::Refuse).unwrap();
        assert_eq!(
            serde_json::from_str::<Ancien>(&refus).unwrap(),
            Ancien::Refuse
        );
    }

    // ---- Le lien « moi » / « autre », choisi des deux côtés ----

    /// I et R décident avec leurs liens ; rend les deux admissions.
    async fn deux_liens(lien_i: Lien, lien_r: Lien) -> (Admission, Admission) {
        let (flux, mut rx) = repondeur(Peers::new(), DELAI).await;
        let (i, r) = deux_cotes(flux.local_addr(), &mut rx, DELAI).await;
        let (ci, cr) = (i.code().to_owned(), r.code().to_owned());
        let (ai, ar) = tokio::join!(
            i.decider_avec_lien(true, lien_i, &cr),
            r.decider_avec_lien(true, lien_r, &ci)
        );
        (ai.unwrap(), ar.unwrap())
    }

    #[tokio::test]
    async fn lien_moi_et_moi_donne_moi_et_ownership_des_deux_cotes() {
        let (ai, ar) = deux_liens(Lien::Moi, Lien::Moi).await;
        for a in [&ai, &ar] {
            assert_eq!(a.lien(), Lien::Moi);
            assert_eq!(a.role, AnchorKeyRole::Ownership);
        }
        // L'inscription porte le rôle du lien.
        let peers = Peers::new();
        ar.inscrire(&peers);
        assert_eq!(peers.role(&id(2)), Some(AnchorKeyRole::Ownership));
    }

    #[tokio::test]
    async fn lien_moi_et_autre_donne_autre_des_deux_cotes() {
        let (ai, ar) = deux_liens(Lien::Moi, Lien::Autre).await;
        for a in [&ai, &ar] {
            assert_eq!(a.lien(), Lien::Autre);
            assert_eq!(a.role, AnchorKeyRole::Shared);
        }
    }

    #[tokio::test]
    async fn lien_autre_et_moi_donne_autre_des_deux_cotes() {
        let (ai, ar) = deux_liens(Lien::Autre, Lien::Moi).await;
        for a in [&ai, &ar] {
            assert_eq!(a.lien(), Lien::Autre);
            assert_eq!(a.role, AnchorKeyRole::Shared);
        }
    }

    /// Un initiateur écrit à la main : engagement, nonce, révélation conformes ;
    /// rend le flux pour la suite (la décision, écrite à la main elle aussi).
    async fn initiateur_manuel(
        adresse: SocketAddr,
    ) -> (
        quinn::Endpoint,
        quinn::Connection,
        quinn::SendStream,
        quinn::RecvStream,
    ) {
        let echeance = Instant::now() + DELAI;
        let mut endpoint = quinn::Endpoint::client("0.0.0.0:0".parse().unwrap()).unwrap();
        endpoint.set_default_client_config(
            tls::quic_client(tls::config_client_appairage(&identite(2)).unwrap()).unwrap(),
        );
        let connexion = endpoint
            .connect(adresse, "this-mesh.local")
            .unwrap()
            .await
            .unwrap();
        let (mut send, mut recv) = connexion.open_bi().await.unwrap();
        let n_i = [5u8; 32];
        ecrire(
            &mut send,
            &Echange::Engage {
                h: to_hex(&engagement(&n_i)),
                j: None,
            },
            echeance,
        )
        .await
        .unwrap();
        assert!(matches!(
            lire(&mut recv, echeance).await.unwrap(),
            Echange::Nonce { .. }
        ));
        ecrire(&mut send, &Echange::Revele { n: to_hex(&n_i) }, echeance)
            .await
            .unwrap();
        (endpoint, connexion, send, recv)
    }

    // Un client ancien (ou tricheur) envoie `{"t":"confirme"}` : sans code SAS, sa
    // confirmation ne vaut rien. R refuse, même si son humain a dit « moi », et rien
    // n'est écrit. R a bien mis son propre code sur le fil.
    #[tokio::test]
    async fn un_confirme_sans_code_est_refuse_sur_le_fil() {
        let (flux, mut rx) = repondeur(Peers::new(), DELAI).await;
        let (_endpoint, _connexion, mut send, mut recv) =
            initiateur_manuel(flux.local_addr()).await;
        let r = tokio::time::timeout(DELAI, rx.recv())
            .await
            .unwrap()
            .unwrap();
        let code = r.code().to_owned();
        cadrage::ecrire(&mut send, br#"{"t":"confirme"}"#)
            .await
            .unwrap();
        let (ar, octets) = tokio::join!(
            r.decider_avec_lien(true, Lien::Moi, &code),
            cadrage::lire(&mut recv, PLAFOND)
        );
        let erreur = ar.expect_err("un confirme sans code ne doit pas être admis");
        assert!(
            erreur.to_string().contains("codes ne concordent pas"),
            "{erreur}"
        );
        let attendu = format!(r#"{{"t":"confirme","lien":"moi","code":"{code}"}}"#);
        assert_eq!(octets.unwrap(), attendu.as_bytes());
    }

    // Un « oui » avec le bon code saisi équivaut à `Autre` : sur le fil comme
    // dans l'admission, même face à un pair qui dit « moi ».
    #[tokio::test]
    async fn oui_avec_le_bon_code_equivaut_a_autre() {
        let (ai, ar) = {
            let (flux, mut rx) = repondeur(Peers::new(), DELAI).await;
            let (i, r) = deux_cotes(flux.local_addr(), &mut rx, DELAI).await;
            let (ci, cr) = (i.code().to_owned(), r.code().to_owned());
            let (ai, ar) = tokio::join!(
                i.decider_avec_lien(true, Lien::Autre, &cr),
                r.decider_avec_lien(true, Lien::Moi, &ci)
            );
            (ai.unwrap(), ar.unwrap())
        };
        for a in [&ai, &ar] {
            assert_eq!(a.lien(), Lien::Autre);
            assert_eq!(a.role, AnchorKeyRole::Shared);
        }

        let (flux, mut rx) = repondeur(Peers::new(), DELAI).await;
        let (_endpoint, _connexion, mut send, mut recv) =
            initiateur_manuel(flux.local_addr()).await;
        let r = tokio::time::timeout(DELAI, rx.recv())
            .await
            .unwrap()
            .unwrap();
        // Le pair dit « moi » avec le code de cette session (celui affiché par R).
        let code = r.code().to_owned();
        let message = format!(r#"{{"t":"confirme","lien":"moi","code":"{code}"}}"#);
        cadrage::ecrire(&mut send, message.as_bytes())
            .await
            .unwrap();
        let (ar, octets) = tokio::join!(
            r.decider_avec_lien(true, Lien::Autre, &code),
            cadrage::lire(&mut recv, PLAFOND)
        );
        assert_eq!(ar.unwrap().lien(), Lien::Autre);
        let attendu = format!(r#"{{"t":"confirme","lien":"autre","code":"{code}"}}"#);
        assert_eq!(octets.unwrap(), attendu.as_bytes());
    }

    #[test]
    fn l_identifiant_derive_reprend_les_quatre_premiers_octets() {
        let k = vk(1);
        let attendu = format!(
            "device-{:02x}{:02x}{:02x}{:02x}",
            k.as_bytes()[0],
            k.as_bytes()[1],
            k.as_bytes()[2],
            k.as_bytes()[3]
        );
        assert_eq!(DeviceId::de_cle(&k).as_str(), attendu);
        assert!(DeviceId::parse(&attendu).is_some());
    }
    // ---------------------------------------------------------------------
    // Appairage par QR : la clé attendue voyage par l'écran, et le jeton ne
    // vaut qu'une fois. Ces quatre tests sont les critères d'acceptation de la
    // tâche B6, mesurés sur une vraie poignée de main (boucle locale, QUIC).
    // ---------------------------------------------------------------------

    /// Un jeton de test : 32 caractères hexadécimaux, comme celui que le noyau tire.
    fn jeton(n: u8) -> String {
        format!("{n:02x}").repeat(crate::invitation::TAILLE_JETON / 2)
    }

    fn dans(secondes: i64) -> chrono::DateTime<Utc> {
        Utc::now() + chrono::Duration::seconds(secondes)
    }

    /// R (clé [1]) écoute avec le registre de jetons du QR.
    async fn repondeur_avec_jetons(
        jetons: Arc<Jetons>,
    ) -> (super::super::Flux, mpsc::Receiver<AppairageEnCours>) {
        super::super::ecouter_avec_appairage_et_jetons(
            local(),
            &identite(1),
            Peers::new(),
            Limits::default(),
            AnchorKeyRole::Shared,
            DELAI,
            Some(jetons),
        )
        .await
        .unwrap()
    }

    // (Q1) Un QR affiché ferme l'appairage à l'aveugle : sans jeton, rien ne remonte.
    // Et le jeton, lui, ouvre — une fois.
    #[tokio::test]
    async fn q1_un_qr_affiche_exige_le_jeton_et_ne_le_consomme_qu_une_fois() {
        let jetons = Arc::new(Jetons::nouveau());
        let j = jeton(1);
        jetons.emettre(&j, dans(60)).unwrap();
        let (flux, mut rx) = repondeur_avec_jetons(jetons.clone()).await;
        let adresse = flux.local_addr();

        // Sans jeton : refusé, et aucune demande n'atteint l'écran.
        let sans = appairer_vers_avec(
            adresse,
            &identite(2),
            AnchorKeyRole::Shared,
            DELAI,
            Attente::default(),
        )
        .await;
        assert!(
            sans.is_err(),
            "un appareil qui n'a pas vu l'écran ne doit pas ouvrir un appairage"
        );
        assert!(aucune_demande(&mut rx).await);
        assert_eq!(
            jetons.vivants(Utc::now()),
            1,
            "le refus ne consomme pas le jeton"
        );

        // Avec le jeton : les deux côtés voient le même code.
        let i = appairer_vers_avec(
            adresse,
            &identite(2),
            AnchorKeyRole::Shared,
            DELAI,
            Attente {
                cle: Some(&vk(1)),
                jeton: Some(&j),
            },
        )
        .await
        .expect("un jeton valide ouvre l'appairage");
        let r = tokio::time::timeout(DELAI, rx.recv())
            .await
            .expect("aucune demande remontée")
            .expect("récepteur fermé");
        assert_eq!(i.code(), r.code());
        assert_eq!(i.cle_pair(), vk(1), "la clé épinglée est bien celle du QR");

        // Le même jeton ne sert pas deux fois.
        let rejoue = appairer_vers_avec(
            adresse,
            &identite(2),
            AnchorKeyRole::Shared,
            DELAI,
            Attente {
                cle: Some(&vk(1)),
                jeton: Some(&j),
            },
        )
        .await;
        assert!(rejoue.is_err(), "un jeton rejoué ne doit rien ouvrir");
        drop(i);
        drop(r);
        assert!(aucune_demande(&mut rx).await);
    }

    // (Q2) La clé épinglée : si l'appareil joint n'est pas celui du QR, le refus
    // tombe AVANT tout code. C'est la propriété que le SAS seul ne donne pas —
    // un homme du milieu tient deux canaux, donc présente sa clé aux deux bouts.
    #[tokio::test]
    async fn q2_une_cle_qui_n_est_pas_celle_du_qr_est_refusee_avant_le_code() {
        let (flux, mut rx) = repondeur(Peers::new(), DELAI).await;
        let autre = vk(9); // la clé qu'un intermédiaire présenterait
        let e = appairer_vers_avec(
            flux.local_addr(),
            &identite(2),
            AnchorKeyRole::Shared,
            DELAI,
            Attente {
                cle: Some(&autre),
                jeton: None,
            },
        )
        .await;
        match e {
            Err(TransportError::Refuse(m)) => {
                assert!(m.contains("clé du QR"), "message inattendu : {m}")
            }
            Err(autre) => panic!("refus attendu, reçu {autre:?}"),
            Ok(_) => panic!("un appairage a été ouvert malgré une clé étrangère"),
        }
        assert!(
            aucune_demande(&mut rx).await,
            "l'écran d'en face ne doit rien voir du tout"
        );
    }

    // (Q3) Un jeton périmé est refusé — et le refus ne dit pas où joindre ensuite.
    #[tokio::test]
    async fn q3_un_jeton_perime_est_refuse() {
        let jetons = Arc::new(Jetons::nouveau());
        let j = jeton(3);
        jetons.emettre(&j, dans(-1)).unwrap(); // émis, déjà échu
        let (flux, mut rx) = repondeur_avec_jetons(jetons.clone()).await;

        let e = appairer_vers_avec(
            flux.local_addr(),
            &identite(2),
            AnchorKeyRole::Shared,
            DELAI,
            Attente {
                cle: Some(&vk(1)),
                jeton: Some(&j),
            },
        )
        .await;
        assert!(e.is_err(), "un jeton périmé ne doit rien ouvrir");
        assert!(aucune_demande(&mut rx).await);
    }

    // (Q4) Écran fermé (aucun jeton vivant) : l'appairage de proximité reste ouvert.
    // Le QR n'ajoute pas une condition au chemin existant, il en retire une.
    #[tokio::test]
    async fn q4_ecran_ferme_l_appairage_de_proximite_reste_ouvert() {
        let jetons = Arc::new(Jetons::nouveau());
        jetons.emettre(&jeton(4), dans(60)).unwrap();
        assert_eq!(jetons.revoquer_tout(), 1, "l'écran s'est fermé");
        let (flux, mut rx) = repondeur_avec_jetons(jetons).await;
        let (i, r) = deux_cotes(flux.local_addr(), &mut rx, DELAI).await;
        assert_eq!(i.code(), r.code());
    }
}
