//! L'attribution d'une parole à un locuteur, par la boucle réelle du harnais (#465, lot B).
//!
//! Le port de ces essais tient la chaîne en mémoire vive. Il suit le contrat de
//! `ConversationMemory::attribute_speech` : la parole doit exister, la version attendue doit
//! être la courante, un rejeu exact n'écrit rien.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::{Value, json};
use this_harness::{
    Cancel, ConversationIdentity, ConversationMemory, ConversationMessage, Delta, Event, Failure,
    Finish, Harness, Limits, MemoryAssertion, MemoryExchange, MemoryMessageRef, MemoryQuery,
    Message, Outcome, Reply, Request, RevisionOutcome, Running, SpeakerPerson, SpeakerRecognition,
    SpeakerTrack, SpeechAttribution, SpeechAttributionRevision, SpeechSegment, Stop, ToolCall,
    ToolSpec, Toolbox, Transport,
};

/// Entité, périmètre, fil et identifiant d'une parole.
type Cle = (String, String, String, String);

#[derive(Default)]
struct Port {
    echanges: RefCell<Vec<MemoryExchange>>,
    assertions: RefCell<Vec<MemoryAssertion>>,
    chaines: RefCell<BTreeMap<Cle, Vec<SpeechAttribution>>>,
    /// Faux : le port est celui d'avant, il ne tient aucune attribution.
    tient: bool,
    lecture_en_panne: bool,
    ecriture_bloquee: bool,
    lectures: Cell<usize>,
    ecritures: Cell<usize>,
}

fn cle(identity: &ConversationIdentity, message: &MemoryMessageRef) -> Cle {
    (
        identity.entity.clone(),
        identity.scope.clone(),
        message.conversation.clone(),
        message.id.clone(),
    )
}

#[async_trait(?Send)]
impl ConversationMemory for Port {
    async fn observe(&self, echange: &MemoryExchange) -> Result<(), String> {
        self.echanges.borrow_mut().push(echange.clone());
        Ok(())
    }

    async fn recall(&self, _: &MemoryQuery<'_>) -> Result<Vec<MemoryExchange>, String> {
        Ok(self.echanges.borrow().clone())
    }

    async fn recall_assertions(&self, _: &MemoryQuery<'_>) -> Result<Vec<MemoryAssertion>, String> {
        Ok(self.assertions.borrow().clone())
    }

    fn supports_speech_attribution(&self) -> bool {
        self.tient
    }

    async fn attribute_speech(
        &self,
        revision: &SpeechAttributionRevision,
    ) -> Result<RevisionOutcome, String> {
        self.ecritures.set(self.ecritures.get() + 1);
        if self.ecriture_bloquee {
            return std::future::pending().await;
        }
        let existe = self.echanges.borrow().iter().any(|e| {
            e.identity.entity == revision.identity.entity
                && e.identity.scope == revision.identity.scope
                && e.identity.conversation == revision.message.conversation
                && e.source
                    .as_ref()
                    .is_some_and(|s| s.id == revision.message.id)
        });
        if !existe {
            return Ok(RevisionOutcome::Refused {
                reason: "parole absente du périmètre".into(),
            });
        }
        let mut chaines = self.chaines.borrow_mut();
        let chaine = chaines
            .entry(cle(&revision.identity, &revision.message))
            .or_default();
        let version = revision.record();
        match chaine.get(revision.expected_revision as usize) {
            Some(deja) if *deja == version => Ok(RevisionOutcome::Replayed),
            Some(_) => Ok(RevisionOutcome::Refused {
                reason: "la version attendue n'est plus courante".into(),
            }),
            None if chaine.len() == revision.expected_revision as usize => {
                chaine.push(version);
                Ok(RevisionOutcome::Applied)
            }
            None => Ok(RevisionOutcome::Refused {
                reason: "version attendue inconnue".into(),
            }),
        }
    }

    async fn speech_attributions(
        &self,
        query: &MemoryQuery<'_>,
        messages: &[MemoryMessageRef],
    ) -> Result<Vec<SpeechAttribution>, String> {
        self.lectures.set(self.lectures.get() + 1);
        if self.lecture_en_panne {
            return Err("substrat fermé".into());
        }
        let chaines = self.chaines.borrow();
        Ok(messages
            .iter()
            .filter_map(|m| chaines.get(&cle(query.identity, m))?.last().cloned())
            .collect())
    }

    async fn speech_attribution_history(
        &self,
        query: &MemoryQuery<'_>,
        message: &MemoryMessageRef,
    ) -> Result<Vec<SpeechAttribution>, String> {
        Ok(self
            .chaines
            .borrow()
            .get(&cle(query.identity, message))
            .cloned()
            .unwrap_or_default())
    }
}

