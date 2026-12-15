//! Le binaire `this-account-server`.
//!
//! ```text
//! this-account-server init-secrets <dossier>   # poivre + clé Ed25519, hors dépôt
//! this-account-server serve <config.yaml>
//! this-account-server admin grant  <config.yaml> --pseudo <pseudo> [--right account.admin]
//! this-account-server admin revoke <config.yaml> --pseudo <pseudo> [--right account.admin]
//! this-account-server admin rights <config.yaml> --pseudo <pseudo>
//! ```
//!
//! `admin …` amorce le premier admin (serveur arrêté) : voir [`this_account_server::cli`].

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use this_account_server::cli::{Geste, droit_en_ligne_de_commande, lire_options};
use this_account_server::config::{ConfigServeur, Secrets, initialiser_secrets};
use this_account_server::limite::Regles;
use this_account_server::store_obrain::StoreObrain;
use this_account_server::{HorlogeServeur, Parametres, Reglages, assembler, canal_simule};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["init-secrets", dossier] => {
            initialiser_secrets(&PathBuf::from(dossier))?;
            println!("secrets écrits dans {dossier} (0600) : à garder HORS du dépôt");
            Ok(())
        }
        ["serve", config] => servir(&PathBuf::from(config)).await,
        ["admin", geste, config, options @ ..] => {
            let geste = match *geste {
                "grant" => Geste::Accorder,
                "revoke" => Geste::Retirer,
                "rights" => Geste::Lister,
                autre => bail!("geste admin inconnu : {autre} (grant | revoke | rights)"),
            };
            let (pseudo, droit) = lire_options(options)?;
            println!(
                "{}",
                droit_en_ligne_de_commande(&PathBuf::from(config), &pseudo, &droit, geste)?
            );
            Ok(())
        }
        _ => bail!(
            "usage : this-account-server init-secrets <dossier> | serve <config.yaml> | \
             admin grant|revoke|rights <config.yaml> --pseudo <pseudo> [--right <service.rôle>]"
        ),
    }
}

async fn servir(chemin: &std::path::Path) -> Result<()> {
    let config = ConfigServeur::lire(chemin)?;
    if config.channel != "simulated" {
        bail!(
            "canal `{}` inconnu : seul `simulated` existe (aucun fournisseur SMS/email branché)",
            config.channel
        );
    }
    let secrets = Secrets::charger(&config)?;
    let store = StoreObrain::ouvrir(&config.data_dir.join("comptes.obrain"))?;
    let (canal, _console) = canal_simule();

    tracing::warn!(
        "================================================================================"
    );
    tracing::warn!("CANAL DE VÉRIFICATION SIMULÉ : AUCUN SMS NI EMAIL N'EST ENVOYÉ.");
    tracing::warn!(
        "Les codes (aléatoires, 6 chiffres) sont écrits dans CE journal ; l'opérateur les relaie."
    );
    tracing::warn!(
        "================================================================================"
    );

    let a = assembler(Parametres {
        store,
        poivre: secrets.poivre,
        cle_privee_pem: secrets.cle_privee_pem,
        cle_publique_pem: secrets.cle_publique_pem,
        issuer: config.issuer.clone(),
        access_ttl_secs: config.access_ttl_secs,
        refresh_ttl_secs: config.refresh_ttl_secs,
        canal,
        horloge: HorlogeServeur::systeme(),
        regles: Regles::default(),
        reglages: Reglages {
            faire_confiance_x_forwarded_for: config.trust_forwarded_for,
            indicatif_defaut: config.default_country_code,
            admins_initiaux: config.bootstrap_admins,
            services_payants: config.paid_services,
        },
        age_minimal: config.minimum_age,
        annuaire: config.services,
    })?;

    let adresse: SocketAddr = config
        .listen
        .parse()
        .with_context(|| format!("adresse d'écoute invalide : {}", config.listen))?;
    let ecoute = tokio::net::TcpListener::bind(adresse).await?;
    tracing::info!(%adresse, "this-account-server à l'écoute");
    axum::serve(
        ecoute,
        a.router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}
