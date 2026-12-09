//! Les appels d'administration (`/v1/admin/*`).
//!
//! Le serveur relit le rôle `account.admin` à chaque requête : ces méthodes ne décident de
//! rien. Les gestes destructeurs exigent une vérification par code récente ; sinon le
//! serveur répond `account.reauth_requise`, la session reste ouverte, et la console refait
//! [`ClientCompte::demarrer`] puis [`ClientCompte::verifier`].
//!
//! Les réponses sont rendues telles quelles (`Value`) : ce sont les vues du serveur, sans
//! jeton. Seul `admin_invitation_creer` rend un secret, une fois, à montrer à l'admin.

use reqwest::Method;
use serde_json::{Value, json};

use crate::client::{ClientCompte, ErreurCompte, encoder};

type R = Result<Value, ErreurCompte>;

fn compte(id: &str, suite: &str) -> String {
    format!("/v1/admin/users/{}{suite}", encoder(id))
}

impl ClientCompte {
    async fn admin_lire(&self, chemin: &str) -> R {
        self.authentifie(Method::GET, chemin, None).await
    }

    async fn admin_geste(&self, methode: Method, chemin: &str, corps: Option<Value>) -> R {
        self.authentifie(methode, chemin, corps.as_ref()).await
    }

    /// Une page de comptes ; `q` cherche dans le pseudo, l'identifiant ou l'id.
    pub async fn admin_comptes(&self, q: &str, offset: usize, limit: usize) -> R {
        let q = encoder(q);
        self.admin_lire(&format!(
            "/v1/admin/users?q={q}&offset={offset}&limit={limit}"
        ))
        .await
    }

    /// Un compte, ses appareils et ses identités rattachées.
    pub async fn admin_compte(&self, id: &str) -> R {
        self.admin_lire(&compte(id, "")).await
    }

    /// Les droits qui existent, service par service.
    pub async fn admin_catalogue(&self) -> R {
        self.admin_lire("/v1/admin/rights").await
    }

    pub async fn admin_droit_accorder(&self, id: &str, droit: &str) -> R {
        let corps = json!({ "right": droit });
        self.admin_geste(Method::POST, &compte(id, "/rights"), Some(corps))
            .await
    }

    pub async fn admin_droit_retirer(&self, id: &str, droit: &str) -> R {
        let suite = format!("/rights/{}", encoder(droit));
        self.admin_geste(Method::DELETE, &compte(id, &suite), None)
            .await
    }

    pub async fn admin_suspendre(&self, id: &str) -> R {
        self.admin_geste(Method::POST, &compte(id, "/suspend"), None)
            .await
    }

    pub async fn admin_reactiver(&self, id: &str) -> R {
        self.admin_geste(Method::POST, &compte(id, "/reactivate"), None)
            .await
    }

    pub async fn admin_appareil_revoquer(&self, id: &str, appareil: &str) -> R {
        let suite = format!("/devices/{}", encoder(appareil));
        self.admin_geste(Method::DELETE, &compte(id, &suite), None)
            .await
    }

    pub async fn admin_sessions_revoquer(&self, id: &str) -> R {
        self.admin_geste(Method::POST, &compte(id, "/sessions/revoke"), None)
            .await
    }

    pub async fn admin_invitations(&self) -> R {
        self.admin_lire("/v1/admin/invitations").await
    }

    /// Crée une invitation à droits pré-attachés. La réponse porte `secret`, une seule fois.
    pub async fn admin_invitation_creer(
        &self,
        droits: &[String],
        dure_s: Option<u64>,
        note: Option<&str>,
    ) -> R {
        let corps = json!({ "rights": droits, "expires_in_secs": dure_s, "note": note });
        self.admin_geste(Method::POST, "/v1/admin/invitations", Some(corps))
            .await
    }

    pub async fn admin_invitation_expirer(&self, id: &str) -> R {
        let chemin = format!("/v1/admin/invitations/{}/expire", encoder(id));
        self.admin_geste(Method::POST, &chemin, None).await
    }

    /// Le journal, du plus récent au plus ancien. `compte` : id du compte concerné.
    pub async fn admin_journal(&self, compte: Option<&str>, offset: usize, limit: usize) -> R {
        let mut chemin = format!("/v1/admin/audit?offset={offset}&limit={limit}");
        if let Some(c) = compte {
            chemin.push_str("&account=");
            chemin.push_str(&encoder(c));
        }
        self.admin_lire(&chemin).await
    }

    /// Les codes de vérification simulés en cours (canal sans SMS). Lecture auditée.
    pub async fn admin_codes(&self) -> R {
        self.admin_lire("/v1/admin/verification-codes").await
    }
}