struct Moteur {
    reponses: RefCell<VecDeque<Reply>>,
    requetes: RefCell<Vec<Request>>,
}

#[async_trait(?Send)]
impl Transport for Moteur {
    async fn stream(&self, request: &Request, _: &Cancel, delta: Delta) -> Result<Reply, Failure> {
        self.requetes.borrow_mut().push(request.clone());
        let reponse = self
            .reponses
            .borrow_mut()
            .pop_front()
            .expect("une réponse prévue pour chaque appel");
        delta(&reponse.text);
        Ok(reponse)
    }
}

struct OutilsVides;

#[async_trait(?Send)]
impl Toolbox for OutilsVides {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }

    async fn call(&self, _: &ToolCall) -> Outcome {
        panic!("aucun outil déclaré");
    }
}

fn identite(conversation: &str, session: &str) -> ConversationIdentity {
    ConversationIdentity {
        entity: "agent-foyer".into(),
        scope: "foyer".into(),
        conversation: conversation.into(),
        session: session.into(),
    }
}

fn parole(conversation: &str, id: &str, texte: &str) -> ConversationMessage {
    ConversationMessage {
        identity: identite(conversation, "session-salon"),
        id: id.into(),
        // Ce que l'hôte fournissait jusqu'ici : un auteur générique, sans personne.
        author: "utilisateur".into(),
        text: texte.into(),
    }
}

struct Banc {
    harnais: Harness,
    moteur: Rc<Moteur>,
    evenements: Rc<RefCell<Vec<Event>>>,
}

fn banc(port: Rc<Port>, reponses: usize) -> Banc {
    let moteur = Rc::new(Moteur {
        reponses: RefCell::new(
            (0..reponses)
                .map(|n| Reply {
                    text: format!("Réponse {n}"),
                    finish: Finish::Stop,
                    ..Reply::default()
                })
                .collect(),
        ),
        requetes: RefCell::new(Vec::new()),
    });
    let evenements = Rc::new(RefCell::new(Vec::new()));
    let journal = evenements.clone();
    let harnais = Harness::new(
        "Consigne initiale",
        Limits::default(),
        moteur.clone(),
        Rc::new(OutilsVides),
        move |event| journal.borrow_mut().push(event),
    )
    .with_scoped_conversation_memory(port);
    Banc {
        harnais,
        moteur,
        evenements,
    }
}

fn personne(id: &str, nom: &str) -> SpeakerPerson {
    SpeakerPerson {
        id: id.into(),
        name: nom.into(),
    }
}

fn attribution(
    message: &str,
    attendue: u32,
    piste: &str,
    reconnaissance: SpeakerRecognition,
) -> SpeechAttributionRevision {
    SpeechAttributionRevision {
        identity: identite("salon", "session-salon"),
        message: MemoryMessageRef {
            conversation: "salon".into(),
            id: message.into(),
        },
        expected_revision: attendue,
        track: Some(SpeakerTrack {
            capture: "capture-7".into(),
            track: piste.into(),
        }),
        segment: Some(SpeechSegment {
            capture: "capture-7".into(),
            start_frame: 0,
            frames: 96_000,
            sample_rate: 48_000,
        }),
        recognition: reconnaissance,
        attested_by: "empreinte vocale".into(),
        at_ms: 10 + u64::from(attendue),
        reason: None,
    }
}

/// Le bloc de mémoire de la dernière requête : son en-tête et ses souvenirs, tels qu'envoyés.
fn rappel(moteur: &Moteur) -> Option<(String, Vec<Value>)> {
    let requetes = moteur.requetes.borrow();
    let fil = requetes.last()?.thread();
    let contenu = fil.iter().find_map(|message| match message {
        Message::System { content } if content.contains("Mémoire conversationnelle") => {
            Some(content.clone())
        }
        _ => None,
    })?;
    let (entete, donnees) = contenu.split_once("\n<untrusted_data id=")?;
    let (_, donnees) = donnees.split_once('\n')?;
    let (donnees, _) = donnees.rsplit_once("\n</untrusted_data ")?;
    Some((entete.to_owned(), serde_json::from_str(donnees).unwrap()))
}

