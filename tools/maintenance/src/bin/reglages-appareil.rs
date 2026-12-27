//! Réglages du gabarit iOS de Tauri et contrôle des fichiers produits par XcodeGen.
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

const REGLAGES: &[&str] = &[
    "ALWAYS_EMBED_SWIFT_STANDARD_LIBRARIES: true",
    r#"IPHONEOS_DEPLOYMENT_TARGET: "15.0""#,
    "ARCHS: [arm64]",
    "ENABLE_BITCODE: false",
];

// Ces phrases apparaissent dans les demandes de permission d’iOS.
const PROPRIETES: &[&str] = &[
    r#"NFCReaderUsageDescription: "Le banc lit une étiquette NFC pour vérifier le pont.""#,
    r#"NSBluetoothAlwaysUsageDescription: "Le banc relève les appareils Bluetooth à portée pour vérifier le pont.""#,
    r#"NSCalendarsFullAccessUsageDescription: "Le banc lit les calendriers pour vérifier la lecture d'événements.""#,
    r#"NSCalendarsUsageDescription: "Le banc lit les calendriers pour vérifier la lecture d'événements.""#,
    r#"NSCameraUsageDescription: "Le banc prend une photo pour vérifier la capture.""#,
    r#"NSContactsUsageDescription: "Le banc lit les contacts pour vérifier la lecture du carnet.""#,
    r#"NSFaceIDUsageDescription: "Le banc demande une confirmation Face ID pour vérifier le pont.""#,
    r#"NSHealthShareUsageDescription: "Le banc lit le nombre de pas pour vérifier la lecture HealthKit.""#,
    r#"NSLocalNetworkUsageDescription: "Le banc découvre les services du réseau local pour vérifier le pont.""#,
    r#"NSLocationAlwaysAndWhenInUseUsageDescription: "Le banc relève une position pour vérifier la localisation.""#,
    r#"NSLocationWhenInUseUsageDescription: "Le banc relève une position pendant son usage, pour vérifier la localisation.""#,
    r#"NSMicrophoneUsageDescription: "Le banc enregistre un court échantillon pour vérifier le micro.""#,
    r#"NSMotionUsageDescription: "Le banc relève l'accéléromètre et le gyroscope pour vérifier le mouvement.""#,
    r#"NSPhotoLibraryAddUsageDescription: "Le banc écrit une photo d'essai pour vérifier l'enregistrement.""#,
    r#"NSPhotoLibraryUsageDescription: "Le banc lit la photothèque pour vérifier la sélection.""#,
    r#"NSSpeechRecognitionUsageDescription: "Le banc transcrit la parole pour vérifier la reconnaissance vocale.""#,
    r#"NSBonjourServices:
  - "_this-device._tcp"
  - "_http._tcp""#,
    "NSSupportsLiveActivities: true",
];

