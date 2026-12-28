//! À qui attribuer une parole : un contrat versionné, distinct du rôle et de l'auteur d'origine.
//!
//! Quatre choses que la mémoire ne confond plus :
//!
//! - le **rôle** dans la conversation, porté par l'échange lui-même
//!   ([`crate::MemoryExchange::user`] et `assistant`) : une attribution ne le change jamais ;
//! - la **piste** ([`SpeakerTrack`]) : une voix distinguée dans une capture, sans nom ;
//! - la **personne** durable ([`SpeakerPerson`]), que l'hôte connaît dans ce périmètre ;
//! - le **degré de reconnaissance** ([`SpeakerRecognition`]) : inconnue, candidate, confirmée.
//!
//! L'auteur fourni avec le message ([`crate::ConversationMessageSource::author`]) reste tel
//! qu'il a été observé. Une attribution s'ajoute à côté, en chaîne de versions : une révision
//! ajoute une version, elle n'en réécrit aucune.
//!
//! L'hôte atteste la personne depuis ses propres sources. Ni le modèle ni le texte d'un
//! message ne produisent une attribution. La personne attribuée n'est pas l'identité qui
//! écrit dans la mémoire ([`crate::ConversationIdentity`]) et ne donne aucune permission.

use serde::{Deserialize, Serialize};

use crate::{ConversationIdentity, MemoryMessageRef};

/// Version du contrat écrite dans chaque attribution.
pub const SPEECH_ATTRIBUTION_CONTRACT: u32 = 1;

/// Longueur maximale (caractères) d'un identifiant opaque : capture, piste, personne.
pub const SPEECH_ID_MAX: usize = 256;
/// Longueur maximale (caractères) du nom affiché d'une personne.
pub const SPEAKER_NAME_MAX: usize = 120;
/// Longueur maximale (caractères) de la source d'attestation et du motif d'une révision.
pub const SPEECH_NOTE_MAX: usize = 400;

/// Une voix distinguée dans une capture. Deux pistes d'une même capture sont deux voix ;
/// la piste ne dit pas qui parle et ne vaut pas d'une capture à l'autre.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpeakerTrack {
    /// La capture : le jeton de session du flux micro, ou l'identifiant de capture iOS.
    pub capture: String,
    /// L'étiquette de la voix dans cette capture.
    pub track: String,
}

/// Le morceau de capture d'où vient la parole, en positions d'échantillons de cette capture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeechSegment {
    pub capture: String,
    pub start_frame: u64,
    pub frames: u64,
    pub sample_rate: u32,
}

/// Une personne durable, telle que l'hôte la connaît dans ce périmètre.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeakerPerson {
    /// Identifiant stable chez l'hôte. Deux personnes de même nom ont deux identifiants.
    pub id: String,
    /// Nom affiché.
    pub name: String,
}

/// Ce que l'hôte sait de la personne qui parle.
///
/// Un état écrit par une version future se lit [`SpeakerRecognition::Unknown`] : une
/// reconnaissance que ce lecteur ne comprend pas ne vaut jamais une personne confirmée.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SpeakerRecognition {
    /// Une hypothèse de l'hôte, non confirmée.
    Candidate { person: SpeakerPerson },
    /// Une personne confirmée par une source de l'hôte.
    Confirmed { person: SpeakerPerson },
    /// Personne non identifiée. C'est un état dit, pas un défaut silencieux.
    #[serde(other)]
    Unknown,
}

impl SpeakerRecognition {
    /// La personne, candidate ou confirmée.
    pub fn person(&self) -> Option<&SpeakerPerson> {
        match self {
            Self::Candidate { person } | Self::Confirmed { person } => Some(person),
            Self::Unknown => None,
        }
    }

    /// Le mot écrit dans le rappel : `unknown`, `candidate` ou `confirmed`.
    pub fn state(&self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Candidate { .. } => "candidate",
            Self::Confirmed { .. } => "confirmed",
        }
    }
}

