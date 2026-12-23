// Speech recognition of one audio file the app already holds (SFSpeechRecognizer).
//
// Not the microphone: live capture is another family and is not here.
//
// Privacy: the transcription is forced on device (`requiresOnDeviceRecognition`). The audio does
// not leave the phone. The locale is resolved in a cascade (the one asked, then the device's
// preferred languages, then `en-US`); when no locale can run on device, the answer is
// `unsupported_locale` — which names the locale and the on-device locales that do exist — with no
// fallback to Apple's servers.
//
// Requires NSSpeechRecognitionUsageDescription in Info.plist, or the system terminates the app
// on the first authorization request.

import AVFoundation
import Foundation
import Speech
import Tauri

/// Longest file accepted, in seconds. Kept in step with `SPEECH_SECONDS_MAX` in
/// `src/families/face_speech.rs`.
private let speechSecondsCeiling = 60
/// How long a recognition may run before the call is answered as `timeout`.
private let speechTimeoutSeconds: Double = 120

fileprivate struct SpeechTranscribeArgs: Decodable {
  let path: String
  /// Langue de la reconnaissance. Facultative : quand l'appelant ne la nomme pas, c'est celle de
  /// l'appareil — et lui seul la connaît. La rendre obligatoire obligeait un appelant qui ne
  /// connaît pas la signature à demander la langue par un autre appel, puis à retenter ; ou à
  /// deviner « fr-FR », ce qui transcrit en français un mémo dicté en anglais.
  let locale: String?
  /// Plafond d'écoute. Facultatif : le pont le remplit (`SPEECH_SECONDS_MAX`) ; ce repli ne
  /// sert qu'à un appel qui contournerait le contrat.
  let maxSeconds: Int?

  private enum CodingKeys: String, CodingKey {
    case path, locale
    case maxSeconds = "max_seconds"
  }
}

/// La langue de reconnaissance, résolue en cascade : celle que l'appelant demande, sinon les
/// langues préférées de l'appareil (la plus préférée d'abord), puis `en-US` en dernier recours.
///
/// `Locale.preferredLanguages` porte la langue de l'**appareil** — pas celle de l'**app** — et
/// c'est elle qui décide. Sur un appareil en anglais / région France (`en-FR`), la première
/// langue préférée est `en-FR`, que la reconnaissance vocale ne sert pas : la cascade continue
/// donc jusqu'à une langue qu'elle sert, au lieu de s'arrêter au premier refus.
fileprivate func speechLocales(_ asked: String?) -> [Locale] {
  var seen: Set<String> = []
  var locales: [Locale] = []

  func add(_ identifier: String) {
    let identifier = identifier.trimmingCharacters(in: .whitespaces)
    guard !identifier.isEmpty, !seen.contains(identifier) else { return }
    seen.insert(identifier)
    locales.append(Locale(identifier: identifier))
  }

  if let asked = asked?.trimmingCharacters(in: .whitespaces), !asked.isEmpty {
    add(asked)
  }
  for language in Locale.preferredLanguages {
    add(language)
  }
  add("en-US")
  return locales
}

/// La locale qu'un refus `unsupported_locale` doit nommer : celle qu'on a demandée, sinon la
/// première langue préférée de l'appareil — celle que la cascade a essayée en premier.
fileprivate func speechRequestedLocale(_ asked: String?) -> String {
  if let asked = asked?.trimmingCharacters(in: .whitespaces), !asked.isEmpty {
    return asked
  }
  return Locale.preferredLanguages.first ?? Locale.current.identifier
}

/// Les locales que l'appareil sait transcrire **sur l'appareil**, en identifiants, triées.
///
/// La reconnaissance on-device ne couvre qu'un sous-ensemble des locales que le serveur
/// saurait servir : cette liste dit à la personne ce qu'elle peut demander. Un
/// `SFSpeechRecognizer` qui n'existe pas, ou qui n'annonce pas `supportsOnDeviceRecognition`,
/// est écarté.
fileprivate func onDeviceSpeechLocales() -> [String] {
  SFSpeechRecognizer.supportedLocales()
    .filter { SFSpeechRecognizer(locale: $0)?.supportsOnDeviceRecognition == true }
    .map { $0.identifier }
    .sorted()
}

/// Le premier reconnaisseur de la cascade, ou `nil` quand aucun n'existe pour aucune locale.
///
/// `SFSpeechRecognizer(locale:)` ne rend PAS `nil` pour une locale non servie : il retombe sur
/// la langue de dictée du clavier. Un `supportsOnDeviceRecognition` lu sur cette retombée ne
/// dit donc rien de la locale demandée — c'est le diagnostic faux que cette fonction répare.
/// On ne teste plus l'aptitude sur une locale potentiellement retombée : on compare la locale
/// EFFECTIVEMENT rendue (`recognizer.locale`, portée par `recognizer_locale` dans le refus) à
/// celle demandée, et c'est `requiresOnDeviceRecognition` — posé au moment de la tâche — qui
/// refuse la transcription serveur. L'avis « télécharge la dictée » ne se produit qu'à l'ÉCHEC
/// réel de la reconnaissance, jamais en préventif quand elle marche.
fileprivate func onDeviceRecognizer(for asked: String?) -> SFSpeechRecognizer? {
  for locale in speechLocales(asked) {
    guard let recognizer = SFSpeechRecognizer(locale: locale) else { continue }
    return recognizer
  }
  return nil
}

