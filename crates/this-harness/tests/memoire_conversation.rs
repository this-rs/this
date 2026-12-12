//! La mémoire est une source du harnais, indépendante de la coquille.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use async_trait::async_trait;
use futures::executor::block_on;
use this_harness::{
    Cancel, ConversationIdentity, ConversationMemory, ConversationMessage,
    ConversationMessageSource, Delta, Event, Failure, Finish, Harness, Limits, MemoryAssertion,
    MemoryExchange, MemoryFeedback, MemoryFeedbackKind, MemoryMessageRef, MemoryQuery, Message,
    Outcome, Reply, Request, Running, Stop, ToolCall, ToolSpec, Toolbox, Transport,
};

#[derive(Default)]
struct Memoire {
    echanges: RefCell<Vec<MemoryExchange>>,
    requetes: RefCell<Vec<(ConversationIdentity, String)>>,
    assertions: Vec<MemoryAssertion>,
    historique_bloque: bool,
    retours: RefCell<Vec<MemoryFeedback>>,
    retour_bloque: bool,
}

#[async_trait(?Send)]
impl ConversationMemory for Memoire {
    async fn observe(&self, echange: &MemoryExchange) -> Result<(), String> {
        self.echanges.borrow_mut().push(echange.clone());
        Ok(())
    }

    async fn recall(&self, requete: &MemoryQuery<'_>) -> Result<Vec<MemoryExchange>, String> {
        let identite = requete.identity;
        self.requetes
            .borrow_mut()
            .push((identite.clone(), requete.text.to_owned()));
        if self.historique_bloque {
            return std::future::pending().await;
        }
        // L'adaptateur de test renvoie aussi les autres périmètres pour vérifier
        // que le harnais les écarte avant d'envoyer la requête.
        Ok(self.echanges.borrow().clone())
    }

    async fn recall_assertions(&self, _: &MemoryQuery<'_>) -> Result<Vec<MemoryAssertion>, String> {
        Ok(self.assertions.clone())
    }

    async fn feedback(&self, retour: &MemoryFeedback) -> Result<(), String> {
        self.retours.borrow_mut().push(retour.clone());
        if self.retour_bloque {
            return std::future::pending().await;
        }
        Ok(())
    }
}

struct Moteur {
    reponses: RefCell<VecDeque<Reply>>,
    requetes: RefCell<Vec<Request>>,
    annuler: bool,
}

#[async_trait(?Send)]
impl Transport for Moteur {
    async fn stream(
        &self,
        request: &Request,
        cancel: &Cancel,
        delta: Delta,
    ) -> Result<Reply, Failure> {
        self.requetes.borrow_mut().push(request.clone());
        let reponse = self
            .reponses
            .borrow_mut()
            .pop_front()
            .expect("une réponse prévue pour chaque appel");
        delta(&reponse.text);
        if self.annuler {
            cancel.cancel();
        }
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
        entity: "agent-recette".into(),
        scope: "dossier-recette".into(),
        conversation: conversation.into(),
        session: session.into(),
    }
}

fn reponse(texte: &str, fin: Finish) -> Reply {
    Reply {
        text: texte.into(),
        finish: fin,
        ..Reply::default()
    }
}

fn lire_rappel(rappel: &str) -> Vec<MemoryExchange> {
    let (_, donnees) = rappel
        .split_once("\n<untrusted_data id=")
        .expect("le rappel doit être présenté comme une donnée");
    let (entete, donnees) = donnees.split_once('\n').unwrap();
    assert!(entete.contains("source=\"conversation_memory\""));
    let (donnees, _) = donnees.rsplit_once("\n</untrusted_data ").unwrap();
    serde_json::from_str(donnees).unwrap()
}