/// Une version de l'attribution d'une parole source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeechAttribution {
    /// [`SPEECH_ATTRIBUTION_CONTRACT`] au moment de l'écriture.
    pub contract: u32,
    /// L'identité qui a écrit cette version. Son entité et son périmètre sont ceux du message.
    pub identity: ConversationIdentity,
    /// La parole attribuée.
    pub message: MemoryMessageRef,
    /// Rang dans la chaîne : 1 pour la première attribution, puis un de plus par révision.
    pub revision: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<SpeakerTrack>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segment: Option<SpeechSegment>,
    pub recognition: SpeakerRecognition,
    /// La source de l'hôte qui atteste : une empreinte vocale, un geste de la personne…
    pub attested_by: String,
    /// Horloge de l'hôte.
    pub at_ms: u64,
    /// Pourquoi cette version remplace la précédente.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// La révision demandée par l'hôte : la première attribution d'une parole, ou sa correction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeechAttributionRevision {
    pub identity: ConversationIdentity,
    pub message: MemoryMessageRef,
    /// Le rang que l'hôte tient pour courant : 0 pour une première attribution. Si une autre
    /// révision est passée entre-temps, celle-ci est refusée au lieu d'écraser l'autre.
    pub expected_revision: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<SpeakerTrack>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segment: Option<SpeechSegment>,
    pub recognition: SpeakerRecognition,
    pub attested_by: String,
    pub at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl SpeechAttributionRevision {
    /// Ce qu'un port doit refuser avant d'écrire. Le même contrôle pour tous les ports.
    pub fn validate(&self) -> Result<(), &'static str> {
        let id = |value: &str| !value.trim().is_empty() && value.chars().count() <= SPEECH_ID_MAX;
        let note =
            |value: &str| !value.trim().is_empty() && value.chars().count() <= SPEECH_NOTE_MAX;
        if ![
            &self.identity.entity,
            &self.identity.scope,
            &self.identity.conversation,
            &self.identity.session,
            &self.message.conversation,
            &self.message.id,
        ]
        .into_iter()
        .all(|value| id(value))
        {
            return Err("attribution : identité ou référence de message invalide");
        }
        if self.expected_revision == u32::MAX {
            return Err("attribution : rang attendu hors bornes");
        }
        if !note(&self.attested_by) {
            return Err("attribution : source d'attestation absente ou trop longue");
        }
        if self.reason.as_deref().is_some_and(|reason| !note(reason)) {
            return Err("attribution : motif vide ou trop long");
        }
        if let Some(track) = &self.track
            && !(id(&track.capture) && id(&track.track))
        {
            return Err("attribution : piste invalide");
        }
        if let Some(segment) = &self.segment {
            if !id(&segment.capture) || segment.frames == 0 || segment.sample_rate == 0 {
                return Err("attribution : segment invalide");
            }
            if segment.start_frame.checked_add(segment.frames).is_none() {
                return Err("attribution : segment hors bornes");
            }
            if self
                .track
                .as_ref()
                .is_some_and(|track| track.capture != segment.capture)
            {
                return Err("attribution : la piste et le segment ne sont pas de la même capture");
            }
        }
        if let Some(person) = self.recognition.person()
            && !(id(&person.id)
                && !person.name.trim().is_empty()
                && person.name.chars().count() <= SPEAKER_NAME_MAX)
        {
            return Err("attribution : personne sans identifiant ou sans nom");
        }
        Ok(())
    }

    /// La version que cette révision ajoute à la chaîne, si elle est acceptée.
    pub fn record(&self) -> SpeechAttribution {
        SpeechAttribution {
            contract: SPEECH_ATTRIBUTION_CONTRACT,
            identity: self.identity.clone(),
            message: self.message.clone(),
            revision: self.expected_revision.saturating_add(1),
            track: self.track.clone(),
            segment: self.segment.clone(),
            recognition: self.recognition.clone(),
            attested_by: self.attested_by.clone(),
            at_ms: self.at_ms,
            reason: self.reason.clone(),
        }
    }
}