/// The speech permission in the contract's words (`PermissionState`).
private func speechStateName(_ status: SFSpeechRecognizerAuthorizationStatus) -> String {
  switch status {
  case .authorized: return Etat.granted.fil
  case .denied, .restricted: return Etat.denied.fil
  case .notDetermined: return Etat.prompt.fil
  // A state the system adds later is not known to be allowed: fail closed.
  @unknown default: return Etat.denied.fil
  }
}

private func speechStatusPayload(_ status: SFSpeechRecognizerAuthorizationStatus) -> JsonObject {
  return ["kind": "speech_status", "state": speechStateName(status)]
}

/// Un refus de transcription **et ce qu'on sait de sa cause**.
///
/// Un refus sans cause est un refus qu'on redécouvre à chaque essai : « la reconnaissance
/// vocale ne répond pas maintenant » était le quatrième message d'une même panne sans jamais
/// nommer ni le domaine, ni le code, ni la description de l'erreur reçue. Les champs `cause_*`
/// portent l'`NSError` tel qu'il est arrivé ; `file_bytes` porte la taille **mesurée** du
/// fichier, et `recognizer_locale` la langue que la cascade a réellement retenue.
///
/// Tous facultatifs, et absents du fil quand ils sont nuls : le contrat Rust les décode en
/// `Option` (`skip_serializing_if`), donc un refus qui ne les porte pas reste lisible, et un
/// natif plus ancien reste lisible par un pont plus récent.
private struct SpeechRefusal {
  let code: String
  var locale: String?
  var onDeviceLocales: [String]?
  /// Le domaine de l'`NSError` : `kAFAssistantErrorDomain`, `SFSpeechErrorDomain`,
  /// `NSCocoaErrorDomain`… C'est lui qui dit de quel service la panne relève.
  var causeDomain: String?
  /// Le code de l'`NSError` dans son domaine. Zéro est un code valide : d'où `Int?`, et non
  /// un `0` qui se confondrait avec « pas de code ».
  var causeCode: Int?
  /// `localizedDescription`, telle quelle. Aucune interprétation : c'est la phrase du système.
  var causeDescription: String?
  /// La taille du fichier en octets, mesurée **avant** l'appel au moteur.
  var fileBytes: UInt64?
  /// La locale du reconnaisseur retenu par la cascade — pas forcément celle qui a été demandée.
  var recognizerLocale: String?

  /// La même réponse, avec la cause brute de `error`.
  func caused(by error: Error) -> SpeechRefusal {
    let cause = error as NSError
    var refusal = self
    refusal.causeDomain = cause.domain
    refusal.causeCode = cause.code
    refusal.causeDescription = cause.localizedDescription
    return refusal
  }

  func payload() -> JsonObject {
    var payload: JsonObject = ["kind": "speech_refused", "code": code]
    if let locale = locale { payload["locale"] = locale }
    if let onDeviceLocales = onDeviceLocales { payload["on_device_locales"] = onDeviceLocales }
    if let causeDomain = causeDomain { payload["cause_domain"] = causeDomain }
    if let causeCode = causeCode { payload["cause_code"] = causeCode }
    if let causeDescription = causeDescription {
      payload["cause_description"] = causeDescription
    }
    if let fileBytes = fileBytes { payload["file_bytes"] = Int(fileBytes) }
    if let recognizerLocale = recognizerLocale {
      payload["recognizer_locale"] = recognizerLocale
    }
    return payload
  }
}

/// La taille du fichier en octets, ou l'erreur qui empêche de la lire.
///
/// Mesurée par le système de fichiers, et non déduite du format audio : c'est la seule mesure
/// qui distingue un fichier absent, un fichier vide, et un fichier qu'on ne sait pas ouvrir.
/// Un fichier de zéro octet traverse toutes les bornes de durée — zéro seconde est plus court
/// que le plafond — puis échoue dans le moteur, qui rendait jusqu'ici le même refus qu'une
/// panne de service.
private func measuredBytes(_ url: URL) throws -> UInt64 {
  let attributes = try FileManager.default.attributesOfItem(atPath: url.path)
  guard let size = attributes[.size] as? NSNumber else {
    throw NSError(
      domain: NSCocoaErrorDomain, code: NSFileReadUnknownError,
      userInfo: [NSLocalizedDescriptionKey: "taille du fichier illisible"])
  }
  return size.uint64Value
}

