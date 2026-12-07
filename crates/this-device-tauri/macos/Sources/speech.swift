// Speech recognition on macOS (SFSpeechRecognizer, macOS 10.15+).
//
// Transcribes one audio file, on device, for a bounded duration.
// Privacy: `requiresOnDeviceRecognition = true` — the audio never leaves the machine.
// When the recognizer cannot run on device for the requested locale, the answer is `unsupported`.
//
// Requires NSSpeechRecognitionUsageDescription in Info.plist.
//
// ## Un refus dit sa cause (mesuré le 04/12/2026)
//
// Cette implémentation répondait `unavailable` à TOUT échec du moteur : `if error != nil`
// suffisait, et le domaine, le code et la description de l'`NSError` mouraient avec elle. Deux
// situations que rien ne distinguait finissaient donc sur le même mot — « rien n'a été tenté »
// et « la tâche a échoué » — et l'hôte ne pouvait dire à la personne que « réessaie ». Sur un
// Mac, cette phrase tournait en boucle sans jamais nommer quoi que ce soit, pendant que le pack
// de dictée hors ligne fr-FR était pourtant installé (`Offline Dictation Status` → fr-FR
// Installed = 1, mesuré). Un refus sans cause est un refus qu'on redécouvre à chaque essai.
//
// Ce que la réponse porte désormais, en champs facultatifs absents du fil quand nuls :
// `cause_domain`, `cause_code`, `cause_description` (la cause brute, verbatim),
// `file_bytes` (taille MESURÉE avant le moteur), `recognizer_locale` (la locale du
// reconnaisseur retenu, pas celle qui a été demandée). Et les codes ne se confondent plus :
// `unavailable` (le service ne se déclare pas disponible, rien n'a été tenté),
// `recognition_failed` (la tâche a échoué, et elle dit pourquoi), `empty_audio` (aucun son),
// `timeout` (la borne de traitement est tombée), `not_authorized`, `unsupported`,
// `unreadable`, `too_long`.
//
// ## Le reconnaisseur cesse d'être neuf à chaque tranche
//
// `transcribeFile` construisait un `SFSpeechRecognizer` par appel et lisait `isAvailable` dans
// le même tour de boucle. Le SDK expose `availabilityDidChange` précisément parce que cette
// valeur se stabilise dans le temps : une lecture instantanée sur un objet qui vient de naître
// refuse alors toutes les tranches, sans rien tenter. Le reconnaisseur est donc gardé par
// locale (un objet vivant par langue), et la disponibilité a droit à une attente bornée avant
// qu'on y renonce.

import AVFoundation
import Foundation
import Speech

/// Longest file accepted, in seconds. Kept in step with `SPEECH_SECONDS_MAX` in
/// `src/families/face_speech.rs`.
private let speechSecondsCeiling = 60
/// How long a recognition may run before the call is answered as `timeout`.
private let speechTimeoutSeconds: Double = 120
/// How long the service is given to declare itself available before `unavailable` is answered.
/// Bounded on purpose: the caller is a blocking bridge call, and a chunk of voice is short
/// (`TRANCHES_MS`, a few seconds), so waiting longer than the audio itself serves nothing.
private let speechAvailabilityWaitSeconds: Double = 1.2
/// The step between two availability reads during that wait.
private let speechAvailabilityStepSeconds: Double = 0.1

/// A recognition result and its deadline race through one latch. No late callback
/// rewrites a result already returned to Rust, and no delayed timer retains a finished task.
private final class FileSpeechCompletion {
    private let lock = NSLock()
    private let semaphore = DispatchSemaphore(value: 0)
    private var result: String?
    func finish(_ value: String) {
        lock.lock()
        guard result == nil else { lock.unlock(); return }
        result = value
        lock.unlock()
        semaphore.signal()
    }
    func wait(_ timeout: Double) -> Bool {
        semaphore.wait(timeout: .now() + timeout) == .success
    }
    func answer() -> String {
        lock.lock(); defer { lock.unlock() }
        return result ?? errorReply(code: "internal")
    }
}

/// The recognizers, kept alive per locale, and the tasks currently running.
///
/// Two lifetimes are held here, for two different reasons. The recognizer: `isAvailable` is a
/// property of a service that takes time to settle, so the object must outlive the instant it
/// was built. The task: `SFSpeechRecognitionTask` is what actually runs the work, and nothing
/// in `SFSpeechRecognizer.h` says who keeps it alive.
private final class MacRecognizers {
    static let shared = MacRecognizers()

    private let lock = NSLock()
    private var byLocale: [String: SFSpeechRecognizer] = [:]
    private var tasks: [ObjectIdentifier: SFSpeechRecognitionTask] = [:]