fn harnais(
    identite: ConversationIdentity,
    memoire: Rc<Memoire>,
    reponses: Vec<Reply>,
    annuler: bool,
) -> (Harness, Rc<Moteur>) {
    let moteur = Rc::new(Moteur {
        reponses: RefCell::new(reponses.into()),
        requetes: RefCell::new(Vec::new()),
        annuler,
    });
    let harnais = Harness::new(
        "Consigne initiale",
        Limits::default(),
        moteur.clone(),
        Rc::new(OutilsVides),
        |_| {},
    )
    .with_conversation_memory(identite, memoire);
    (harnais, moteur)
}

#[test]
fn un_echange_capture_par_send_revient_avec_sa_source_dans_une_autre_conversation() {
    const PREMIERE_DEMANDE: &str = "Le sésame du grenier est le mot « fougère ».";
    const PREMIERE_REPONSE: &str = "Je retiens ce renseignement.";
    const NOUVELLE_DEMANDE: &str = "Quel code ouvre le local ?";
    let memoire = Rc::new(Memoire::default());
    let (origine, _) = harnais(
        identite("conversation-source", "session-source"),
        memoire.clone(),
        vec![reponse(PREMIERE_REPONSE, Finish::Stop)],
        false,
    );
    assert_eq!(
        block_on(origine.send(PREMIERE_DEMANDE)),
        Running::Ran(Stop::Done)
    );
    let source = {
        let echanges = memoire.echanges.borrow();
        assert_eq!(echanges.len(), 1);
        let echange = &echanges[0];
        assert_eq!(
            echange.identity,
            identite("conversation-source", "session-source")
        );
        assert!(
            echange.at_ms > 0,
            "l'entrée porte son heure de mise en file"
        );
        assert_eq!(echange.user, PREMIERE_DEMANDE);
        assert_eq!(echange.assistant.as_deref(), Some(PREMIERE_REPONSE));
        assert_eq!(echange.stop, Stop::Done);
        echange.clone()
    };

    let (destination, moteur) = harnais(
        identite("conversation-cible", "session-cible"),
        memoire.clone(),
        vec![reponse("Je l’ai retrouvé.", Finish::Stop)],
        false,
    );
    assert_eq!(
        block_on(destination.send(NOUVELLE_DEMANDE)),
        Running::Ran(Stop::Done)
    );
    let requetes = moteur.requetes.borrow();
    assert_eq!(requetes.len(), 1);
    let fil = requetes[0].thread();
    assert_eq!(fil.len(), 3, "{fil:?}");
    let Message::System { content: rappel } = &fil[1] else {
        panic!("le souvenir est un contexte éphémère : {fil:?}");
    };
    assert_eq!(lire_rappel(rappel), vec![source]);
    assert_eq!(fil[2], Message::user(NOUVELLE_DEMANDE));
    assert_eq!(
        destination.snapshot().transcript,
        vec![
            Message::user(NOUVELLE_DEMANDE),
            Message::assistant("Je l’ai retrouvé.")
        ]
    );
    assert_eq!(
        memoire.requetes.borrow().last().unwrap(),
        &(
            identite("conversation-cible", "session-cible"),
            NOUVELLE_DEMANDE.to_owned()
        )
    );
    assert_eq!(memoire.echanges.borrow().len(), 2);
    assert!(memoire.retours.borrow().is_empty());
}

#[test]
fn un_historique_seme_ou_restaure_n_est_pas_observe_de_nouveau() {
    let memoire = Rc::new(Memoire::default());
    let (harnais, _) = harnais(
        identite("conversation-reprise", "session-reprise"),
        memoire.clone(),
        vec![reponse("Nouvelle réponse", Finish::Stop)],
        false,
    );
    let historique = vec![
        Message::user("Ancienne demande"),
        Message::assistant("Ancienne réponse"),
        Message::hint("Relance interne"),
    ];
    harnais.seed(historique.clone());
    let sauvegarde = harnais.snapshot();
    harnais.seed(Vec::new());
    harnais.restore(sauvegarde.clone());
    assert_eq!(harnais.transcript(), historique);
    harnais.seed(Vec::new());
    harnais.restore_trusted(sauvegarde);
    assert_eq!(harnais.transcript(), historique);
    assert!(memoire.echanges.borrow().is_empty());
    assert!(memoire.requetes.borrow().is_empty());

    block_on(harnais.send("Nouvelle demande"));
    let echanges = memoire.echanges.borrow();
    assert_eq!(echanges.len(), 1);
    assert_eq!(echanges[0].user, "Nouvelle demande");
    assert_eq!(echanges[0].assistant.as_deref(), Some("Nouvelle réponse"));
    assert_eq!(memoire.requetes.borrow()[0].1, "Nouvelle demande");
}