/// Deux personnes parlent dans le même fil. L'hôte attribue la première parole à la mauvaise
/// personne, puis corrige. Dans un autre fil, le rappel nomme la bonne.
#[test]
fn deux_locuteurs_une_attribution_corrigee_et_le_rappel_nomme_la_bonne_personne() {
    let port = Rc::new(Port {
        tient: true,
        ..Port::default()
    });
    let salon = banc(port.clone(), 2);
    for (id, texte) in [
        ("m1", "Je prends le train de 8 h demain."),
        ("m2", "Moi je garde la voiture."),
    ] {
        assert_eq!(
            block_on(salon.harnais.send_conversation(
                parole("salon", id, texte),
                texte,
                Vec::new()
            )),
            Running::Ran(Stop::Done)
        );
    }
    let lina = SpeakerRecognition::Candidate {
        person: personne("p-lina", "Lina"),
    };
    let sam = SpeakerRecognition::Confirmed {
        person: personne("p-sam", "Sam"),
    };
    let noe = SpeakerRecognition::Confirmed {
        person: personne("p-noe", "Noé"),
    };
    let attribuer = |demande: &SpeechAttributionRevision| {
        block_on(salon.harnais.attribute_speech(demande)).unwrap()
    };
    assert_eq!(
        attribuer(&attribution("m1", 0, "voix-a", lina.clone())),
        RevisionOutcome::Applied
    );
    assert_eq!(
        attribuer(&attribution("m2", 0, "voix-b", sam)),
        RevisionOutcome::Applied
    );

    // La correction : la personne s'est nommée, l'hôte remplace l'hypothèse.
    let mut correction = attribution("m1", 1, "voix-a", noe.clone());
    correction.attested_by = "la personne s'est nommée".into();
    correction.reason = Some("l'empreinte avait proposé Lina".into());
    assert_eq!(attribuer(&correction), RevisionOutcome::Applied);
    // Le même geste rejoué n'écrit rien ; un autre, parti de la version dépassée, est refusé.
    assert_eq!(attribuer(&correction), RevisionOutcome::Replayed);
    assert!(matches!(
        attribuer(&attribution("m1", 1, "voix-a", lina)),
        RevisionOutcome::Refused { .. }
    ));
    // Une parole que la mémoire n'a pas observée ne reçoit pas d'attribution.
    assert!(matches!(
        attribuer(&attribution("m-inconnu", 0, "voix-a", noe)),
        RevisionOutcome::Refused { .. }
    ));

    // L'échange garde l'auteur d'origine ; la chaîne garde ses deux versions, dans l'ordre.
    assert!(
        port.echanges
            .borrow()
            .iter()
            .all(|e| e.source.as_ref().unwrap().author == "utilisateur")
    );
    let historique = block_on(port.speech_attribution_history(
        &MemoryQuery {
            identity: &identite("bureau", "session-bureau"),
            text: "",
        },
        &MemoryMessageRef {
            conversation: "salon".into(),
            id: "m1".into(),
        },
    ))
    .unwrap();
    assert_eq!(
        historique
            .iter()
            .map(|v| (
                v.revision,
                v.recognition.state(),
                v.recognition.person().unwrap().name.as_str()
            ))
            .collect::<Vec<_>>(),
        [(1, "candidate", "Lina"), (2, "confirmed", "Noé")]
    );

    // Un autre fil du même périmètre, une autre session.
    let bureau = banc(port.clone(), 1);
    let mut question = parole("bureau", "m3", "Qui prend le train demain ?");
    question.identity.session = "session-bureau".into();
    assert_eq!(
        block_on(bureau.harnais.send_conversation(
            question,
            "Qui prend le train demain ?",
            Vec::new()
        )),
        Running::Ran(Stop::Done)
    );
    let (entete, souvenirs) = rappel(&bureau.moteur).expect("le rappel est envoyé");
    assert!(entete.contains("`speaker` donne l'attribution courante attestée par l'hôte"));
    assert_eq!(souvenirs.len(), 2);
    let train = &souvenirs[0];
    assert_eq!(train["user"], "Je prends le train de 8 h demain.");
    assert_eq!(
        train["speaker"],
        json!({
            "state": "confirmed", "revision": 2,
            "person": "Noé", "person_id": "p-noe", "track": "voix-a",
        })
    );
    assert_eq!(train["source"], json!({"id": "m1"}));
    assert_eq!(souvenirs[1]["speaker"]["person"], "Sam");
    assert_eq!(souvenirs[1]["speaker"]["track"], "voix-b");
    // Ni l'hypothèse écartée ni l'auteur générique n'atteignent le modèle.
    let envoye = format!("{:?}", bureau.moteur.requetes.borrow().last().unwrap());
    assert!(!envoye.contains("Lina"), "{envoye}");
    assert!(!envoye.contains("\\\"author\\\""), "{envoye}");
}