    /// The recognizer for `locale`, built once then reused. `nil` when the system serves no
    /// recognizer at all for that identifier.
    func recognizer(_ locale: String) -> SFSpeechRecognizer? {
        lock.lock()
        defer { lock.unlock() }
        if let known = byLocale[locale] { return known }
        guard let built = SFSpeechRecognizer(locale: Locale(identifier: locale)) else { return nil }
        byLocale[locale] = built
        return built
    }

    func hold(_ task: SFSpeechRecognitionTask) {
        lock.lock()
        tasks[ObjectIdentifier(task)] = task
        lock.unlock()
    }

    func release(_ task: SFSpeechRecognitionTask) {
        lock.lock()
        tasks.removeValue(forKey: ObjectIdentifier(task))
        lock.unlock()
    }
}

enum MacSpeech {

    // MARK: - State

    /// The speech permission in the contract's words.
    static func currentState() -> String {
        return authName(SFSpeechRecognizer.authorizationStatus())
    }

    private static func authName(_ status: SFSpeechRecognizerAuthorizationStatus) -> String {
        switch status {
        case .authorized:          return Etat.granted.fil
        case .denied, .restricted: return Etat.denied.fil
        case .notDetermined:       return Etat.prompt.fil
        @unknown default:          return Etat.denied.fil
        }
    }

    // MARK: - Dispatch entry points

    /// `speechStatus` — the speech permission, read without prompting.
    /// Returns `{"kind":"speech_status","state":"granted"|"denied"|"prompt"}`.
    static func status() -> String {
        return encodeDictJson([
            "kind": "speech_status",
            "state": authName(SFSpeechRecognizer.authorizationStatus()),
        ])
    }

    /// `speechRequest` — ask the person for speech recognition permission.
    /// Returns the resulting state.
    static func request() -> String {
        return blockingCall(timeout: 30) { done in
            SFSpeechRecognizer.requestAuthorization { status in
                done(encodeDictJson([
                    "kind": "speech_status",
                    "state": authName(status),
                ]))
            }
        }
    }