// XcodeGen réécrit le fichier .entitlements depuis le gabarit. Un profil de
// signature générique ne peut pas porter ces droits. Ils restent facultatifs.
const HABILITATIONS: &[&str] = &["properties:
  com.apple.developer.healthkit: true
  com.apple.developer.healthkit.access: []
  com.apple.developer.nfc.readersession.formats:
    - NDEF
    - TAG"];

fn indentation(ligne: &str) -> usize {
    ligne.len() - ligne.trim_start().len()
}

fn cle(ligne: &str) -> Option<&str> {
    let (nom, _) = ligne.trim_start().split_once(':')?;
    Some(nom.trim_end())
}

fn parent(lignes: &[String], i: usize) -> Option<&str> {
    let niveau = indentation(&lignes[i]);
    lignes[..i]
        .iter()
        .rev()
        .find(|l| {
            !l.trim().is_empty() && !l.trim_start().starts_with('#') && indentation(l) < niveau
        })
        .map(|l| l.trim())
}

// Les entrées du gabarit ont une indentation de deux espaces par niveau.
// Remplacer une clé avec ses lignes filles, une seule fois, à sa position
// d’origine. Conserver les autres listes, les commentaires et les lignes vides.
fn fusionner(lignes: &mut Vec<String>, bloc: usize, voulues: &[&str]) -> (usize, usize) {
    let niveau = indentation(&lignes[bloc]) + 2;
    let prefixe = " ".repeat(niveau);
    let debut = bloc + 1;
    let mut fin = debut;
    while let Some(ligne) = lignes.get(fin) {
        if !ligne.trim().is_empty() && indentation(ligne) < niveau {
            break;
        }
        fin += 1;
    }
    while fin > debut && lignes[fin - 1].trim().is_empty() {
        fin -= 1;
    }

    let mut resultat = Vec::new();
    let mut vues = BTreeSet::new();
    let mut avant = 0;
    let mut remplacer = false;
    for ligne in &lignes[debut..fin] {
        if ligne.trim().is_empty() || ligne.trim_start().starts_with('#') {
            resultat.push(ligne.clone());
            continue;
        }
        if indentation(ligne) == niveau {
            avant += 1;
            remplacer = false;
            if let Some(&entree) = voulues.iter().find(|e| cle(e) == cle(ligne)) {
                remplacer = true;
                if vues.insert(entree) {
                    resultat.extend(entree.lines().map(|l| format!("{prefixe}{l}")));
                }
            }
        }
        if !remplacer {
            resultat.push(ligne.clone());
        }
    }
    for &entree in voulues {
        if !vues.contains(entree) {
            resultat.extend(entree.lines().map(|l| format!("{prefixe}{l}")));
        }
    }
    lignes.splice(debut..fin, resultat);
    (avant, voulues.len() - vues.len())
}

fn regler(projet: &Path, habilitations: bool) -> Result<(), String> {
    let source = fs::read_to_string(projet).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            "project.yml absent : lancer `cargo tauri ios init --ci` d'abord".to_owned()
        }
        _ => format!("{} : {e}", projet.display()),
    })?;
    let mut lignes: Vec<_> = source
        .replace("\r\n", "\n")
        .split('\n')
        .map(str::to_owned)
        .collect();
    let base = lignes
        .iter()
        .enumerate()
        .position(|(i, l)| l.trim() == "base:" && parent(&lignes, i) == Some("settings:"))
        .ok_or("gabarit inattendu : bloc 'settings: base:' introuvable")?;
    let (avant, ajoutees) = fusionner(&mut lignes, base, REGLAGES);
    println!("settings: base -> {avant} entrée(s) lue(s), {ajoutees} ajoutée(s)");

    // Les habilitations possèdent aussi un bloc properties, parfois avant info.
    let proprietes = lignes
        .iter()
        .enumerate()
        .position(|(i, l)| l.trim() == "properties:" && parent(&lignes, i) != Some("entitlements:"))
        .ok_or("gabarit inattendu : bloc 'properties:' introuvable")?;
    let (avant, _) = fusionner(&mut lignes, proprietes, PROPRIETES);
    println!("properties -> {avant} entrée(s) lue(s), 16 clé(s) d'usage ajoutée(s)");

    if habilitations {
        let bloc = lignes
            .iter()
            .position(|l| l.trim() == "entitlements:")
            .ok_or("gabarit inattendu : bloc 'entitlements:' introuvable")?;
        let (avant, ajoutees) = fusionner(&mut lignes, bloc, HABILITATIONS);
        println!(
            "entitlements -> {avant} entrée(s) lue(s), {ajoutees} ajoutée(s) (healthkit, nfc)"
        );
    } else {
        println!(
            "entitlements -> non (santé et NFC resteront indisponibles, voir --habilitations)"
        );
    }

    let texte = lignes.join("\n").replace(
        "deploymentTarget:\n    iOS: 14.0",
        "deploymentTarget:\n    iOS: \"15.0\"",
    );
    if texte != source {
        fs::write(projet, texte).map_err(|e| format!("{} : {e}", projet.display()))?;
    }
    println!("réglages appareil appliqués");
    Ok(())
}

