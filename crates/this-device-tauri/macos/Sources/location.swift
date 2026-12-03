// Location on macOS (CoreLocation): permission state, request, and one position fix.
//
// The delegate-based APIs block the calling thread via DispatchSemaphore — the Rust side
// calls from spawn_blocking, so this is safe.
//
// macOS differences from iOS:
// - `CLLocationManager().authorizationStatus` instance property (macOS 11+)
// - `requestWhenInUseAuthorization()` and `requestAlwaysAuthorization()` available macOS 10.15+
// - On macOS < 11, `.authorized` means `.authorizedAlways`; `.authorizedWhenInUse` exists macOS 11+
//
// Info.plist must include NSLocationUsageDescription on macOS. iOS-style usage strings do
// not replace this macOS prerequisite (Core Location authorization documentation).

import CoreLocation
import Foundation

/// How long the system may keep the person on the authorization prompt.
private let requestTimeoutSeconds: Double = 60

/// How long one position fix may take.
private let sampleTimeoutSeconds: Double = 10

// MARK: - Public API (called from dispatch.swift)

enum MacLocation {
    /// The current authorization state, in contract words.
    static func currentState() -> String {
        return permissionName(currentAuth(), capability: "location")
    }

    /// L'état d'une capacité de localisation nommée, dans la forme du contrat.
    ///
    /// `currentState()` ne sait lire que `location` ; `locationStatus` reçoit la capacité dans
    /// ses arguments, comme `captureStatus`. Sans ce sélecteur, la carte promet `locationStatus`
    /// sur macOS et `dispatch.swift` ne le connaît pas — ce que `surface_parity` refuse.
    static func state(_ args: [String: Any]) -> String {
        let capability = args["capability"] as? String ?? "location"
        guard capability == "location" || capability == "location_always" else {
            return statusReply(state: Etat.unsupported.fil)
        }
        return statusReply(state: permissionName(currentAuth(), capability: capability))
    }

    /// Ask the person for location permission. Args: `{"capability": "location"|"location_always"}`.
    /// Blocks until the person answers or the timeout fires.
    static func request(_ args: [String: Any]) -> String {
        let capability = args["capability"] as? String ?? "location"
        guard capability == "location" || capability == "location_always" else {
            return statusReply(state: Etat.unsupported.fil)
        }

        let current = currentAuth()
        // On macOS When In Use and Always are functionally equivalent (Core Location).
        // A granted When In Use is not a pending iOS-style Always upgrade.
        let needsPrompt: Bool
        switch current {
        case .notDetermined:
            needsPrompt = true
        default:
            needsPrompt = false
        }

        guard needsPrompt else {
            return statusReply(state: permissionName(current, capability: capability))
        }

        // Blocking permission request via delegate.
        let session = LocationRequestSession(capability: capability, startStatus: current)
        let state = session.run(timeout: requestTimeoutSeconds)
        return statusReply(state: state)
    }

    /// One position fix. Args: `{"capability": "location"}` (ignored, here for contract parity).
    /// Blocks until a fix arrives or the timeout fires.
    static func sample(_ args: [String: Any]) -> String {
        guard CLLocationManager.locationServicesEnabled() else {
            return errorReply(code: ReplyCode.unavailable)
        }

        let auth = currentAuth()
        switch auth {
        case .authorizedAlways, .authorizedWhenInUse:
            break
        default:
            return errorReply(code: ReplyCode.notAuthorized)
        }

        let session = LocationSampleSession()
        return session.run(timeout: sampleTimeoutSeconds)
    }

    // MARK: - Internal

    static func currentAuth() -> CLAuthorizationStatus {
        if #available(macOS 11.0, *) {
            return CLLocationManager().authorizationStatus
        }
        return CLLocationManager.authorizationStatus()
    }

    /// macOS gives When In Use and Always functionally equivalent access for both selectors.
    static func permissionName(_ status: CLAuthorizationStatus, capability: String) -> String {
        switch status {
        case .authorizedAlways:
            return Etat.granted.fil
        case .authorizedWhenInUse:
            return Etat.granted.fil
        case .denied:
            return Etat.denied.fil
        case .restricted:
            return Etat.restricted.fil
        case .notDetermined:
            return Etat.prompt.fil
        @unknown default:
            return Etat.unknown.fil
        }
    }
}

// MARK: - Permission request (blocking with delegate)