/// True when the path, once symlinks and `..` are resolved, lies inside the app's own container.
/// The webview never gets to have arbitrary files of the device transcribed.
private func isInsideAppContainer(_ path: String) -> Bool {
  let resolved = URL(fileURLWithPath: path).resolvingSymlinksInPath().standardizedFileURL.path
  let home = URL(fileURLWithPath: NSHomeDirectory()).resolvingSymlinksInPath().path
  return resolved.hasPrefix(home + "/")
}

extension ThisDevicePlugin {
  /// The speech permission, read without prompting the person.
  /// Answers `{"kind":"speech_status","state":"granted"|"denied"|"prompt"}`.
  @objc public func speechStatus(_ invoke: Invoke) {
    invoke.resolve(speechStatusPayload(SFSpeechRecognizer.authorizationStatus()))
  }

  /// Asks the person for the speech permission, then answers with the state the system chose.
  @objc public func speechRequest(_ invoke: Invoke) {
    SFSpeechRecognizer.requestAuthorization { status in
      DispatchQueue.main.async {
        invoke.resolve(speechStatusPayload(status))
      }
    }
  }

  /// Transcribes one audio file, on device, for a bounded duration.
  /// Answers `{"kind":"speech_transcript","text":...}` or `{"kind":"speech_refused","code":...}`
  /// with a code among `unsupported_locale`, `not_authorized`, `denied`, `too_long`,
  /// `unreadable`, `empty_audio`, `unavailable`, `recognition_failed`, `timeout`.
  ///
  /// `unavailable` et `recognition_failed` ne disent pas la même chose : le premier est un
  /// service qui ne répond pas (`isAvailable == false`, rien à transcrire n'a été tenté), le
  /// second une tâche que le service a acceptée puis abandonnée — et qui porte alors la cause
  /// brute (`cause_domain`, `cause_code`, `cause_description`).
  @objc public func speechTranscribeFile(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(SpeechTranscribeArgs.self)
    SpeechTranscription.run(invoke, args: args)
  }
}

/// One transcription. The session keeps itself alive until it answers: the caller only holds the
/// `Invoke`. Called on the main thread.
final class SpeechTranscription {
  private static var active: [ObjectIdentifier: SpeechTranscription] = [:]

  private let invoke: Invoke
  private var task: SFSpeechRecognitionTask?
  /// Le reconnaisseur, retenu aussi longtemps que sa tâche : voir `runAuthorized`.
  fileprivate var recognizer: SFSpeechRecognizer?
  private var finished = false

  private init(_ invoke: Invoke) {
    self.invoke = invoke
  }

  fileprivate static func run(_ invoke: Invoke, args: SpeechTranscribeArgs) {
    // The Rust side has already checked the bounds; they are repeated here so the native side
    // never trusts the caller alone.
    let maxSeconds = min(max(args.maxSeconds ?? speechSecondsCeiling, 1), speechSecondsCeiling)

    guard isInsideAppContainer(args.path) else {
      invoke.resolve(
        SpeechRefusal(
          code: "unreadable",
          causeDescription: "chemin hors du conteneur de l'app"
        ).payload()
      )
      return
    }
    switch SFSpeechRecognizer.authorizationStatus() {
    case .authorized:
      runAuthorized(invoke, args: args, maxSeconds: maxSeconds)
    case .notDetermined:
      // First time: ask, and transcribe only after the person agrees. Without this, the
      // recognizer answered `not_authorized` on a fresh install without ever showing the
      // prompt - the person saw a refusal she was never asked to make.
      SFSpeechRecognizer.requestAuthorization { status in
        DispatchQueue.main.async {
          if status == .authorized {
            runAuthorized(invoke, args: args, maxSeconds: maxSeconds)
          } else {
            invoke.resolve(SpeechRefusal(code: "not_authorized").payload())
          }
        }
      }
    case .denied, .restricted:
      // Already refused at the system level: asking again would show nothing. A distinct word
      // lets the caller point the person to Settings instead of a bare "refused".
      invoke.resolve(SpeechRefusal(code: "denied").payload())
    @unknown default:
      invoke.resolve(SpeechRefusal(code: "denied").payload())
    }
  }