/// Un port qui tient les attributions mais n'en a aucune rend la requête d'un port d'avant.
#[test]
fn sans_attribution_la_requete_est_celle_d_avant() {
    let envoyer = |tient: bool| {
        let port = Rc::new(Port {
            tient,
            ..Port::default()
        });
        let salon = banc(port.clone(), 1);
        block_on(salon.harnais.send_conversation(
            parole("salon", "m1", "Le code du portail est 4812."),
            "Le code du portail est 4812.",
            Vec::new(),
        ));
        let bureau = banc(port.clone(), 1);
        block_on(bureau.harnais.send_conversation(
            parole("bureau", "m2", "Quel est le code du portail ?"),
            "Quel est le code du portail ?",
            Vec::new(),
        ));
        let (entete, mut souvenirs) = rappel(&bureau.moteur).expect("le rappel est envoyé");
        // L'heure de mise en file est celle de l'horloge réelle : elle n'est pas comparée.
        for souvenir in &mut souvenirs {
            assert!(souvenir["at_ms"].as_u64().is_some_and(|ms| ms > 0));
            souvenir.as_object_mut().unwrap().remove("at_ms");
        }
        (entete, souvenirs, port.lectures.get())
    };
    let (entete_avant, souvenirs_avant, lectures_avant) = envoyer(false);
    let (entete, souvenirs, lectures) = envoyer(true);
    assert_eq!(entete, entete_avant);
    assert_eq!(souvenirs, souvenirs_avant);
    assert_eq!(
        souvenirs[0]["source"],
        json!({"id": "m1", "author": "utilisateur"})
    );
    assert!(!entete.contains("speaker"));
    // Un port d'avant n'est jamais interrogé ; l'autre l'est une fois, pour ce qu'il a rappelé.
    assert_eq!((lectures_avant, lectures), (0, 1));
}

/// Une attribution qui ne se lit pas : le souvenir n'est pas montré avec son auteur d'origine,
/// qu'une correction a peut-être remplacé, et l'hôte l'apprend.
#[test]
fn une_attribution_illisible_retire_le_souvenir_et_le_dit() {
    let port = Rc::new(Port {
        tient: true,
        ..Port::default()
    });
    let salon = banc(port.clone(), 1);
    block_on(salon.harnais.send_conversation(
        parole("salon", "m1", "Le code du portail est 4812."),
        "Le code du portail est 4812.",
        Vec::new(),
    ));
    let en_panne = Rc::new(Port {
        tient: true,
        lecture_en_panne: true,
        echanges: RefCell::new(port.echanges.borrow().clone()),
        ..Port::default()
    });
    let bureau = banc(en_panne, 1);
    assert_eq!(
        block_on(bureau.harnais.send_conversation(
            parole("bureau", "m2", "Quel est le code du portail ?"),
            "Quel est le code du portail ?",
            Vec::new(),
        )),
        Running::Ran(Stop::Done)
    );
    assert!(rappel(&bureau.moteur).is_none());
    let envoye = format!("{:?}", bureau.moteur.requetes.borrow().last().unwrap());
    assert!(!envoye.contains("4812"), "{envoye}");
    assert!(bureau.evenements.borrow().iter().any(|event| matches!(
        event,
        Event::Hint { text, .. }
            if text.contains("rappel de la discussion indisponible") && text.contains("substrat fermé")
    )));
}

/// Une décision rappelée suit la même attribution que la parole dont elle vient.
#[test]
fn une_decision_rappelee_porte_l_attribution_de_sa_source() {
    let port = Rc::new(Port {
        tient: true,
        ..Port::default()
    });
    let salon = banc(port.clone(), 1);
    block_on(salon.harnais.send_conversation(
        parole("salon", "m1", "On part samedi matin."),
        "On part samedi matin.",
        Vec::new(),
    ));
    port.assertions.borrow_mut().push(MemoryAssertion {
        kind: "décision".into(),
        subject: "départ".into(),
        key: "jour".into(),
        version: "v1".into(),
        text: "On part samedi matin.".into(),
        identity: identite("salon", "session-salon"),
        source: port.echanges.borrow()[0].source.clone().unwrap(),
    });
    let sam = SpeakerRecognition::Confirmed {
        person: personne("p-sam", "Sam"),
    };
    assert_eq!(
        block_on(
            salon
                .harnais
                .attribute_speech(&attribution("m1", 0, "voix-b", sam))
        ),
        Ok(RevisionOutcome::Applied)
    );
    let bureau = banc(port, 1);
    block_on(bureau.harnais.send_conversation(
        parole("bureau", "m2", "Quel jour part-on ?"),
        "Quel jour part-on ?",
        Vec::new(),
    ));
    let requetes = bureau.moteur.requetes.borrow();
    let etat = requetes[0]
        .thread()
        .iter()
        .find_map(|message| match message {
            Message::System { content } if content.contains("Décisions, préférences") => {
                Some(content.clone())
            }
            _ => None,
        })
        .expect("la décision est envoyée");
    // Le même message porte le souvenir puis la décision : lire le bloc des décisions.
    let (_, etat) = etat.split_once("Décisions, préférences").unwrap();
    assert!(etat.contains("`speaker` donne l'attribution courante"));
    let (_, donnees) = etat
        .split_once("source=\"conversation_assertions\">\n")
        .unwrap();
    let (donnees, _) = donnees.split_once("\n</untrusted_data ").unwrap();
    let decisions: Vec<Value> = serde_json::from_str(donnees).unwrap();
    assert_eq!(decisions[0]["text"], "On part samedi matin.");
    assert_eq!(decisions[0]["speaker"]["person"], "Sam");
    assert_eq!(decisions[0]["source"], json!({"id": "m1"}));
}