#[test]
fn une_entree_en_file_importee_est_executee_sans_interroger_ni_nourrir_la_memoire() {
    let memoire = Rc::new(Memoire::default());
    let (origine, _) = harnais(
        identite("conversation-import", "session-import"),
        memoire.clone(),
        vec![],
        false,
    );
    origine.handle().enqueue("Question importée");
    let (destination, moteur) = harnais(
        identite("conversation-cible", "session-cible"),
        memoire.clone(),
        vec![
            reponse("Réponse à l’entrée importée", Finish::Stop),
            reponse("Réponse à la personne", Finish::Stop),
        ],
        false,
    );
    destination.restore(origine.snapshot());
    assert_eq!(block_on(destination.resume()), Some(Stop::Done));
    assert_eq!(
        moteur.requetes.borrow()[0]
            .thread()
            .last()
            .map(Message::text),
        Some("Question importée")
    );
    assert!(memoire.requetes.borrow().is_empty());
    assert!(memoire.echanges.borrow().is_empty());

    assert_eq!(
        block_on(destination.send("Question entrée en direct")),
        Running::Ran(Stop::Done)
    );
    let echanges = memoire.echanges.borrow();
    assert_eq!(echanges.len(), 1);
    assert_eq!(echanges[0].user, "Question entrée en direct");
    let requetes = memoire.requetes.borrow();
    assert_eq!(requetes.len(), 1);
    assert_eq!(requetes[0].1, "Question entrée en direct");
}

#[test]
fn les_paroles_sans_fin_confirmee_ne_sont_pas_apprises_comme_completes() {
    for (fin, annuler) in [
        (Finish::Length, false),
        (Finish::Aborted, false),
        (Finish::Open, false),
        (Finish::Stop, true),
    ] {
        let memoire = Rc::new(Memoire::default());
        let (harnais, _) = harnais(
            identite("conversation-interrompue", "session-interrompue"),
            memoire.clone(),
            vec![reponse("Une parole partielle", fin)],
            annuler,
        );
        let arret = block_on(harnais.send("Que s’est-il passé ?"));
        match (fin, annuler) {
            (_, true) => assert_eq!(arret, Running::Ran(Stop::Cancelled)),
            (Finish::Open, false) => assert_eq!(arret, Running::Ran(Stop::Done)),
            _ => assert!(matches!(arret, Running::Ran(Stop::Failed(_))), "{arret:?}"),
        }
        assert!(
            harnais
                .transcript()
                .contains(&Message::assistant("Une parole partielle"))
        );
        let echanges = memoire.echanges.borrow();
        assert_eq!(echanges.len(), 1);
        assert_eq!(echanges[0].user, "Que s’est-il passé ?");
        assert_eq!(echanges[0].assistant, None);
        assert_eq!(arret, Running::Ran(echanges[0].stop.clone()));
    }
}

/// La réponse contestée par la garde reste affichée et la relance n'y ajoute qu'une précision :
/// la mémoire garde les deux, sinon elle n'apprendrait que l'ajout.
#[test]
fn une_reponse_contestee_est_observee_avec_son_ajout() {
    let memoire = Rc::new(Memoire::default());
    let (harnais, moteur) = harnais(
        identite("conversation-garde", "session-garde"),
        memoire.clone(),
        vec![
            reponse("J'ai créé la fiche.", Finish::Stop),
            reponse("Précision : je ne l'ai pas fait.", Finish::Stop),
        ],
        false,
    );
    assert_eq!(
        block_on(harnais.send("Crée la fiche")),
        Running::Ran(Stop::Done)
    );
    assert_eq!(moteur.requetes.borrow().len(), 2);
    let echanges = memoire.echanges.borrow();
    assert_eq!(echanges.len(), 1);
    assert_eq!(
        echanges[0].assistant.as_deref(),
        Some("J'ai créé la fiche.\n\nPrécision : je ne l'ai pas fait.")
    );
}