  /// The transcription itself, once the permission is granted. Kept apart so the direct path
  /// and the post-permission path share one implementation.
  private static func runAuthorized(_ invoke: Invoke, args: SpeechTranscribeArgs, maxSeconds: Int) {
    let url = URL(fileURLWithPath: args.path)

    // La taille d'abord : c'est la seule mesure qui distingue un fichier absent d'un fichier
    // vide, et un fichier vide est exactement ce qui produisait l'échec muet qu'on ne savait
    // pas lire. La mesure précède le reconnaisseur pour que tout refus qui suit la porte.
    let bytes: UInt64
    do {
      bytes = try measuredBytes(url)
    } catch {
      invoke.resolve(SpeechRefusal(code: "unreadable").caused(by: error).payload())
      return
    }
    guard bytes > 0 else {
      invoke.resolve(SpeechRefusal(code: "empty_audio", fileBytes: 0).payload())
      return
    }

    guard let recognizer = onDeviceRecognizer(for: args.locale) else {
      invoke.resolve(
        SpeechRefusal(
          code: "unsupported_locale",
          locale: speechRequestedLocale(args.locale),
          onDeviceLocales: onDeviceSpeechLocales()
        ).payload()
      )
      return
    }
    // La locale que la cascade a retenue : elle n'est pas forcément celle qu'on a demandée, et
    // c'est elle — pas la demande — qui décide si le pack de langue est là.
    let recognizerLocale = recognizer.locale.identifier

    // `isAvailable == false` : le service ne répond pas maintenant. Ce n'est pas « la tâche a
    // échoué », et ce refus-ci ne prétend plus le contraire : rien n'a été tenté, donc il n'y
    // a pas d'erreur à citer, et réessayer est la bonne réponse.
    guard recognizer.isAvailable else {
      invoke.resolve(
        SpeechRefusal(
          code: "unavailable", fileBytes: bytes, recognizerLocale: recognizerLocale
        ).payload()
      )
      return
    }

    guard let file = try? AVAudioFile(forReading: url) else {
      invoke.resolve(
        SpeechRefusal(code: "unreadable", fileBytes: bytes, recognizerLocale: recognizerLocale)
          .payload()
      )
      return
    }
    // Un fichier qui s'ouvre sans une seule trame n'est pas « trop long » : il ne porte aucun
    // son. `empty_audio` le dit, là où le moteur rendait un échec indistinguable.
    guard file.length > 0 else {
      invoke.resolve(
        SpeechRefusal(code: "empty_audio", fileBytes: bytes, recognizerLocale: recognizerLocale)
          .payload()
      )
      return
    }
    let seconds = Double(file.length) / file.processingFormat.sampleRate
    guard seconds <= Double(maxSeconds) else {
      invoke.resolve(
        SpeechRefusal(code: "too_long", fileBytes: bytes, recognizerLocale: recognizerLocale)
          .payload()
      )
      return
    }

    let session = SpeechTranscription(invoke)
    active[ObjectIdentifier(session)] = session
    // On garde le reconnaisseur vivant le temps de sa tâche : sa durée de vie n'est pas
    // documentée (`SFSpeechRecognizer.h` ne dit rien du lien tâche → reconnaisseur), et un
    // reconnaisseur libéré ne peut qu'échouer — sans dire pourquoi. Ceci n'est pas une cause
    // désignée : c'est une cause possible retirée du tableau.
    session.recognizer = recognizer

    let request = SFSpeechURLRecognitionRequest(url: url)
    request.requiresOnDeviceRecognition = true
    request.shouldReportPartialResults = false
    session.task = recognizer.recognitionTask(with: request) { [weak session] result, error in
      guard let session = session else { return }
      if let error = error {
        // L'erreur était JETÉE ici : `error != nil` suffisait à répondre `unavailable`, et le
        // domaine, le code et la description mouraient avec elle. C'est le défaut que ce
        // refus-ci répare — et `recognition_failed` dit que le service a bien répondu.
        session.finish(
          SpeechRefusal(
            code: "recognition_failed", fileBytes: bytes, recognizerLocale: recognizerLocale
          ).caused(by: error).payload()
        )
        return
      }
      guard let result = result, result.isFinal else { return }
      session.finish([
        "kind": "speech_transcript",
        "text": result.bestTranscription.formattedString,
      ])
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + speechTimeoutSeconds) { [weak session] in
      session?.finish(
        SpeechRefusal(code: "timeout", fileBytes: bytes, recognizerLocale: recognizerLocale)
          .payload()
      )
    }
  }

  private func finish(_ payload: JsonObject) {
    guard !finished else { return }
    finished = true
    task?.cancel()
    invoke.resolve(payload)
    SpeechTranscription.active[ObjectIdentifier(self)] = nil
  }
}

// ---------------------------------------------------------------------------
// La reconnaissance en flux : le micro branché directement sur le reconnaisseur.
// ---------------------------------------------------------------------------
//
// `speechTranscribeFile` transcrit un fichier déjà enregistré. Ici, `AVAudioEngine` alimente
// un `SFSpeechAudioBufferRecognitionRequest` avec les tampons du micro, et
// `shouldReportPartialResults = true` fait arriver des résultats partiels en continu. Une
// seule tâche pour toute la session d'écoute — pas une par tranche : c'est ce qui supprime la
// couture ET l'attente de six secondes.
//
// Fil : le canal porte `{"texte":…,"final":false}` à chaque partiel, et `{"texte":…,
// "final":true}` en dernier. L'arrêt (`endAudio`, `removeTap`, désactivation de la session
// audio) rend le dernier partiel.
//
// L'hôte peut aussi demander le son de cette même captation (`audio`, voir
// `SpeechAudioCopy.swift`). Sans ce canal, rien n'est copié.