/// Asks the system for location permission and blocks until the person answers.
private final class LocationRequestSession: NSObject, CLLocationManagerDelegate {
    private let capability: String
    private let startStatus: CLAuthorizationStatus
    private let manager = CLLocationManager()
    private let semaphore = DispatchSemaphore(value: 0)
    private var resultState: String?

    init(capability: String, startStatus: CLAuthorizationStatus) {
        self.capability = capability
        self.startStatus = startStatus
        super.init()
    }

    /// Blocks until the person answers or the timeout fires. Returns the permission state.
    func run(timeout: Double) -> String {
        // CLLocationManager delegate callbacks must be on a thread with a run loop.
        // We dispatch the request to the main thread and block this thread.
        DispatchQueue.main.async { [self] in
            manager.delegate = self
            manager.requestWhenInUseAuthorization()
        }

        let deadline = DispatchTime.now() + timeout
        if semaphore.wait(timeout: deadline) == .timedOut {
            DispatchQueue.main.sync { [self] in
                manager.delegate = nil
            }
            return MacLocation.permissionName(MacLocation.currentAuth(), capability: capability)
        }
        return resultState ?? MacLocation.permissionName(MacLocation.currentAuth(), capability: capability)
    }

    // macOS 11+
    @available(macOS 11.0, *)
    func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
        decided(manager.authorizationStatus)
    }

    // macOS 10.15
    func locationManager(_ manager: CLLocationManager, didChangeAuthorization status: CLAuthorizationStatus) {
        decided(status)
    }

    private func decided(_ status: CLAuthorizationStatus) {
        // The system reports the state at once when the delegate is set: a status equal to the
        // one at start is not an answer yet.
        guard status != .notDetermined, status != startStatus else { return }
        resultState = MacLocation.permissionName(status, capability: capability)
        manager.delegate = nil
        semaphore.signal()
    }
}

// MARK: - Single position fix (blocking with delegate)

/// One position fix via `requestLocation()`, blocking until a fix arrives or timeout.
private final class LocationSampleSession: NSObject, CLLocationManagerDelegate {
    private let manager = CLLocationManager()
    private let semaphore = DispatchSemaphore(value: 0)
    private var result: String = errorReply(code: ReplyCode.timeout)
    private var finished = false

    override init() {
        super.init()
    }

    /// Blocks until a fix arrives or the timeout fires.
    func run(timeout: Double) -> String {
        DispatchQueue.main.async { [self] in
            manager.desiredAccuracy = kCLLocationAccuracyBest
            manager.delegate = self
            manager.requestLocation()
        }

        let deadline = DispatchTime.now() + timeout
        _ = semaphore.wait(timeout: deadline)

        DispatchQueue.main.sync { [self] in
            manager.delegate = nil
            manager.stopUpdatingLocation()
        }
        return result
    }

    func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
        guard !finished else { return }
        guard let location = locations.last(where: { $0.horizontalAccuracy >= 0 }),
              CLLocationCoordinate2DIsValid(location.coordinate) else { return }

        let tsMs = Int64((location.timestamp.timeIntervalSince1970 * 1000).rounded())
        finished = true
        result = encodeDictJson([
            "kind": "location",
            "latitude": location.coordinate.latitude,
            "longitude": location.coordinate.longitude,
            "accuracy_m": location.horizontalAccuracy,
            "ts_ms": tsMs,
        ] as [String: Any])
        semaphore.signal()
    }

    func locationManager(_ manager: CLLocationManager, didFailWithError error: Error) {
        guard !finished else { return }
        if let clError = error as? CLError {
            switch clError.code {
            case .denied:
                finished = true
                result = errorReply(code: ReplyCode.notAuthorized)
                semaphore.signal()
                return
            case .locationUnknown:
                // Transient: the system keeps trying. The timeout answers if no fix comes.
                return
            default:
                break
            }
        }
        finished = true
        result = errorReply(code: ReplyCode.unavailable)
        semaphore.signal()
    }
}

// MARK: - The stream of positions
//
// A port of the stream half of `ios/Sources/location.swift`. `locationSample` gives one point;
// a point does not say where one is going. The manager stays alive between calls, keeps the
// positions in a bounded buffer, and the caller re-reads them. A position is personal data:
// nothing here logs one.

private struct StreamFixOut: Encodable {
    let lat: Double
    let lon: Double
    let accuracy_m: Double
    let ts_ms: Int64
}

private struct StreamingReply: Encodable {
    let kind = "streaming"
    let accuracy: String
    let distance_filter_m: Double
}