    /// `speechTranscribeFile` — transcribe one audio file, on device.
    /// Args: `{"path": "/...", "locale": "en-US", "max_seconds": 60, "timeout_ms": 8000}`.
    /// Returns `{"kind":"speech_transcript","text":"..."}` or
    /// `{"kind":"speech_refused","code":"unsupported"|"not_authorized"|"too_long"|…, …cause}`.
    static func transcribeFile(_ args: [String: Any]) -> String {
        guard let path = args["path"] as? String else {
            return refusal("unreadable")
        }
        // La langue de la machine par défaut, jamais `en-US` en dur : un appelant qui ne nomme
        // pas sa langue parle celle de son système, et transcrire du français avec un modèle
        // anglais ne rend pas un refus — cela rend du texte faux.
        let locale = args["locale"] as? String
            ?? Locale.preferredLanguages.first
            ?? "en-US"
        let maxSecondsRaw = args["max_seconds"] as? Int ?? speechSecondsCeiling
        let maxSeconds = min(max(maxSecondsRaw, 1), speechSecondsCeiling)

        // The file must be inside the app container.
        guard isInsideAppContainer(path) else {
            return refusal("unreadable")
        }

        let url = URL(fileURLWithPath: path)

        // La taille AVANT le moteur : c'est la seule mesure qui distingue un fichier absent
        // d'un fichier vide, et un fichier vide est exactement ce qui produisait l'échec muet
        // qu'on ne savait pas lire.
        guard let attributes = try? FileManager.default.attributesOfItem(atPath: url.path),
              let bytes = (attributes[.size] as? NSNumber)?.intValue else {
            return refusal("unreadable")
        }
        guard bytes > 0 else {
            return refusal("empty_audio", fileBytes: 0)
        }

        guard SFSpeechRecognizer.authorizationStatus() == .authorized else {
            return refusal("not_authorized", fileBytes: bytes)
        }

        guard let recognizer = MacRecognizers.shared.recognizer(locale),
              recognizer.supportsOnDeviceRecognition else {
            return refusal("unsupported", fileBytes: bytes)
        }
        // La locale que le reconnaisseur a RÉELLEMENT retenue : elle n'est pas forcément celle
        // qui a été demandée, et c'est elle qui décide si le pack de langue est là.
        let recognizerLocale = recognizer.locale.identifier

        guard let file = try? AVAudioFile(forReading: url) else {
            return refusal("unreadable", fileBytes: bytes, recognizerLocale: recognizerLocale)
        }
        // Un fichier qui s'ouvre sans une seule trame ne porte aucun son : ce n'est pas
        // « trop long », c'est `empty_audio`.
        guard file.length > 0 else {
            return refusal("empty_audio", fileBytes: bytes, recognizerLocale: recognizerLocale)
        }
        let seconds = Double(file.length) / file.processingFormat.sampleRate
        guard seconds <= Double(maxSeconds) else {
            return refusal("too_long", fileBytes: bytes, recognizerLocale: recognizerLocale)
        }

        // Le service se déclare-t-il disponible ? On lui laisse le temps de le dire, au lieu de
        // lire une réponse instantanée sur un objet qui vient de naître. Si le service répond
        // entre-temps, la reconnaissance est tentée — c'est tout le sens de cette attente.
        guard waitUntilAvailable(recognizer) else {
            return refusal("unavailable", fileBytes: bytes, recognizerLocale: recognizerLocale)
        }

        // Run the recognition synchronously with a semaphore.
        let request = SFSpeechURLRecognitionRequest(url: url)
        request.requiresOnDeviceRecognition = true
        request.shouldReportPartialResults = false
        // Vocabulaire de domaine (noms propres, termes du projet) : le moteur le privilégie à
        // l'audition. Absent ou vide, la reconnaissance est identique à avant.
        if let vocabulaire = args["vocabulaire"] as? [String], !vocabulaire.isEmpty {
            request.contextualStrings = Array(vocabulaire.prefix(100))
        }
        // Continuous capture consumers must keep their processing queue bounded. This is
        // a recognition deadline, distinct from max_seconds (the file's duration).
        let timeout = min(speechTimeoutSeconds, max(0.5, Double((args["timeout_ms"] as? Int) ?? 120000) / 1000))
        let completion = FileSpeechCompletion()
        let task = recognizer.recognitionTask(with: request) { result, error in
            if let error = error as NSError? {
                // L'erreur était JETÉE ici : `error != nil` suffisait à répondre `unavailable`,
                // et le domaine, le code et la description mouraient avec elle.
                completion.finish(refusal(
                    "recognition_failed",
                    fileBytes: bytes,
                    recognizerLocale: recognizerLocale,
                    cause: error
                ))
                return
            }
            guard let result = result, result.isFinal else { return }
            completion.finish(encodeDictJson([
                "kind": "speech_transcript",
                "text": result.bestTranscription.formattedString,
            ]))
        }
        // La tâche est retenue jusqu'à sa réponse : sa durée de vie n'est documentée nulle part,
        // et une tâche libérée ne peut qu'échouer — sans dire pourquoi.
        MacRecognizers.shared.hold(task)
        if !completion.wait(timeout) {
            completion.finish(refusal(
                "timeout",
                fileBytes: bytes,
                recognizerLocale: recognizerLocale
            ))
            task.cancel()
        }
        MacRecognizers.shared.release(task)
        return completion.answer()
    }

    // MARK: - Helpers

    /// A refusal, with whatever it knows about itself. `cause` is the raw `NSError` the engine
    /// answered with, quoted verbatim: no interpretation, no translation.
    private static func refusal(
        _ code: String,
        fileBytes: Int? = nil,
        recognizerLocale: String? = nil,
        cause: NSError? = nil
    ) -> String {
        var dict: [String: Any] = ["kind": "speech_refused", "code": code]
        if let fileBytes {
            dict["file_bytes"] = fileBytes
        }
        if let recognizerLocale {
            dict["recognizer_locale"] = recognizerLocale
        }
        if let cause {
            dict["cause_domain"] = cause.domain
            dict["cause_code"] = cause.code
            dict["cause_description"] = cause.localizedDescription
        }
        return encodeDictJson(dict)
    }

    /// True once the service declares itself available, false after the bound.
    ///
    /// The Rust side enters from `spawn_blocking`, so sleeping here blocks a blocking thread,
    /// never the main queue.
    private static func waitUntilAvailable(_ recognizer: SFSpeechRecognizer) -> Bool {
        if recognizer.isAvailable {
            return true
        }
        let deadline = Date().addingTimeInterval(speechAvailabilityWaitSeconds)
        while Date() < deadline {
            Thread.sleep(forTimeInterval: speechAvailabilityStepSeconds)
            if recognizer.isAvailable {
                return true
            }
        }
        return false
    }

    /// True when the path lies inside the app's own container.
    private static func isInsideAppContainer(_ path: String) -> Bool {
        let resolved = URL(fileURLWithPath: path).resolvingSymlinksInPath().standardizedFileURL.path
        let home = URL(fileURLWithPath: NSHomeDirectory()).resolvingSymlinksInPath().path
        return resolved.hasPrefix(home + "/")
    }
}
