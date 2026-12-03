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
  case .denied: return Etat.denied.fil
  case .restricted: return Etat.restricted.fil
  case .notDetermined: return Etat.prompt.fil
  // A state the system adds later is not known to be allowed: fail closed.
  @unknown default: return Etat.unknown.fil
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
  /// Answers `{"kind":"speech_status","state":...}` with the shared `Etat` vocabulary.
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

private struct SpeechStreamStartArgs: Decodable {
  let locale: String?
  let channel: Channel
}

/// Une session de reconnaissance en flux. Garde l'engine, le reconnaisseur et la tâche vivants
/// jusqu'à l'arrêt ; les partiels traversent le canal, sur la file principale.
final class SpeechStream {
  static let shared = SpeechStream()

  private let engine = AVAudioEngine()
  private var recognizer: SFSpeechRecognizer?
  private var request: SFSpeechAudioBufferRecognitionRequest?
  private var task: SFSpeechRecognitionTask?
  private var channel: Channel?
  private var running = false
  private var stopCompletion: ((JsonObject) -> Void)?
  private var lastText = ""

  private init() {}

  /// Démarre l'écoute en flux. Le complétion répond une fois l'engine parti (ou refusé) ; les
  /// partiels arrivent ensuite par le canal. Même modèle de permission que l'existant : le micro
  /// d'abord (`AVAudioEngine` en a besoin), puis la reconnaissance, chacun demandé au premier
  /// appel et jamais redemandé une fois refusé au niveau du système.
  func start(locale asked: String?, channel: Channel, done: @escaping (JsonObject) -> Void) {
    guard !running else {
      done(["kind": "speech_refused", "code": "unavailable"])
      return
    }
    switch AVCaptureDevice.authorizationStatus(for: .audio) {
    case .authorized:
      startWithSpeechPermission(locale: asked, channel: channel, done: done)
    case .notDetermined:
      AVCaptureDevice.requestAccess(for: .audio) { granted in
        DispatchQueue.main.async {
          if granted {
            self.startWithSpeechPermission(locale: asked, channel: channel, done: done)
          } else {
            done(["kind": "speech_refused", "code": "not_authorized"])
          }
        }
      }
    case .denied, .restricted:
      done(["kind": "speech_refused", "code": "denied"])
    @unknown default:
      done(["kind": "speech_refused", "code": "denied"])
    }
  }

  /// La permission du micro est accordée : il reste celle de la reconnaissance vocale.
  private func startWithSpeechPermission(
    locale asked: String?, channel: Channel, done: @escaping (JsonObject) -> Void
  ) {
    switch SFSpeechRecognizer.authorizationStatus() {
    case .authorized:
      startAuthorized(locale: asked, channel: channel, done: done)
    case .notDetermined:
      SFSpeechRecognizer.requestAuthorization { status in
        DispatchQueue.main.async {
          if status == .authorized {
            self.startAuthorized(locale: asked, channel: channel, done: done)
          } else {
            done(["kind": "speech_refused", "code": "not_authorized"])
          }
        }
      }
    case .denied, .restricted:
      done(["kind": "speech_refused", "code": "denied"])
    @unknown default:
      done(["kind": "speech_refused", "code": "denied"])
    }
  }