private struct SpeechStreamStartArgs: Decodable {
  let locale: String?
  let channel: Channel
  let audio: Channel?
}

/// Une session de reconnaissance en flux. Garde l'engine, le reconnaisseur et la tâche vivants
/// jusqu'à l'arrêt ; les partiels traversent le canal, sur la file principale.
/// Copy only while no recognition request owns the tap's samples. AVAudioEngine reuses its
/// buffers after the tap returns, so retaining the original would not preserve the audio.
private func copySpeechBuffer(_ source: AVAudioPCMBuffer) -> AVAudioPCMBuffer? {
  guard let copy = AVAudioPCMBuffer(pcmFormat: source.format, frameCapacity: source.frameLength) else {
    return nil
  }
  copy.frameLength = source.frameLength
  let from = UnsafeMutableAudioBufferListPointer(source.mutableAudioBufferList)
  let into = UnsafeMutableAudioBufferListPointer(copy.mutableAudioBufferList)
  guard from.count == into.count else { return nil }
  for index in 0..<from.count {
    guard let input = from[index].mData, let output = into[index].mData,
          into[index].mDataByteSize >= from[index].mDataByteSize else { return nil }
    memcpy(output, input, Int(from[index].mDataByteSize))
  }
  return copy
}

/// The real-time tap and main-thread lifecycle share only this locked feed. Between two
/// recognition tasks, at most two seconds of copied PCM are kept, then replayed once in FIFO
/// order. Nothing is written to disk or sent off device. Explicit stop clears everything.
final class SpeechAudioFeed {
  private let lock = NSLock()
  private var active = false
  private var capture: Int?
  private var request: SFSpeechAudioBufferRecognitionRequest?
  private var pending: [(AVAudioPCMBuffer, Double)] = []
  private var pendingSeconds: Double = 0
  /// Dernier tampon reçu portant un signal. Un vrai micro ne rend jamais un zéro exact sur
  /// tout un tampon : le silence d'une pièce a du bruit.
  private var lastSignal = ProcessInfo.processInfo.systemUptime
  /// What the host asked to hear. It outlives recognition tasks and ends with the capture.
  private var copy: SpeechAudioCopy?
  /// Counts frames even without an audio listener; it does not retain those samples.
  private var position = 0
  var clock: () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }

  /// Le délai sans son repart de maintenant : à l'ouverture et à chaque nouvelle tâche.
  func expect() {
    lock.lock(); defer { lock.unlock() }
    lastSignal = clock()
  }

  func silentFor() -> TimeInterval {
    lock.lock(); defer { lock.unlock() }
    return clock() - lastSignal
  }

  /// Faux seulement quand le tampon est lisible et vaut zéro partout.
  private static func hasSignal(_ buffer: AVAudioPCMBuffer) -> Bool {
    guard let channels = buffer.floatChannelData else { return true }
    let samples = channels[0]
    for index in 0..<Int(buffer.frameLength) where samples[index] != 0 { return true }
    return false
  }

  /// `send` nil: nobody listens. On the same capture the positions go on, whoever listens.
  func listen(capture: Int, send: ((SpeechAudioCopy.Slice) -> Void)?) {
    lock.lock(); defer { lock.unlock() }
    guard let send = send else { copy = nil; return }
    if let running = copy, running.capture == capture {
      running.redirect(to: send)
    } else {
      copy = SpeechAudioCopy(capture: capture, send: send)
    }
  }

  func attach(_ request: SFSpeechAudioBufferRecognitionRequest, capture: Int) {
    lock.lock(); defer { lock.unlock() }
    active = true
    self.capture = capture
    self.request = request
    for (buffer, _) in pending { request.append(buffer) }
    pending.removeAll(keepingCapacity: true)
    pendingSeconds = 0
  }

  func hold(ifCurrent expected: SFSpeechAudioBufferRecognitionRequest) {
    lock.lock(); defer { lock.unlock() }
    guard request === expected else { return }
    request = nil
  }

  func receive(_ buffer: AVAudioPCMBuffer, capture: Int) {
    // Delivered outside the lock: a slow listener must not hold back a stop.
    take(buffer, capture: capture)?()
  }

  private func take(_ buffer: AVAudioPCMBuffer, capture: Int) -> (() -> Void)? {
    lock.lock(); defer { lock.unlock() }
    // An already scheduled callback from a stopped engine does not belong to a newer tap.
    guard active, self.capture == capture, buffer.frameLength > 0 else { return nil }
    let debut = position
    position += Int(buffer.frameLength)
    if SpeechAudioFeed.hasSignal(buffer) { lastSignal = clock() }
    if let request = request {
      request.append(buffer)
    } else if buffer.format.sampleRate > 0, buffer.format.sampleRate.isFinite,
              let copy = copySpeechBuffer(buffer) {
      let seconds = Double(copy.frameLength) / copy.format.sampleRate
      pending.append((copy, seconds))
      pendingSeconds += seconds
      while pendingSeconds > 2.0 && !pending.isEmpty {
        pendingSeconds -= pending.removeFirst().1
      }
    }
    // After the recognizer, always: the copy never delays it.
    return copy?.append(buffer, debut: debut)
  }

  func stop() {
    lock.lock(); defer { lock.unlock() }
    active = false
    capture = nil
    request = nil
    copy = nil
    position = 0
    pending.removeAll()
    pendingSeconds = 0
  }
}