#[test]
fn chaque_objectif_d_une_meme_file_est_observe_avec_son_id() {
    let memoire = Rc::new(Memoire::default());
    let (harnais, _) = harnais(
        identite("conversation-file", "session-file"),
        memoire.clone(),
        vec![
            reponse("Première réponse", Finish::Stop),
            reponse("Deuxième réponse", Finish::Stop),
        ],
        false,
    );
    let handle = harnais.handle();
    let premier = handle.enqueue("Première demande");
    let deuxieme = handle.enqueue("Deuxième demande");
    assert_eq!(block_on(harnais.resume()), Some(Stop::Done));
    let echanges = memoire.echanges.borrow();
    assert_eq!(
        echanges
            .iter()
            .map(|e| (e.input_id, e.user.as_str(), e.assistant.as_deref()))
            .collect::<Vec<_>>(),
        vec![
            (premier, "Première demande", Some("Première réponse")),
            (deuxieme, "Deuxième demande", Some("Deuxième réponse"))
        ]
    );
}

#[test]
fn les_paroles_reordonnees_conservent_leur_source_et_leur_perimetre() {
    let mut a = ConversationMessage {
        identity: identite("conversation-a", "session-courante"),
        id: "message-a".into(),
        author: "Camille".into(),
        text: "Question humaine A".into(),
    };
    let mut b = ConversationMessage {
        identity: identite("conversation-b", "session-courante"),
        id: "message-b".into(),
        author: "Sam".into(),
        text: "Question humaine B".into(),
    };
    b.identity.scope = "autre-dossier".into();
    let memoire = Rc::new(Memoire::default());
    let echange = |message: &ConversationMessage, id: &str, texte: &str| {
        let mut identity = message.identity.clone();
        identity.session = "session-ancienne".into();
        MemoryExchange {
            identity,
            input_id: 99,
            source: Some(ConversationMessageSource {
                id: id.into(),
                author: message.author.clone(),
            }),
            at_ms: 1,
            user: texte.into(),
            assistant: None,
            stop: Stop::Done,
        }
    };
    let ancien_a = echange(&a, "ancien-a", "Souvenir A");
    let ancien_b = echange(&b, "ancien-b", "Souvenir B");
    let meme_message = echange(&a, &a.id, "Rejeu de la question courante");
    let mut autre_entite = ancien_a.clone();
    autre_entite.identity.entity = "autre-agent".into();
    memoire.echanges.borrow_mut().extend([
        ancien_a.clone(),
        ancien_b.clone(),
        meme_message,
        autre_entite,
    ]);
    let moteur = Rc::new(Moteur {
        reponses: RefCell::new(
            [
                reponse("Réponse B", Finish::Stop),
                reponse("Réponse A", Finish::Stop),
                reponse("Réponse au module", Finish::Stop),
                reponse("Réponse C", Finish::Stop),
            ]
            .into(),
        ),
        requetes: RefCell::new(Vec::new()),
        annuler: false,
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
    .with_scoped_conversation_memory(memoire.clone());
    let historique_b = vec![
        Message::user("Demande du fil B à sa réouverture"),
        Message::Assistant {
            content: "Appel d'outil du fil B".into(),
            calls: vec![ToolCall {
                id: "outil-b".into(),
                name: "lire".into(),
                arguments: serde_json::json!({}),
            }],
        },
        Message::tool("outil-b", "Résultat propre au fil B"),
        Message::assistant("Réponse historique du fil B"),
    ];
    harnais.seed(historique_b.clone());
    let handle = harnais.handle();
    let a_id = handle.enqueue_conversation(a.clone(), "invite A initiale", Vec::new());
    let b_id = handle.enqueue_conversation(b.clone(), "Invite propre au fil B", Vec::new());
    a.text = "Question humaine A corrigée en file".into();
    assert!(handle.edit_conversation_pending(a_id, &a.text, "Invite propre au fil A"));
    assert!(handle.bump(b_id));
    handle.enqueue("Message d'un module");

    let mut c = ConversationMessage {
        id: "message-c".into(),
        text: "Question humaine C".into(),
        ..a.clone()
    };
    c.identity.session = "session-suivante".into();
    assert_eq!(
        block_on(harnais.send_conversation(c.clone(), "Invite C enrichie", Vec::new())),
        Running::Ran(Stop::Done)
    );

    let requetes = moteur.requetes.borrow();
    let rappels = |index: usize| {
        requetes[index]
            .thread()
            .iter()
            .filter_map(|message| match message {
                Message::System { content } if content.contains("conversation_memory") => {
                    Some(lire_rappel(content))
                }
                _ => None,
            })
            .flatten()
            .collect::<Vec<_>>()
    };
    assert_eq!(rappels(0), vec![ancien_b]);
    assert_eq!(rappels(1), vec![ancien_a]);
    assert!(
        rappels(2).is_empty(),
        "le module n'interroge pas la mémoire"
    );
    assert!(!rappels(3).is_empty());
    let fil_b = requetes[0].thread();
    assert!(fil_b.starts_with(&[Message::system("Consigne initiale")]));
    assert!(historique_b.iter().all(|message| fil_b.contains(message)));
    assert_eq!(
        fil_b.last().map(Message::text),
        Some("Invite propre au fil B")
    );
    for requete in &requetes[1..] {
        let fil = requete.thread();
        assert!(historique_b.iter().all(|message| !fil.contains(message)));
        assert_eq!(
            fil.iter()
                .filter(|message| matches!(message, Message::Tool { .. }))
                .count(),
            0
        );
        assert!(!fil.contains(&Message::user("Invite propre au fil B")));
        assert!(!fil.contains(&Message::assistant("Réponse B")));
    }
    assert_eq!(
        requetes[1].thread().last().map(Message::text),
        Some("Invite propre au fil A")
    );
    let fil_c = requetes[3].thread();
    for message in [
        Message::user("Invite propre au fil A"),
        Message::assistant("Réponse A"),
        Message::user("Message d'un module"),
        Message::assistant("Réponse au module"),
    ] {
        assert!(fil_c.contains(&message), "{fil_c:?}");
    }

    let lus = memoire.requetes.borrow();
    assert_eq!(
        *lus,
        vec![
            (b.identity.clone(), b.text.clone()),
            (a.identity.clone(), a.text.clone()),
            (c.identity.clone(), c.text.clone()),
        ]
    );
    let echanges = memoire.echanges.borrow();
    let nouveaux = &echanges[4..];
    assert_eq!(nouveaux.len(), 3);
    assert_eq!(nouveaux[0].input_id, b_id);
    assert_eq!(nouveaux[1].input_id, a_id);
    for (observe, attendu) in nouveaux.iter().zip([&b, &a, &c]) {
        assert_eq!(observe.identity, attendu.identity);
        assert_eq!(observe.user, attendu.text);
        assert_eq!(
            observe.source.as_ref().unwrap(),
            &ConversationMessageSource {
                id: attendu.id.clone(),
                author: attendu.author.clone(),
            }
        );
    }

    let evenements = evenements.borrow();
    let sources: Vec<_> = evenements
        .windows(2)
        .filter_map(|paire| match paire {
            [Event::ConversationUser { source }, Event::User { text }] => {
                Some((source, text.as_str()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        sources,
        vec![
            (&b, "Invite propre au fil B"),
            (&a, "Invite propre au fil A"),
            (&c, "Invite C enrichie"),
        ]
    );
}

#[test]
fn seed_et_restore_rattachent_le_fil_fourni_apres_une_discussion() {
    for restaurer in [false, true] {
        let memoire = Rc::new(Memoire::default());
        let (harnais, moteur) = harnais(
            identite("a", "session"),
            memoire.clone(),
            vec![
                reponse("Réponse du fil A", Finish::Stop),
                reponse("Réponse du fil B", Finish::Stop),
            ],
            false,
        );
        let harnais = harnais.with_scoped_conversation_memory(memoire);
        let source = |conversation: &str| ConversationMessage {
            identity: identite(conversation, "session"),
            id: format!("message-{conversation}"),
            author: "Camille".into(),
            text: format!("Parole du fil {conversation}"),
        };
        assert_eq!(
            block_on(harnais.send_conversation(source("a"), "Demande du fil A", Vec::new())),
            Running::Ran(Stop::Done)
        );
        let historique_b = vec![
            Message::user("Demande historique B"),
            Message::assistant("Réponse historique B"),
        ];
        if restaurer {
            let mut snapshot = harnais.snapshot();
            snapshot.transcript = historique_b.clone();
            harnais.restore(snapshot);
        } else {
            harnais.seed(historique_b.clone());
        }
        assert_eq!(
            block_on(harnais.send_conversation(source("b"), "Demande du fil B", Vec::new())),
            Running::Ran(Stop::Done)
        );
        let fil_b = moteur.requetes.borrow()[1].thread();
        assert!(historique_b.iter().all(|message| fil_b.contains(message)));
        assert!(!fil_b.contains(&Message::user("Demande du fil A")));
        assert!(!fil_b.contains(&Message::assistant("Réponse du fil A")));
    }
}

#[derive(Default)]
struct HorlogeTest(Cell<f64>);

impl this_harness::Clock for HorlogeTest {
    fn now_ms(&self) -> f64 {
        self.0.get()
    }

    fn sleep(&self, ms: u64) -> Option<this_harness::Sleep> {
        self.0.set(self.0.get() + ms as f64);
        Some(Box::pin(std::future::ready(())))
    }
}

fn retour_explicite(identity: ConversationIdentity) -> MemoryFeedback {
    MemoryFeedback {
        id: "geste-1".into(),
        identity,
        first: MemoryMessageRef {
            conversation: "fil-source".into(),
            id: "message-source".into(),
        },
        second: MemoryMessageRef {
            conversation: "fil-cible".into(),
            id: "message-cible".into(),
        },
        kind: MemoryFeedbackKind::Useful,
    }
}

#[test]
fn seul_le_retour_explicite_valide_atteint_le_port() {
    let identite_fixe = identite("fil-cible", "session-courante");
    let port = Rc::new(Memoire::default());
    let (harnais, _) = harnais(identite_fixe.clone(), port.clone(), vec![], false);
    let retour = retour_explicite(identite_fixe);

    let mut meme_source = retour.clone();
    meme_source.second = meme_source.first.clone();
    assert!(
        block_on(harnais.feedback_conversation(&meme_source))
            .unwrap_err()
            .contains("deux sources distinctes")
    );
    let mut autre_fil = retour.clone();
    autre_fil.identity.conversation = "fil-étranger".into();
    assert!(
        block_on(harnais.feedback_conversation(&autre_fil))
            .unwrap_err()
            .contains("hors du harnais")
    );
    assert!(port.retours.borrow().is_empty());

    assert_eq!(block_on(harnais.feedback_conversation(&retour)), Ok(()));
    let mut autre_session = retour.clone();
    autre_session.identity.session = "session-précédente".into();
    assert_eq!(
        block_on(harnais.feedback_conversation(&autre_session)),
        Ok(())
    );
    assert_eq!(*port.retours.borrow(), vec![retour.clone(), autre_session]);
    let json = serde_json::to_value(&retour).unwrap();
    assert_eq!(json["kind"], "useful");
    assert_eq!(
        serde_json::from_value::<MemoryFeedback>(json).unwrap(),
        retour
    );
    assert_eq!(
        serde_json::to_value(MemoryFeedbackKind::Rejected).unwrap(),
        "rejected"
    );
}

#[test]
fn le_retour_hors_delai_ne_confirme_pas_l_ecriture() {
    let identite_fixe = identite("fil-cible", "session-courante");
    let port = Rc::new(Memoire {
        retour_bloque: true,
        ..Memoire::default()
    });
    let (harnais, _) = harnais(identite_fixe.clone(), port.clone(), vec![], false);
    let horloge = Rc::new(HorlogeTest::default());
    let harnais = harnais.with_clock(horloge.clone());
    let retour = retour_explicite(identite_fixe);
    let erreur = block_on(harnais.feedback_conversation(&retour)).unwrap_err();
    assert!(erreur.contains("hors délai") && erreur.contains("écriture non confirmée"));
    assert_eq!(horloge.0.get(), this_harness::RECORDER_TIMEOUT_MS as f64);
    assert_eq!(*port.retours.borrow(), vec![retour]);
}

#[test]
fn version_courante_sourcee_dans_le_contexte_effectivement_envoye() {
    let valide = MemoryAssertion {
        kind: "décision".into(),
        subject: "livraison".into(),
        key: "date".into(),
        version: "v2".into(),
        text: "Vendredi après la sauvegarde.".into(),
        identity: identite("fil-source", "session-source"),
        source: ConversationMessageSource {
            id: "message-correction".into(),
            author: "Inès".into(),
        },
    };
    let mut prive = valide.clone();
    prive.text = "décision confidentielle".into();
    prive.identity.scope = "confidentiel".into();
    let port = Rc::new(Memoire {
        assertions: vec![prive, valide],
        historique_bloque: true,
        ..Memoire::default()
    });
    let moteur = Rc::new(Moteur {
        reponses: RefCell::new(vec![reponse("Compris", Finish::Stop)].into()),
        requetes: RefCell::default(),
        annuler: false,
    });
    let blocs = Rc::new(RefCell::new(Vec::new()));
    let vus = blocs.clone();
    let harnais = Harness::new(
        "Consigne",
        Limits::default(),
        moteur.clone(),
        Rc::new(OutilsVides),
        move |event| {
            if let Event::ConversationMemoryContext { text } = event {
                vus.borrow_mut().push(text);
            }
        },
    )
    .with_conversation_memory(identite("fil-cible", "session-cible"), port.clone())
    .with_clock(Rc::new(HorlogeTest::default()));
    assert_eq!(
        block_on(harnais.send("Quand livrons-nous ?")),
        Running::Ran(Stop::Done)
    );
    let bloc = blocs.borrow();
    let bloc = bloc[0].as_deref().expect("contexte observable");
    assert!(bloc.contains("message-correction") && bloc.contains("Vendredi après la sauvegarde"));
    assert!(!bloc.contains("décision confidentielle"));
    let thread = moteur.requetes.borrow()[0].thread();
    assert!(thread.iter().any(|message| message.text() == bloc));
    assert!(
        harnais
            .transcript()
            .iter()
            .all(|message| !message.text().contains("message-correction"))
    );
    assert!(port.retours.borrow().is_empty());
}

#[derive(Default)]
struct MemoirePublication {
    traces: RefCell<Vec<(u64, u64, this_harness::conversation_graph::Trace)>>,
    sans_preuve: Cell<usize>,
}

#[async_trait(?Send)]
impl ConversationMemory for MemoirePublication {
    async fn observe(&self, _: &MemoryExchange) -> Result<(), String> {
        self.sans_preuve.set(self.sans_preuve.get() + 1);
        Ok(())
    }

    async fn observe_published(&self, e: &MemoryExchange, next: u64) -> Result<(), String> {
        self.traces.borrow_mut().push((
            e.input_id,
            e.at_ms,
            this_harness::conversation_graph::Trace::observe_published(e, next).unwrap(),
        ));
        Ok(())
    }

    async fn recall(&self, _: &MemoryQuery<'_>) -> Result<Vec<MemoryExchange>, String> {
        Ok(Vec::new())
    }
}

#[test]
fn la_frontiere_de_publication_distingue_file_chevauchante_et_reprise_sequentielle() {
    use this_harness::conversation_graph::{ConversationGraph, Link};
    for chevauche in [true, false] {
        let port = Rc::new(MemoirePublication::default());
        let moteur = Rc::new(Moteur {
            reponses: RefCell::new(
                vec![
                    reponse("prisme boréal", Finish::Stop),
                    reponse("rotation", Finish::Stop),
                ]
                .into(),
            ),
            requetes: RefCell::default(),
            annuler: false,
        });
        let clock = Rc::new(HorlogeTest::default());
        let h = Harness::new(
            "Consigne",
            Limits::default(),
            moteur,
            Rc::new(OutilsVides),
            |_| {},
        )
        .with_clock(clock.clone())
        .with_scoped_conversation_memory(port.clone());
        let source = |id: &str, text: &str| ConversationMessage {
            identity: identite("fil", "session-unique"),
            id: id.into(),
            author: "personne".into(),
            text: text.into(),
        };
        let handle = h.handle();
        clock.0.set(200.0);
        let a = handle.enqueue_conversation(source("a", "spectrographe"), "spectrographe", vec![]);
        if chevauche {
            clock.0.set(300.0);
            handle.enqueue_conversation(source("b", "prisme boréal"), "prisme boréal", vec![]);
        }
        // L'heure recule avant la publication ; elle ne doit pas servir de preuve.
        clock.0.set(100.0);
        assert_eq!(block_on(h.resume()), Some(Stop::Done));
        if !chevauche {
            clock.0.set(0.0);
            assert_eq!(
                block_on(h.send_conversation(
                    source("b", "prisme boréal"),
                    "prisme boréal",
                    vec![]
                )),
                Running::Ran(Stop::Done)
            );
        }
        let graph = ConversationGraph::project(port.traces.borrow().clone());
        if chevauche {
            assert!(graph.neighbors(a).is_empty());
        } else {
            assert_eq!(graph.neighbors(a)[0].link, Link::ReplyThenInput);
        }
        assert_eq!(port.sans_preuve.get(), 0);
    }
}

#[test]
fn une_publication_reentrante_encore_en_attente_ne_recoit_aucune_preuve() {
    let port = Rc::new(MemoirePublication::default());
    let holder: Rc<RefCell<Option<Harness>>> = Rc::new(RefCell::new(None));
    let lancer = holder.clone();
    let arme = Rc::new(Cell::new(false));
    let declencher = arme.clone();
    let moteur = Rc::new(Moteur {
        reponses: RefCell::new(vec![reponse("prisme boréal", Finish::Stop)].into()),
        requetes: RefCell::default(),
        annuler: false,
    });
    let h = Harness::new(
        "Consigne",
        Limits::default(),
        moteur,
        Rc::new(OutilsVides),
        move |event| {
            if matches!(event, Event::Pending { .. }) && declencher.replace(false) {
                // Le sink est encore occupé par Pending. Spoke sera livré APRÈS ce callback.
                assert_eq!(
                    block_on(lancer.borrow().as_ref().unwrap().resume()),
                    Some(Stop::Done)
                );
            }
        },
    )
    .with_scoped_conversation_memory(port.clone());
    *holder.borrow_mut() = Some(h);
    arme.set(true);
    holder
        .borrow()
        .as_ref()
        .unwrap()
        .handle()
        .enqueue_conversation(
            ConversationMessage {
                identity: identite("fil", "session-reentrante"),
                id: "a".into(),
                author: "personne".into(),
                text: "spectrographe".into(),
            },
            "spectrographe",
            vec![],
        );
    assert_eq!(port.sans_preuve.get(), 1);
    assert!(port.traces.borrow().is_empty());
}