  /// La reconnaissance elle-même, une fois la permission accordée. Même résolution de locale
  /// que la transcription de fichier (`onDeviceRecognizer`), et même `onDevice` par défaut
  /// (`requiresOnDeviceRecognition`) : aucun repli serveur silencieux.
  private func startAuthorized(
    locale asked: String?, channel: Channel, done: @escaping (JsonObject) -> Void
  ) {
    guard let recognizer = onDeviceRecognizer(for: asked) else {
      done([
        "kind": "speech_refused", "code": "unsupported_locale",
        "locale": speechRequestedLocale(asked),
        "on_device_locales": onDeviceSpeechLocales(),
      ])
      return
    }
    guard recognizer.isAvailable else {
      done(["kind": "speech_refused", "code": "unavailable"])
      return
    }

    let request = SFSpeechAudioBufferRecognitionRequest()
    request.requiresOnDeviceRecognition = true
    request.shouldReportPartialResults = true

    let inputNode = engine.inputNode
    let format = inputNode.outputFormat(forBus: 0)
    guard format.sampleRate > 0 else {
      done(["kind": "speech_refused", "code": "unsupported"])
      return
    }

    let session = AVAudioSession.sharedInstance()
    do {
      try session.setCategory(.playAndRecord, mode: .default, options: [.defaultToSpeaker])
      try session.setActive(true)
    } catch {
      done(["kind": "speech_refused", "code": "unsupported"])
      return
    }

    self.recognizer = recognizer
    self.request = request
    self.channel = channel
    self.running = true
    self.lastText = ""

    inputNode.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in
      request.append(buffer)
    }

    engine.prepare()
    do {
      try engine.start()
    } catch {
      self.teardown()
      done(["kind": "speech_refused", "code": "unsupported"])
      return
    }

    task = recognizer.recognitionTask(with: request) { [weak self] result, error in
      self?.handle(result: result, error: error)
    }

    done(["kind": "speech_stream", "state": "started"])
  }

  /// Arrête l'écoute : `endAudio` rend le dernier partiel, puis le moteur se referme.
  func stop(done: @escaping (JsonObject) -> Void) {
    guard running else {
      done(["kind": "speech_stream", "state": "stopped"])
      return
    }
    running = false
    stopCompletion = done
    request?.endAudio()
    engine.stop()
    engine.inputNode.removeTap(onBus: 0)
    try? AVAudioSession.sharedInstance().setActive(false, options: [.notifyOthersOnDeactivation])
    // `endAudio` rend le dernier partiel via `handle` ; s'il ne vient pas, on répond quand même.
    DispatchQueue.main.asyncAfter(deadline: .now() + 2.0) { [weak self] in
      self?.finishStop()
    }
  }

  private func handle(result: SFSpeechRecognitionResult?, error: Error?) {
    DispatchQueue.main.async {
      guard self.running || self.stopCompletion != nil else { return }
      if let error = error {
        // Un échec réel : le dernier partiel part (`final:true`) avec ce qu'on a déjà, et
        // l'avis « télécharge la dictée » sera produit par l'app, jamais en préventif.
        _ = error
        self.send(text: self.lastText, final: true)
        self.teardown()
        return
      }
      guard let result = result else { return }
      let text = result.bestTranscription.formattedString
      self.lastText = text
      if result.isFinal {
        self.send(text: text, final: true)
        self.teardown()
      } else if self.running {
        self.send(text: text, final: false)
      }
    }
  }

  private func send(text: String, final: Bool) {
    guard let channel = channel else { return }
    channel.send(["texte": text, "final": final] as JsonObject)
  }

  private func finishStop() {
    if stopCompletion != nil {
      teardown()
    }
  }

  private func teardown() {
    let completion = stopCompletion
    stopCompletion = nil
    running = false
    task?.cancel()
    task = nil
    request = nil
    channel = nil
    recognizer = nil
    completion?(["kind": "speech_stream", "state": "stopped"])
  }
}

extension ThisDevicePlugin {
  /// Ouvre une session de reconnaissance en flux (voir `SpeechStream`).
  @objc public func speechStreamStart(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(SpeechStreamStartArgs.self)
    SpeechStream.shared.start(locale: args.locale, channel: args.channel) { reply in
      invoke.resolve(reply)
    }
  }

  /// Ferme la session de reconnaissance en flux. Fermer un flux qui ne tourne pas n'est pas une
  /// erreur.
  @objc public func speechStreamStop(_ invoke: Invoke) {
    SpeechStream.shared.stop { reply in
      invoke.resolve(reply)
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
