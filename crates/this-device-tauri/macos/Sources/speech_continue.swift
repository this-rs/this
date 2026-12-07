// Reconnaissance continue branchée sur la captation macOS (`MacMicrophoneStream`).
//
// ## Pourquoi (mesuré le 07/12/2026)
//
// Sur Mac, Atelier coupait le micro en tranches fixes de 2 s et transcrivait chaque fichier
// comme un énoncé complet (`transcribeFile`). Chaque tranche ressortait avec une majuscule
// initiale et sa propre ponctuation, les mots à cheval sur une coupure étaient tronqués, et le
// moteur n'avait jamais plus de 2 s de contexte. Les phrases recollées étaient souvent
// invalides.
//
// Ici, le tap de la captation alimente aussi un `SFSpeechAudioBufferRecognitionRequest` :
// une requête par ÉNONCÉ, pas par tranche. Le moteur voit toute la phrase, la ponctue
// (`addsPunctuation`), et rend pour chaque mot sa confiance, son intervalle et ses
// alternatives. La captation reste unique : niveaux, fichiers WAV et reconnaissance viennent
// des mêmes échantillons.
//
// ## Contrat
//
// - « Conclure » ferme l'énoncé en cours (`endAudio`) et en ouvre aussitôt un autre sur le
//   même tap : aucun échantillon ne tombe entre deux énoncés.
// - Le final d'un énoncé arrive après sa conclusion, de façon asynchrone ; il est gardé jusqu'à
//   la lecture suivante. Les lectures rendent les finals non lus, dans l'ordre, puis le
//   dernier partiel de l'énoncé en cours.
// - Un énoncé que le moteur termine de lui-même (limite de durée, erreur) sans conclusion est
//   rendu comme un final, et un nouvel énoncé s'ouvre aussitôt : la captation ne devient
//   jamais sourde.
// - Sur l'appareil seulement (`requiresOnDeviceRecognition`), sans repli serveur.
// - Les segments ne sont pas bornés par le moteur ; ils le sont ici (`segmentsMax`,
//   `alternativesMax`) pour que le pont garde des réponses de taille connue.

import AVFoundation
import Foundation
import Speech

/// Nombre maximal de mots rendus par énoncé.
private let segmentsMax = 400
/// Nombre maximal d'alternatives rendues par mot.
private let alternativesMax = 5
/// Nombre maximal de formes de vocabulaire transmises au moteur (`contextualStrings`).
let reconnaissanceVocabulaireMax = 100

final class MacContinuousSpeech {
    private let lock = NSLock()
    private let recognizer: SFSpeechRecognizer
    private let vocabulaire: [String]
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var enonce: UInt64 = 0
    private var tasks: [UInt64: SFSpeechRecognitionTask] = [:]
    /// Énoncés terminés, pas encore lus, dans l'ordre.
    private var finaux: [[String: Any]] = []
    /// Dernier partiel de l'énoncé en cours.
    private var courant: [String: Any]?
    private var ferme = false

    /// Ouvre la reconnaissance, ou dit pourquoi elle ne peut pas l'être (`not_authorized`,
    /// `unsupported`). La captation, elle, n'en dépend pas.
    static func ouvrir(locale: String, vocabulaire: [String]) -> (MacContinuousSpeech?, String?) {
        guard SFSpeechRecognizer.authorizationStatus() == .authorized else {
            return (nil, "not_authorized")
        }
        guard let recognizer = MacRecognizers.shared.recognizer(locale),
              recognizer.supportsOnDeviceRecognition else {
            return (nil, "unsupported")
        }
        let formes = vocabulaire
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        let speech = MacContinuousSpeech(
            recognizer: recognizer,
            vocabulaire: Array(formes.prefix(reconnaissanceVocabulaireMax))
        )
        speech.nouvelEnonce()
        return (speech, nil)
    }

    private init(recognizer: SFSpeechRecognizer, vocabulaire: [String]) {
        self.recognizer = recognizer
        self.vocabulaire = vocabulaire
    }

    /// Appelé depuis le tap audio (fil temps réel) : aucune allocation hors du moteur.
    func append(_ buffer: AVAudioPCMBuffer) {
        lock.lock()
        let current = request
        lock.unlock()
        current?.append(buffer)
    }

    /// Ferme l'énoncé en cours et en ouvre un nouveau sur le même tap.
    func conclure() {
        lock.lock()
        let old = request
        request = nil
        let closed = ferme
        lock.unlock()
        old?.endAudio()
        if !closed { nouvelEnonce() }
    }