private struct StoppedReply: Encodable {
    let kind = "stopped"
    let fixes: Int
}

private struct FixesReply: Encodable {
    let kind = "fixes"
    let fixes: [StreamFixOut]
}

/// The stream, kept for the life of the app: a `CLLocationManager` released stops delivering.
private final class MacLocationStream: NSObject, CLLocationManagerDelegate {
    static let shared = MacLocationStream()
    static let ringMax = 200

    private let manager = CLLocationManager()
    private var fixes: [StreamFixOut] = []
    private(set) var running = false

    override init() {
        super.init()
        manager.delegate = self
        manager.desiredAccuracy = kCLLocationAccuracyHundredMeters
    }

    static func accuracy(_ name: String) -> CLLocationAccuracy? {
        switch name {
        case "three_kilometers": return kCLLocationAccuracyThreeKilometers
        case "hundred_meters": return kCLLocationAccuracyHundredMeters
        case "ten_meters": return kCLLocationAccuracyNearestTenMeters
        case "best": return kCLLocationAccuracyBest
        case "best_for_navigation": return kCLLocationAccuracyBestForNavigation
        default: return nil
        }
    }

    func start(name: String, distanceFilter: Double) -> Bool {
        guard let accuracy = Self.accuracy(name) else { return false }
        manager.desiredAccuracy = accuracy
        manager.distanceFilter = distanceFilter
        running = true
        manager.startUpdatingLocation()
        return true
    }

    func stop() -> Int {
        manager.stopUpdatingLocation()
        running = false
        return fixes.count
    }

    func recent(sinceMs: Int64) -> [StreamFixOut] {
        fixes.filter { $0.ts_ms >= sinceMs }
    }

    func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
        for location in locations {
            fixes.append(
                StreamFixOut(
                    lat: location.coordinate.latitude,
                    lon: location.coordinate.longitude,
                    accuracy_m: location.horizontalAccuracy,
                    ts_ms: Int64((location.timestamp.timeIntervalSince1970 * 1000).rounded())
                )
            )
        }
        if fixes.count > Self.ringMax {
            fixes.removeFirst(fixes.count - Self.ringMax)
        }
    }

    /// The authorization in force: a stream that may not read must not be announced as started.
    ///
    /// When In Use and Always are functionally equivalent on macOS, for streams too.
    static func authorized() -> Bool {
        // Swift allows matching the cross-platform case in a switch, not constructing or
        // comparing .authorizedWhenInUse as an expression on the macOS SDK.
        switch MacLocation.currentAuth() {
        case .authorizedAlways, .authorizedWhenInUse: return true
        default: return false
        }
    }
}

// MARK: - Stream commands (called from dispatch.swift)

extension MacLocation {
    /// `locationStreamStart` — Args: `{"accuracy": "ten_meters", "distance_filter_m": 1}`.
    static func streamStart(_ args: [String: Any]) -> String {
        guard MacLocationStream.authorized() else {
            return errorReply(code: ReplyCode.notAuthorized)
        }
        let accuracy = (args["accuracy"] as? String) ?? "ten_meters"
        let distanceFilter = number(args["distance_filter_m"]) ?? 1
        return onMainSync {
            guard MacLocationStream.shared.start(name: accuracy, distanceFilter: distanceFilter) else {
                return errorReply(code: ReplyCode.internalError)
            }
            return encodeJson(StreamingReply(accuracy: accuracy, distance_filter_m: distanceFilter))
        }
    }

    /// `locationStreamStop` — Args: `{}`. Stopping a stream that is not running is not an error.
    static func streamStop(_ args: [String: Any]) -> String {
        return onMainSync {
            encodeJson(StoppedReply(fixes: MacLocationStream.shared.stop()))
        }
    }

    /// `locationRecent` — Args: `{"since_ms": ...}`. Empty means "nothing new", not a failure.
    static func recent(_ args: [String: Any]) -> String {
        let sinceMs = (number(args["since_ms"])).map { Int64($0) } ?? 0
        return onMainSync {
            encodeJson(FixesReply(fixes: MacLocationStream.shared.recent(sinceMs: sinceMs)))
        }
    }
}

/// A JSON number read as `Double`, whether the decoder handed back an `Int` or a `Double`.
private func number(_ value: Any?) -> Double? {
    if let double = value as? Double { return double }
    if let int = value as? Int { return Double(int) }
    return nil
}