/// Ce que le rappel montre au modèle à la place de l'auteur d'origine.
///
/// Les textes viennent de l'hôte : ils sont bornés ici aussi, pour un port qui rendrait une
/// version qu'il n'a pas contrôlée.
pub(crate) fn speaker_json(attribution: &SpeechAttribution, compact: bool) -> serde_json::Value {
    let clip = |text: &str, max: usize| text.chars().take(max).collect::<String>();
    let mut speaker = serde_json::json!({
        "state": attribution.recognition.state(),
        "revision": attribution.revision,
    });
    if let Some(person) = attribution.recognition.person() {
        speaker["person"] = clip(&person.name, SPEAKER_NAME_MAX).into();
        if !compact {
            speaker["person_id"] = clip(&person.id, SPEECH_ID_MAX).into();
        }
    }
    if let Some(track) = &attribution.track {
        speaker["track"] = clip(&track.track, SPEECH_ID_MAX).into();
    }
    speaker
}

/// La phrase ajoutée à l'en-tête du rappel quand au moins une source porte une attribution.
pub(crate) const SPEAKER_NOTE: &str = " `speaker` donne l'attribution courante attestée par l'hôte et remplace `source.author` : \
     `confirmed` désigne une personne reconnue, `candidate` une hypothèse à ne pas tenir pour acquise, \
     `unknown` une personne non identifiée ; `track` distingue des voix d'une même capture sans les nommer. \
     Pour une même source, la `revision` la plus élevée remplace les autres.";

#[cfg(test)]
mod tests {
    use super::*;

    fn revision() -> SpeechAttributionRevision {
        SpeechAttributionRevision {
            identity: ConversationIdentity {
                entity: "agent".into(),
                scope: "foyer".into(),
                conversation: "salon".into(),
                session: "s1".into(),
            },
            message: MemoryMessageRef {
                conversation: "salon".into(),
                id: "m1".into(),
            },
            expected_revision: 0,
            track: Some(SpeakerTrack {
                capture: "capture-1".into(),
                track: "voix-a".into(),
            }),
            segment: Some(SpeechSegment {
                capture: "capture-1".into(),
                start_frame: 48_000,
                frames: 96_000,
                sample_rate: 48_000,
            }),
            recognition: SpeakerRecognition::Candidate {
                person: SpeakerPerson {
                    id: "p-lina".into(),
                    name: "Lina".into(),
                },
            },
            attested_by: "empreinte vocale".into(),
            at_ms: 1_000,
            reason: None,
        }
    }

    #[test]
    fn une_revision_bien_formee_donne_la_version_suivante() {
        let demande = revision();
        assert_eq!(demande.validate(), Ok(()));
        let version = demande.record();
        assert_eq!(version.contract, SPEECH_ATTRIBUTION_CONTRACT);
        assert_eq!(version.revision, 1);
        let mut correction = demande.clone();
        correction.expected_revision = 4;
        assert_eq!(correction.record().revision, 5);
    }

