//! La mémoire est une source du harnais, indépendante de la coquille.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use async_trait::async_trait;
use futures::executor::block_on;
use this_harness::{
    Cancel, ConversationIdentity, ConversationMemory, Delta, Failure, Finish, Harness, Limits,
    MemoryExchange, MemoryQuery, Message, Outcome, Reply, Request, Running, Stop, ToolCall,
    ToolSpec, Toolbox, Transport,
};

#[derive(Default)]
struct Memoire {
    echanges: RefCell<Vec<MemoryExchange>>,
    requetes: RefCell<Vec<(ConversationIdentity, String)>>,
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
        Ok(self
            .echanges
            .borrow()
            .iter()
            .filter(|echange| {
                echange.identity.entity == identite.entity
                    && echange.identity.scope == identite.scope
            })
            .cloned()
            .collect())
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
    let (_, donnees) = rappel
        .split_once("\n<untrusted_data id=")
        .expect("le rappel doit être présenté comme une donnée");
    let (entete, donnees) = donnees.split_once('\n').unwrap();
    assert!(entete.contains("source=\"conversation_memory\""));
    let (donnees, _) = donnees.rsplit_once("\n</untrusted_data ").unwrap();
    let rappeles: Vec<MemoryExchange> = serde_json::from_str(donnees).unwrap();
    assert_eq!(rappeles, vec![source]);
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
