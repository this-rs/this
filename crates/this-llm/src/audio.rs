//! Un son qu'une personne joint à un message, décrit par sa SOURCE, pas par un transport.
//!
//! Même règle que [`ImagePart`](crate::ImagePart), et pour la même raison : une
//! description de provider voyage (elle est journalisée, affichée, sérialisée), donc
//! elle ne porte pas les octets. Trois sources, parce que trois endroits tiennent un
//! son :
//!
//! - [`AudioSource::Base64`]: les octets eux-mêmes, déjà encodés. Ce qu'un
//!   `input_audio` OpenAI-compatible envoie (`{"data": "data:audio/wav;base64,…"}`).
//! - [`AudioSource::Url`]: une adresse que le moteur lit lui-même.
//! - [`AudioSource::Ref`]: un nom que seul l'HÔTE sait résoudre (un identifiant de
//!   blob, une empreinte). Il existe pour que le son traverse **une fois** : un
//!   segment de dix secondes rejoué à chaque tour d'une boucle d'outils est
//!   exactement ce qu'on refuse. Une référence qui atteint l'engine non résolue est
//!   refusée là-bas, jamais envoyée et jamais retirée en silence.

use std::fmt;

/// Un son d'un message.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AudioPart {
    /// `audio/wav`, `audio/pcm`, `audio/mpeg`, `audio/ogg`… L'engine s'en sert pour
    /// lire un payload base64 ; il ne le devine pas.
    pub mime: String,
    pub source: AudioSource,
    /// Ce qu'une personne a appelé ce son (un nom de segment, un fichier). Permet à
    /// un hôte de dire LEQUEL manque, au lieu de « un audio ».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Durée en millisecondes, quand l'oreille la connaît.
    ///
    /// C'est la seule grandeur qu'un son porte et qu'une image ne porte pas : elle
    /// borne le coût et permet à l'hôte de refuser un segment trop long **avant** de
    /// l'envoyer. `None` veut dire « pas mesurée », jamais « zéro ».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u32>,
}

/// Où sont les octets d'un son.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioSource {
    /// Les octets, base64-encodés (alphabet standard, complété).
    Base64(String),
    /// Une adresse que le moteur lit lui-même.
    Url(String),
    /// Un nom que seul l'hôte résout (par exemple l'identifiant d'un blob).
    Ref(String),
}

impl AudioPart {
    pub fn new(mime: impl Into<String>, source: AudioSource) -> Self {
        Self {
            mime: mime.into(),
            source,
            name: None,
            duration_ms: None,
        }
    }

    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// La durée du segment, mesurée par celui qui l'a produit.
    pub fn lasting(mut self, duration_ms: u32) -> Self {
        self.duration_ms = Some(duration_ms);
        self
    }

    /// Le nom à montrer, ou un mot neutre quand il n'y en a pas.
    pub fn label(&self) -> &str {
        self.name.as_deref().unwrap_or("audio")
    }
}

// Un payload base64 fait des mégaoctets : un `{:?}` de message ne doit pas l'imprimer.
impl fmt::Debug for AudioSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Base64(data) => write!(formatter, "Base64(<{} bytes>)", data.len()),
            Self::Url(url) if url.starts_with("data:") => {
                write!(formatter, "Url(<data: {} bytes>)", url.len())
            }
            Self::Url(url) => write!(formatter, "Url({url:?})"),
            Self::Ref(name) => write!(formatter, "Ref({name:?})"),
        }
    }
}

impl fmt::Debug for AudioPart {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AudioPart")
            .field("mime", &self.mime)
            .field("source", &self.source)
            .field("name", &self.name)
            .field("duration_ms", &self.duration_ms)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_payload_n_est_jamais_imprime_en_entier() {
        let part = AudioPart::new("audio/wav", AudioSource::Base64("A".repeat(40_000)));
        let printed = format!("{part:?}");
        assert!(printed.len() < 200, "{printed}");
        assert!(printed.contains("40000 bytes"));
    }

    /// Une durée absente n'est pas une durée nulle : elle ne s'écrit pas.
    #[test]
    fn une_duree_non_mesuree_ne_s_ecrit_pas() {
        let part = AudioPart::new("audio/wav", AudioSource::Ref("seg-1".into()));
        let json = serde_json::to_string(&part).unwrap();
        assert!(!json.contains("duration_ms"), "{json}");
        let back: AudioPart = serde_json::from_str(&json).unwrap();
        assert_eq!(back, part);
    }

    #[test]
    fn une_duree_mesuree_survit_a_un_aller_retour() {
        let part = AudioPart::new("audio/wav", AudioSource::Base64("AAAA".into()))
            .named("phrase 3")
            .lasting(2_400);
        let json = serde_json::to_string(&part).unwrap();
        let back: AudioPart = serde_json::from_str(&json).unwrap();
        assert_eq!(back, part);
        assert_eq!(back.label(), "phrase 3");
        assert_eq!(back.duration_ms, Some(2_400));
    }
}
