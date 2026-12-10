//! Une brique de chaque, rendue en HTML :
//! `cargo run --example briques > briques.html` (ouvrir à 390 px et à 1440 px).
//! La feuille seule suffit ; les variables `--vw-*` ont chacune leur repli clair.

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use leptos::prelude::*;
    use this_ui::design::*;

    const ICONE: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><circle cx="12" cy="12" r="9"/></svg>"#;

    let _ = any_spawner::Executor::init_futures_executor();
    let corps = Owner::new().with(|| {
        let rien = Callback::new(|()| {});
        let touche = RwSignal::new(true);
        view! {
            {groupe("Boutons", view! {
                <div style="display:flex;flex-wrap:wrap;gap:8px;padding:14px">
                    {bouton("Enregistrer", Variante::Primaire, Taille::Moyen, false, rien)}
                    {bouton("Tester", Variante::Defaut, Taille::Moyen, false, rien)}
                    {bouton("Annuler", Variante::Fantome, Taille::Petit, false, rien)}
                    {bouton("Révoquer", Variante::Danger, Taille::Grand, false, rien)}
                    {bouton("Inactif", Variante::Primaire, Taille::Moyen, true, rien)}
                    {bouton_icone("Plus", ICONE, Variante::Defaut, rien)}
                </div>
            })}
            <div style="display:flex;flex-wrap:wrap;gap:8px">
                {pastille("Actif · 38 ms", Tone::Ok)}
                {pastille("2 demandes", Tone::Warn)}
                {pastille("Injoignable", Tone::Danger)}
                {pastille("Propriétaire", Tone::Info)}
                {pastille("Clé rangée", Tone::Muted)}
            </div>
            {avis("Un seul fournisseur actif à la fois.", Tone::Info)}
            {avis("L’agent demande l’accès au micro.", Tone::Warn)}
            {avis("Le moteur refuse la clé API (401).", Tone::Danger)}
            {avis("128 éléments indexés.", Tone::Ok)}
            {champ("adresse", "adresse:port", RwSignal::new("11db5b2".into()), touche,
                Signal::derive(|| Some("Il manque des caractères (7 sur 64).".to_string())))}
            {groupe("Réglages", view! {
                {ligne(Some(ICONE), "Ligne lien", "Ouvre un sous-écran", "›", Some(rien))}
                {ligne(None, "Ligne interrupteur", "Le libellé garde toute la largeur",
                    interrupteur("Ligne interrupteur", Signal::derive(|| true), false, Callback::new(|_| {})), None)}
                {ligne(None, "Visibilité", "", segment("Visibilité",
                    vec![("moi".into(), "Personne".into()), ("miens".into(), "Mes appareils".into()),
                         ("reseau".into(), "Réseau".into())],
                    Signal::derive(|| "miens".to_string()), Callback::new(|_| {})), None)}
            })}
            {etape("demander_choix", "faite", Some("3,1 s".into()), Etape::Faite)}
            {etape("blender.modifier", "en cours", Some("1,4 s".into()), Etape::Cours)}
            {etape("micro.ecouter", "attend ton accord", None, Etape::Attente)}
            {etape("web.chercher", "refusée", None, Etape::Ko)}
            {tuile("Vectorisées", "64")}
            {squelette(3, "Chargement")}
            {toast("Clé rangée", Some(("Annuler".into(), rien)))}
            {vide(Some(ICONE), "Aucune capture pour l’instant", Some(("Capturer".into(), rien)))}
            // Le voile couvre la fenêtre : un cadre transformé le retient dans la galerie.
            <div style="position:relative;transform:translateZ(0);height:240px;overflow:hidden">
                {feuille("exemple", "Ajouter un fournisseur", "Adresse et clé du moteur.",
                    bouton("Enregistrer", Variante::Primaire, Taille::Moyen, false, rien), rien)}
            </div>
        }
        .to_html()
    });
    println!(
        "<!doctype html><html lang=\"fr\"><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <style>{CSS} body{{margin:0;padding:16px;font:14px/1.5 -apple-system,sans-serif;\
         display:flex;flex-direction:column;gap:16px;max-width:720px;margin-inline:auto}}</style>\
         <body>{corps}</body></html>"
    );
}

#[cfg(target_arch = "wasm32")]
fn main() {}