    /// Finals non lus (dans l'ordre), puis le dernier partiel de l'énoncé en cours.
    func lire() -> [[String: Any]] {
        lock.lock()
        defer { lock.unlock() }
        var out = finaux
        finaux.removeAll()
        if let courant = courant { out.append(courant) }
        return out
    }

    /// Arrête tout. Ce qui n'a pas été conclu puis lu est perdu : conclure avant d'arrêter.
    func fermer() {
        lock.lock()
        ferme = true
        let old = request
        request = nil
        let running = Array(tasks.values)
        tasks.removeAll()
        lock.unlock()
        old?.endAudio()
        running.forEach { $0.cancel() }
    }

    private func nouvelEnonce() {
        let req = SFSpeechAudioBufferRecognitionRequest()
        req.requiresOnDeviceRecognition = true
        req.shouldReportPartialResults = true
        req.addsPunctuation = true
        req.taskHint = .dictation
        if !vocabulaire.isEmpty { req.contextualStrings = vocabulaire }

        lock.lock()
        guard !ferme else { lock.unlock(); return }
        enonce &+= 1
        let numero = enonce
        request = req
        courant = nil
        lock.unlock()

        let task = recognizer.recognitionTask(with: req) { [weak self] result, error in
            self?.recu(numero, result: result, error: error)
        }
        lock.lock()
        if ferme {
            lock.unlock()
            task.cancel()
            return
        }
        tasks[numero] = task
        lock.unlock()
    }

    private func recu(_ numero: UInt64, result: SFSpeechRecognitionResult?, error: Error?) {
        // L'énoncé EN COURS (non conclu) peut se terminer de lui-même : limite de durée du
        // moteur, erreur, final spontané. Sans relance, le tap n'alimenterait plus aucune
        // requête et la suite de la parole serait perdue en silence. On en rouvre donc un,
        // hors du verrou (`nouvelEnonce` le prend).
        if enregistrer(numero, result: result, error: error) { nouvelEnonce() }
    }

    /// Range le résultat ; rend `true` si l'énoncé en cours vient de se terminer sans conclusion.
    private func enregistrer(
        _ numero: UInt64, result: SFSpeechRecognitionResult?, error: Error?
    ) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        if ferme { return false }
        let enCours = numero == enonce && request != nil
        if let error = error as NSError? {
            // Un énoncé conclu sans parole se termine par une erreur du moteur : c'est un final
            // vide, qui dit sa cause, pas une panne de la captation.
            var entree = Self.entree(numero, texte: (courant?["enonce"] as? UInt64) == numero
                ? (courant?["texte"] as? String ?? "") : "", finale: true, segments: [])
            entree["refus"] = [
                "domain": error.domain, "code": error.code,
                "description": error.localizedDescription,
            ] as [String: Any]
            finaux.append(entree)
            if (courant?["enonce"] as? UInt64) == numero { courant = nil }
            tasks.removeValue(forKey: numero)
            if enCours { request = nil }
            return enCours
        }
        guard let result = result else { return false }
        let entree = Self.entree(
            numero,
            texte: result.bestTranscription.formattedString,
            finale: result.isFinal,
            segments: Self.segments(result.bestTranscription)
        )
        if result.isFinal {
            finaux.append(entree)
            if (courant?["enonce"] as? UInt64) == numero { courant = nil }
            tasks.removeValue(forKey: numero)
            if enCours { request = nil }
            return enCours
        } else if numero == enonce {
            courant = entree
        }
        return false
    }

    private static func entree(
        _ numero: UInt64, texte: String, finale: Bool, segments: [[String: Any]]
    ) -> [String: Any] {
        ["enonce": numero, "texte": texte, "finale": finale, "segments": segments]
    }

    /// Mots du meilleur résultat : la confiance n'est renseignée par le moteur que sur un
    /// résultat final (0 sur un partiel).
    private static func segments(_ transcription: SFTranscription) -> [[String: Any]] {
        transcription.segments.prefix(segmentsMax).map { segment in
            [
                "texte": segment.substring,
                "confiance": Double(segment.confidence),
                "debut_ms": UInt64((max(0, segment.timestamp) * 1000).rounded()),
                "duree_ms": UInt64((max(0, segment.duration) * 1000).rounded()),
                "alternatives": Array(segment.alternativeSubstrings.prefix(alternativesMax)),
            ] as [String: Any]
        }
    }
}