final class SpeechStream {
  static let shared = SpeechStream()

  /// Recreated at every opening that does not continue a running capture: an engine kept
  /// across an audio-session change keeps a stale input format, and `installTap` with it
  /// raises an Objective-C exception that kills the app (MESURÉ sur iPhone le 08/12/2026 :
  /// deux SIGABRT dans `AVAudioEngineGraph::InstallTapOnNode`, à la réouverture du micro
  /// juste après la fin d'une reconnaissance).
  private var engine = AVAudioEngine()
  let feed = SpeechAudioFeed()
  /// Au-delà, la capture est tenue pour morte.
  private static let muteLimit: TimeInterval = 3.0
  /// La prochaine vérification de la capture, remplaçable par un test.
  var watchLater: (@escaping () -> Void) -> Void = { work in
    DispatchQueue.main.asyncAfter(deadline: .now() + 1.0, execute: work)
  }
  private var recognizer: SFSpeechRecognizer?
  private var request: SFSpeechAudioBufferRecognitionRequest?
  private var task: SFSpeechRecognitionTask?
  private var channel: Channel?
  /// The listener of this opening's audio, if it asked for one.
  private var audio: Channel?
  /// Numbers the physical captures: a new engine is a new capture, a new task is not.
  private var captures = 0
  private var running = false
  private var starting = false
  private var tapInstalled = false
  /// Native tasks, permission callbacks and stop timers all belong to one opening.
  /// Rust's session alone cannot reject a stale native callback that targets this singleton.
  private var generation: UInt64 = 0
  private var startCompletion: ((JsonObject) -> Void)?
  private var stopCompletion: ((JsonObject) -> Void)?
  private var lastText = ""

  private init() {}

  /// Reserve the opening before either permission prompt. A stop during a prompt cancels
  /// this opening; a later grant must not reopen a microphone the person has stopped.
  func start(
    locale asked: String?, channel: Channel, audio: Channel? = nil,
    done: @escaping (JsonObject) -> Void
  ) {
    guard !running && !starting && stopCompletion == nil else {
      done(["kind": "speech_refused", "code": "unavailable"])
      return
    }
    generation &+= 1
    let opening = generation
    starting = true
    startCompletion = done
    self.audio = audio
    switch AVCaptureDevice.authorizationStatus(for: .audio) {
    case .authorized:
      startWithSpeechPermission(locale: asked, channel: channel, opening: opening)
    case .notDetermined:
      AVCaptureDevice.requestAccess(for: .audio) { granted in
        DispatchQueue.main.async {
          guard self.generation == opening && self.starting else { return }
          if granted {
            self.startWithSpeechPermission(locale: asked, channel: channel, opening: opening)
          } else {
            self.failStart(["kind": "speech_refused", "code": "not_authorized"], opening: opening)
          }
        }
      }
    case .denied, .restricted:
      failStart(["kind": "speech_refused", "code": "denied"], opening: opening)
    @unknown default:
      failStart(["kind": "speech_refused", "code": "denied"], opening: opening)
    }
  }

  private func startWithSpeechPermission(locale asked: String?, channel: Channel, opening: UInt64) {
    guard generation == opening && starting else { return }
    switch SFSpeechRecognizer.authorizationStatus() {
    case .authorized:
      startAuthorized(locale: asked, channel: channel, opening: opening)
    case .notDetermined:
      SFSpeechRecognizer.requestAuthorization { status in
        DispatchQueue.main.async {
          guard self.generation == opening && self.starting else { return }
          if status == .authorized {
            self.startAuthorized(locale: asked, channel: channel, opening: opening)
          } else {
            self.failStart(["kind": "speech_refused", "code": "not_authorized"], opening: opening)
          }
        }
      }
    case .denied, .restricted:
      failStart(["kind": "speech_refused", "code": "denied"], opening: opening)
    @unknown default:
      failStart(["kind": "speech_refused", "code": "denied"], opening: opening)
    }
  }