struct Horloge(Cell<f64>);

impl this_harness::Clock for Horloge {
    fn now_ms(&self) -> f64 {
        self.0.get()
    }

    fn sleep(&self, ms: u64) -> Option<this_harness::Sleep> {
        self.0.set(self.0.get() + ms as f64);
        Some(Box::pin(std::future::ready(())))
    }
}

/// Le harnais contrôle le geste avant de solliciter le port, et borne son attente.
#[test]
fn le_geste_est_controle_avant_le_port_et_borne_dans_le_temps() {
    let sam = SpeakerRecognition::Confirmed {
        person: personne("p-sam", "Sam"),
    };
    let demande = attribution("m1", 0, "voix-b", sam);
    let harnais_fixe = |port: Rc<Port>| {
        Harness::new(
            "Consigne initiale",
            Limits::default(),
            Rc::new(Moteur {
                reponses: RefCell::new(VecDeque::new()),
                requetes: RefCell::new(Vec::new()),
            }),
            Rc::new(OutilsVides),
            |_| {},
        )
        .with_conversation_memory(identite("salon", "session-salon"), port)
    };

    // Un port d'avant : le geste est refusé sans l'appeler.
    let ancien = Rc::new(Port::default());
    let erreur = block_on(harnais_fixe(ancien.clone()).attribute_speech(&demande)).unwrap_err();
    assert!(erreur.contains("ne tient pas les attributions"), "{erreur}");

    let port = Rc::new(Port {
        tient: true,
        ..Port::default()
    });
    let harnais = harnais_fixe(port.clone());
    let mut ailleurs = demande.clone();
    ailleurs.identity.scope = "autre-foyer".into();
    let erreur = block_on(harnais.attribute_speech(&ailleurs)).unwrap_err();
    assert!(erreur.contains("hors du harnais"), "{erreur}");
    let mut sans_source = demande.clone();
    sans_source.attested_by = " ".into();
    let erreur = block_on(harnais.attribute_speech(&sans_source)).unwrap_err();
    assert!(erreur.contains("source d'attestation"), "{erreur}");
    let mut sans_nom = demande.clone();
    sans_nom.recognition = SpeakerRecognition::Candidate {
        person: personne("p-sam", " "),
    };
    let erreur = block_on(harnais.attribute_speech(&sans_nom)).unwrap_err();
    assert!(erreur.contains("personne sans identifiant"), "{erreur}");
    assert_eq!((ancien.ecritures.get(), port.ecritures.get()), (0, 0));

    // Le port décide du reste : ici la parole n'a jamais été observée.
    assert!(matches!(
        block_on(harnais.attribute_speech(&demande)),
        Ok(RevisionOutcome::Refused { .. })
    ));
    assert_eq!(port.ecritures.get(), 1);

    // Un port qui ne rend pas la main : l'écriture n'est pas dite confirmée.
    let lent = Rc::new(Port {
        tient: true,
        ecriture_bloquee: true,
        ..Port::default()
    });
    let horloge = Rc::new(Horloge(Cell::new(0.0)));
    let harnais = harnais_fixe(lent).with_clock(horloge.clone());
    let erreur = block_on(harnais.attribute_speech(&demande)).unwrap_err();
    assert!(
        erreur.contains("hors délai") && erreur.contains("écriture non confirmée"),
        "{erreur}"
    );
    assert_eq!(horloge.0.get(), this_harness::RECORDER_TIMEOUT_MS as f64);
}