    #[test]
    fn chaque_champ_mal_forme_est_refuse_avec_son_motif() {
        type Abimer = Box<dyn Fn(&mut SpeechAttributionRevision)>;
        let cas: Vec<(&str, Abimer)> = vec![
            ("identité", Box::new(|r| r.identity.scope = " ".into())),
            ("identité", Box::new(|r| r.message.id.clear())),
            (
                "identité",
                Box::new(|r| r.message.conversation = "x".repeat(SPEECH_ID_MAX + 1)),
            ),
            ("rang", Box::new(|r| r.expected_revision = u32::MAX)),
            ("attestation", Box::new(|r| r.attested_by.clear())),
            ("motif", Box::new(|r| r.reason = Some("  ".into()))),
            (
                "motif",
                Box::new(|r| r.reason = Some("x".repeat(SPEECH_NOTE_MAX + 1))),
            ),
            (
                "piste",
                Box::new(|r| r.track.as_mut().unwrap().track.clear()),
            ),
            (
                "segment",
                Box::new(|r| r.segment.as_mut().unwrap().frames = 0),
            ),
            (
                "segment",
                Box::new(|r| r.segment.as_mut().unwrap().sample_rate = 0),
            ),
            (
                "hors bornes",
                Box::new(|r| r.segment.as_mut().unwrap().start_frame = u64::MAX),
            ),
            (
                "même capture",
                Box::new(|r| r.segment.as_mut().unwrap().capture = "capture-2".into()),
            ),
            (
                "personne",
                Box::new(|r| {
                    r.recognition = SpeakerRecognition::Confirmed {
                        person: SpeakerPerson {
                            id: String::new(),
                            name: "Lina".into(),
                        },
                    }
                }),
            ),
            (
                "personne",
                Box::new(|r| {
                    r.recognition = SpeakerRecognition::Candidate {
                        person: SpeakerPerson {
                            id: "p-lina".into(),
                            name: "x".repeat(SPEAKER_NAME_MAX + 1),
                        },
                    }
                }),
            ),
        ];
        for (mot, abimer) in cas {
            let mut demande = revision();
            abimer(&mut demande);
            let motif = demande.validate().expect_err(mot);
            let attendu = match mot {
                "rang" => "rang attendu",
                "attestation" => "source d'attestation",
                autre => autre,
            };
            assert!(motif.contains(attendu), "{mot} : {motif}");
        }
        // Une personne inconnue n'a besoin ni de piste ni de segment.
        let mut inconnue = revision();
        inconnue.track = None;
        inconnue.segment = None;
        inconnue.recognition = SpeakerRecognition::Unknown;
        assert_eq!(inconnue.validate(), Ok(()));
    }

    #[test]
    fn un_etat_futur_se_lit_inconnu_et_jamais_confirme() {
        let lue: SpeakerRecognition = serde_json::from_value(serde_json::json!({
            "state": "confirmed_by_two_sources",
            "person": {"id": "p-lina", "name": "Lina"},
        }))
        .unwrap();
        assert_eq!(lue, SpeakerRecognition::Unknown);
        assert_eq!(lue.person(), None);

        let version = revision().record();
        let relue: SpeechAttribution =
            serde_json::from_str(&serde_json::to_string(&version).unwrap()).unwrap();
        assert_eq!(relue, version);
        assert_eq!(
            serde_json::to_value(&version.recognition).unwrap(),
            serde_json::json!({"state": "candidate", "person": {"id": "p-lina", "name": "Lina"}})
        );
    }

    #[test]
    fn le_rappel_montre_l_etat_le_nom_et_la_piste_sans_identifiant_en_mode_compact() {
        let version = revision().record();
        assert_eq!(
            speaker_json(&version, false),
            serde_json::json!({
                "state": "candidate", "revision": 1,
                "person": "Lina", "person_id": "p-lina", "track": "voix-a",
            })
        );
        assert_eq!(
            speaker_json(&version, true),
            serde_json::json!({"state": "candidate", "revision": 1, "person": "Lina", "track": "voix-a"})
        );
        let mut inconnue = version.clone();
        inconnue.recognition = SpeakerRecognition::Unknown;
        inconnue.track = None;
        assert_eq!(
            speaker_json(&inconnue, false),
            serde_json::json!({"state": "unknown", "revision": 1})
        );
        // Un port qui rendrait un nom non contrôlé : le rappel le borne quand même.
        let mut longue = version;
        longue.recognition = SpeakerRecognition::Confirmed {
            person: SpeakerPerson {
                id: "p".into(),
                name: "x".repeat(SPEAKER_NAME_MAX * 3),
            },
        };
        let nom = speaker_json(&longue, true)["person"]
            .as_str()
            .unwrap()
            .chars()
            .count();
        assert_eq!(nom, SPEAKER_NAME_MAX);
    }
}