  /// On-device recognition, with no silent server fallback.
  private func startAuthorized(locale asked: String?, channel: Channel, opening: UInt64) {
    guard generation == opening && starting else { return }
    guard let recognizer = onDeviceRecognizer(for: asked) else {
      failStart([
        "kind": "speech_refused", "code": "unsupported_locale",
        "locale": speechRequestedLocale(asked),
        "on_device_locales": onDeviceSpeechLocales(),
      ], opening: opening)
      return
    }
    guard recognizer.isAvailable else {
      failStart(["kind": "speech_refused", "code": "unavailable"], opening: opening)
      return
    }

    let request = SFSpeechAudioBufferRecognitionRequest()
    request.requiresOnDeviceRecognition = true
    request.shouldReportPartialResults = true

    let continuingCapture = tapInstalled && engine.isRunning
    if !continuingCapture {
      stopCapture()
      engine = AVAudioEngine()
      let session = AVAudioSession.sharedInstance()
      do {
        try session.setCategory(
          .playAndRecord, mode: .default,
          // .mixWithOthers : la voix de la page est jouée par le processus GPU de WebKit.
          // Une session non mélangeable l'interrompt — son horloge Web Audio se fige et la
          // réplique « saute » sans erreur (MESURÉ sur iPhone le 07/12/2026).
          options: [.defaultToSpeaker, .mixWithOthers, .allowBluetoothA2DP])
        try session.setActive(true)
      } catch {
        failStart(["kind": "speech_refused", "code": "unsupported"], opening: opening)
        return
      }
    }
    // Resolve the input format after activating the audio route, not on a stale route.
    let inputNode = engine.inputNode
    let format = inputNode.outputFormat(forBus: 0)
    let hardware = inputNode.inputFormat(forBus: 0)
    // A format that does not match the hardware makes `installTap` raise (not throw): refuse
    // the opening instead, so Rust can rearm on the next route rather than the app dying.
    guard format.sampleRate > 0, format.channelCount > 0,
          continuingCapture || hardware.sampleRate == format.sampleRate else {
      failStart(["kind": "speech_refused", "code": "unavailable"], opening: opening)
      return
    }

    self.recognizer = recognizer
    self.request = request
    self.channel = channel
    self.lastText = ""

    feed.expect()
    if !continuingCapture { captures += 1 }
    feed.attach(request, capture: captures)
    if let listener = audio {
      feed.listen(capture: captures) { slice in SpeechStream.deliver(slice, to: listener) }
    } else {
      feed.listen(capture: captures, send: nil)
    }
    if !continuingCapture {
      let capture = captures
      inputNode.installTap(onBus: 0, bufferSize: 1024, format: format) { [feed] buffer, _ in
        feed.receive(buffer, capture: capture)
      }
      tapInstalled = true

      engine.prepare()
      do {
        try engine.start()
      } catch {
        failStart(["kind": "speech_refused", "code": "unsupported"], opening: opening)
        return
      }
    }
    running = true
    task = recognizer.recognitionTask(with: request) { [weak self, feed] result, error in
      // Recognition callbacks are not the main queue. Detach BEFORE enqueuing UI
      // cleanup or a syllable arriving while main is busy would hit a final request.
      // Identity protects a new request from a delayed callback of the previous task.
      if error != nil || result?.isFinal == true { feed.hold(ifCurrent: request) }
      self?.handle(result: result, error: error, opening: opening)
    }
    starting = false
    let done = startCompletion
    startCompletion = nil
    done?(["kind": "speech_stream", "state": "started"])
    watchCapture(opening: opening)
  }

  /// One slice of the capture, in the words `SpeechAudio` reads on the Rust side.
  private static func deliver(_ slice: SpeechAudioCopy.Slice, to listener: Channel) {
    let payload: JsonObject = [
      "capture": slice.capture, "taux": slice.rate, "debut": slice.start, "pcm": slice.pcm,
    ]
    listener.send(payload)
  }

  /// Un changement de route (la lecture qui démarre, un casque) arrête `AVAudioEngine` sans
  /// rien dire, et la reconnaissance attend alors un son qui n'arrive plus : le micro paraît
  /// coupé. On le constate, on rend le final avec sa cause, et on ferme : Rust rouvre.
  private func watchCapture(opening: UInt64) {
    watchLater { [weak self] in
      guard let self = self, self.generation == opening && self.running else { return }
      if self.engine.isRunning && self.feed.silentFor() <= SpeechStream.muteLimit {
        self.watchCapture(opening: opening)
        return
      }
      let cause = self.engine.isRunning ? "capture_muette" : "moteur_arrete"
      self.send(text: self.lastText, final: true, cause: cause)
      self.teardown()
    }
  }

  private func failStart(_ reply: JsonObject, opening: UInt64) {
    guard generation == opening else { return }
    let done = startCompletion
    startCompletion = nil
    teardown()
    done?(reply)
  }