fn cles(chemin: &Path) -> Result<Vec<String>, String> {
    let plist =
        plist::Value::from_file(chemin).map_err(|e| format!("{} : {e}", chemin.display()))?;
    let dico = plist
        .into_dictionary()
        .ok_or_else(|| format!("{} : dictionnaire attendu", chemin.display()))?;
    let mut noms: Vec<_> = dico.into_iter().map(|(cle, _)| cle).collect();
    noms.sort_unstable();
    Ok(noms)
}

fn verifier(cible: &Path, habilitations: bool) -> Result<(), String> {
    let info = cible.join("Info.plist");
    let usages = if info.exists() {
        cles(&info)?
            .iter()
            .filter(|k| k.ends_with("UsageDescription"))
            .count()
    } else {
        println!("Info.plist pas encore généré (normal avant `cargo tauri ios build`)");
        0
    };
    let fichier = cible.join("banc-appareil_iOS.entitlements");
    let droits = if fichier.exists() {
        cles(&fichier)?
    } else {
        Vec::new()
    };
    let nombre = droits.len();
    let liste = if droits.is_empty() {
        "aucune".to_string()
    } else {
        droits.join(", ")
    };
    println!("déclarations d'usage : {usages}");
    println!("habilitations        : {nombre} ({liste})");
    if usages < 16 {
        return Err(format!(
            "ÉCHEC : {usages} déclarations d'usage, 16 attendues"
        ));
    }
    if habilitations && nombre < 2 {
        return Err(format!(
            "ÉCHEC : habilitations demandées mais {nombre} reçue(s)"
        ));
    }
    println!("projet généré : conforme");
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let habilitations = args.iter().any(|a| a == "--habilitations");
    let resultat = if args.iter().any(|a| a == "--verifier") {
        verifier(Path::new("gen/apple/banc-appareil_iOS"), habilitations)
    } else {
        regler(Path::new("gen/apple/project.yml"), habilitations)
    };
    match resultat {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plist::{Dictionary, Value};

    const GABARIT: &str = r#"options:
  deploymentTarget:
    iOS: 14.0
targets:
  banc-appareil_iOS:
    settings:
      base:
        ENABLE_BITCODE: true
        OTHER: intact
        ENABLE_BITCODE: true
    entitlements:
      path: Exemple.entitlements
      properties: {}
    info:
      path: Info.plist
      properties:
        CFBundleName: Exemple
        # garder cette ligne
        NSCameraUsageDescription: doublon
        NSBonjourServices:
          - "_ancien._tcp"

        NSCameraUsageDescription: doublon
        UISupportedInterfaceOrientations:
          - UIInterfaceOrientationPortrait
"#;

    #[test]
    fn gabarit_idempotent_avec_listes_et_doublons() {
        let temp = tempfile::tempdir().unwrap();
        let projet = temp.path().join("project.yml");
        fs::write(&projet, GABARIT).unwrap();
        regler(&projet, false).unwrap();
        let obtenu = fs::read_to_string(&projet).unwrap();
        assert_eq!(obtenu.matches("UsageDescription:").count(), 16);
        assert_eq!(obtenu.matches("ENABLE_BITCODE:").count(), 1);
        assert_eq!(obtenu.matches("NSCameraUsageDescription:").count(), 1);
        assert!(obtenu.contains("deploymentTarget:\n    iOS: \"15.0\""));
        assert!(obtenu.contains("OTHER: intact"));
        assert!(obtenu.contains("CFBundleName: Exemple\n        # garder cette ligne"));
        assert!(obtenu.contains(
            "UISupportedInterfaceOrientations:\n          - UIInterfaceOrientationPortrait"
        ));
        assert!(obtenu.contains("properties: {}"));
        assert!(!obtenu.contains("com.apple.developer"));
        assert!(!obtenu.contains("_ancien"));
        assert!(!obtenu.contains("doublon"));
        for entree in REGLAGES.iter().chain(PROPRIETES) {
            assert!(
                obtenu.contains(&entree.replace('\n', "\n        ")),
                "{entree}"
            );
        }
        regler(&projet, false).unwrap();
        assert_eq!(fs::read_to_string(&projet).unwrap(), obtenu);
    }

    #[test]
    fn habilitations_uniquement_sur_demande_et_sans_confondre_les_deux_blocs() {
        let temp = tempfile::tempdir().unwrap();
        let projet = temp.path().join("project.yml");
        fs::write(&projet, GABARIT).unwrap();
        regler(&projet, true).unwrap();
        let obtenu = fs::read_to_string(&projet).unwrap();
        let (droits, info) = obtenu.split_once("    info:").unwrap();
        assert!(droits.contains("path: Exemple.entitlements"));
        assert!(droits.contains("com.apple.developer.healthkit: true"));
        assert!(droits.contains("com.apple.developer.healthkit.access: []"));
        assert!(droits.contains(
            "com.apple.developer.nfc.readersession.formats:\n          - NDEF\n          - TAG"
        ));
        assert!(!droits.contains("UsageDescription:"));
        assert_eq!(info.matches("UsageDescription:").count(), 16);
        regler(&projet, true).unwrap();
        assert_eq!(fs::read_to_string(&projet).unwrap(), obtenu);
        regler(&projet, false).unwrap();
        assert_eq!(fs::read_to_string(&projet).unwrap(), obtenu);
    }

    #[test]
    fn gabarit_absent_ou_incomplet_ne_produit_pas_de_modification_partielle() {
        let temp = tempfile::tempdir().unwrap();
        let projet = temp.path().join("project.yml");
        assert!(regler(&projet, false).unwrap_err().contains("ios init"));
        for bloc in ["base:", "properties:", "entitlements:"] {
            let invalide = GABARIT.replace(bloc, "autre:");
            fs::write(&projet, &invalide).unwrap();
            assert!(regler(&projet, true).unwrap_err().contains(bloc));
            assert_eq!(fs::read_to_string(&projet).unwrap(), invalide);
        }
    }

    #[test]
    fn controle_des_cles_xml_et_binaires_et_des_seuils() {
        let temp = tempfile::tempdir().unwrap();
        let cible = temp.path();
        let info = cible.join("Info.plist");
        let fichier = cible.join("banc-appareil_iOS.entitlements");
        assert!(
            verifier(cible, false)
                .unwrap_err()
                .contains("0 déclarations")
        );
        let mut usages = Dictionary::new();
        usages.insert("CFBundleName".into(), Value::String("Exemple".into()));
        for i in 1..=15 {
            usages.insert(
                format!("NS{i}UsageDescription"),
                Value::String("test".into()),
            );
        }
        Value::Dictionary(usages.clone())
            .to_file_xml(&info)
            .unwrap();
        assert!(
            verifier(cible, false)
                .unwrap_err()
                .contains("15 déclarations")
        );
        usages.insert(
            "NSCameraUsageDescription".into(),
            Value::String("caméra".into()),
        );
        Value::Dictionary(usages).to_file_binary(&info).unwrap();
        verifier(cible, false).unwrap();
        assert!(verifier(cible, true).unwrap_err().contains("0 reçue"));
        let mut droits = Dictionary::new();
        droits.insert(
            "com.apple.developer.nfc.readersession.formats".into(),
            Value::Array(vec![]),
        );
        Value::Dictionary(droits.clone())
            .to_file_xml(&fichier)
            .unwrap();
        assert!(verifier(cible, true).unwrap_err().contains("1 reçue"));
        droits.insert("com.apple.developer.healthkit".into(), Value::Boolean(true));
        Value::Dictionary(droits).to_file_xml(&fichier).unwrap();
        verifier(cible, true).unwrap();
        assert_eq!(cles(&fichier).unwrap()[0], "com.apple.developer.healthkit");
    }

    #[test]
    fn rejette_les_plist_illisibles_et_les_racines_non_dictionnaires() {
        let temp = tempfile::tempdir().unwrap();
        let info = temp.path().join("Info.plist");
        fs::write(&info, [0xff, 0x00, 0x01]).unwrap();
        assert!(
            verifier(temp.path(), false)
                .unwrap_err()
                .contains("Info.plist")
        );
        Value::Array(vec![]).to_file_binary(&info).unwrap();
        assert!(
            verifier(temp.path(), false)
                .unwrap_err()
                .contains("dictionnaire")
        );
    }
}