  /// Stop capture immediately, then wait for the last recognition result (bounded to 2 s).
  func stop(done: @escaping (JsonObject) -> Void) {
    if let previous = stopCompletion {
      stopCompletion = { reply in previous(reply); done(reply) }
      return
    }
    guard running || starting || tapInstalled else {
      done(["kind": "speech_stream", "state": "stopped"])
      return
    }
    if starting || !running {
      teardown()
      done(["kind": "speech_stream", "state": "stopped"])
      return
    }
    let opening = generation
    running = false
    stopCompletion = done
    stopCapture()
    request?.endAudio()
    DispatchQueue.main.asyncAfter(deadline: .now() + 2.0) { [weak self] in
      guard let self = self, self.generation == opening else { return }
      if self.stopCompletion != nil {
        self.send(text: self.lastText, final: true)
        self.teardown()
      }
    }
  }

  private func handle(result: SFSpeechRecognitionResult?, error: Error?, opening: UInt64) {
    DispatchQueue.main.async {
      guard self.generation == opening && (self.running || self.stopCompletion != nil) else {
        return
      }
      if error != nil {
        self.send(text: self.lastText, final: true)
        self.finishRecognition()
        return
      }
      guard let result = result else { return }
      let text = result.bestTranscription.formattedString
      self.lastText = text
      if result.isFinal {
        self.send(text: text, final: true)
        self.finishRecognition()
      } else if self.running {
        self.send(text: text, final: false)
      }
    }
  }

  /// Final means the recognition task ended, not permission to drop the next syllables.
  /// Rust still decides whether to rearm; absent that decision, capture closes after 5 s.
  private func finishRecognition() {
    if stopCompletion != nil { teardown(); return }
    generation &+= 1
    let holding = generation
    running = false
    let old = task
    task = nil
    request = nil
    channel = nil
    recognizer = nil
    old?.cancel()
    DispatchQueue.main.asyncAfter(deadline: .now() + 5.0) { [weak self] in
      guard let self = self, self.generation == holding && !self.running && !self.starting else { return }
      self.teardown()
    }
  }

  private func send(text: String, final: Bool, cause: String? = nil) {
    guard let channel = channel else { return }
    var payload: JsonObject = ["texte": text, "final": final]
    if let cause = cause { payload["cause"] = cause }
    channel.send(payload)
  }

  /// One idempotent capture cleanup, including natural finals and failed engine starts.
  private func stopCapture() {
    feed.stop()
    engine.stop()
    if tapInstalled {
      engine.inputNode.removeTap(onBus: 0)
      tapInstalled = false
    }
    // AVAudioSession belongs to the whole app, including TTS. Stopping this microphone
    // is not permission to deactivate a session another output is still using.
  }

  private func teardown() {
    // Invalidate before cancel(): cancellation itself can deliver another callback.
    generation &+= 1
    let completion = stopCompletion
    let opening = startCompletion
    stopCompletion = nil
    startCompletion = nil
    starting = false
    running = false
    stopCapture()
    let oldTask = task
    task = nil
    request = nil
    channel = nil
    audio = nil
    recognizer = nil
    oldTask?.cancel()
    opening?(["kind": "speech_refused", "code": "unavailable"])
    completion?(["kind": "speech_stream", "state": "stopped"])
  }
}

extension ThisDevicePlugin {
  /// Ouvre une session de reconnaissance en flux (voir `SpeechStream`).
  @objc public func speechStreamStart(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(SpeechStreamStartArgs.self)
    // Tauri calls plugins on its `ipc` queue, while the stream's callbacks, stop timers and
    // permission continuations run on main. One queue for the engine: main.
    DispatchQueue.main.async {
      SpeechStream.shared.start(
        locale: args.locale, channel: args.channel, audio: args.audio
      ) { reply in
        invoke.resolve(reply)
      }
    }
  }

  /// Ferme la session de reconnaissance en flux. Fermer un flux qui ne tourne pas n'est pas une
  /// erreur.
  @objc public func speechStreamStop(_ invoke: Invoke) {
    DispatchQueue.main.async {
      SpeechStream.shared.stop { reply in
        invoke.resolve(reply)
      }
    }
  }
}

/// Ancre de l'éditeur de liens — voir `ThisDevicePlugin.famillesAncrees`.
///
/// Un `#selector(Foo.bar)` ne produit pas une référence au SYMBOLE de `bar` : il produit une
/// chaîne. Le dead-strip retire donc l'objet entier, et le pont répond « No command bar found
/// for plugin this-device ». Mesuré le 13/11/2026 sur un iPhone 16 Pro : dix-huit méthodes de
/// familles compilaient, étaient listées dans `famillesLiees`, et étaient **absentes du binaire**.
/// Référencer une CLASSE de ce fichier garde son objet — donc ses méthodes.
final class FamilleSpeech: NSObject {}
