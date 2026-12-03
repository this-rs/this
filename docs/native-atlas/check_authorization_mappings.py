#!/usr/bin/env python3
"""Check extracted Swift authorization mappings without accessing an OS permission.

Default: exact mapper/request bodies from the checked-out sources, with MOCK enums/stores.
This catches wire-state/scope/guard regressions; it is NOT a native authorization test.
Optional --sdk-typecheck: Apple SDK typechecking, macOS full module and iOS full module with
an explicitly fake Tauri API fixture. No link, Tauri integration or device result is claimed.
Requires macOS, swiftc, Python 3 and (for --sdk-typecheck) the selected Xcode iPhone SDK.
"""

from pathlib import Path
import argparse
import hashlib
import json
import re
import subprocess
import tempfile

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--output-dir", type=Path, help="Keep generated sources, hashes and logs here")
parser.add_argument("--sdk-typecheck", action="store_true", help="Also typecheck real Apple API calls; iOS uses the clearly marked fake Tauri fixture")
args = parser.parse_args()
# TemporaryDirectory only cleans a directory it creates itself, never a caller's output-dir.
temporary = None if args.output_dir else tempfile.TemporaryDirectory(prefix="this-auth-mappings-")
out = (args.output_dir or Path(temporary.name)).resolve()
out.mkdir(parents=True, exist_ok=True)
repo = Path(__file__).resolve().parents[2]
root = repo / "crates/this-device-tauri"
def source(rel):return (root/rel).read_text()
def extract(rel, marker, name):
 s=source(rel);a=s.index(marker);b=s.index('{',a);depth=1;i=b+1
 while depth:
  if s[i]=='{':depth+=1
  elif s[i]=='}':depth-=1
  i+=1
 header=s[a:b].replace('static func ','func ').replace('private func ','func ')
 header=re.sub(r'func \w+',f'func {name}',header,1)
 return header+s[b:i]
# Structural checks keep the operation gates coupled to the state mappers. These are source
# checks, not a proof of OS authorization or of the Rust consent gate.
static_checks = 0

def require_code(rel, marker, expected, absent=None):
    global static_checks
    body = extract(rel, marker, "checked")
    if expected not in body or (absent and absent in body):
        raise AssertionError(f"Native operation gate changed: {rel}: {marker}")
    static_checks += 1

for method in ("contactsList", "contactsGet", "contactsSearch"):
    require_code("ios/Sources/contacts.swift", f"@objc public func {method}(", "ContactsBridge.canRead(")
require_code("ios/Sources/contacts.swift", "@objc public func contactsCreate(",
             "authorizationStatus(for: .contacts) == .authorized", "ContactsBridge.canRead(")
require_code("ios/Sources/calendar.swift", "@objc public func calendarCreateEvent(", "CalendarAccess.canCreate()")
require_code("macos/Sources/calendar.swift", "static func createEvent(", "guard canCreate()")
for method in ("calendarEvents", "calendarCalendars", "calendarUpdateEvent", "calendarDeleteEvent"):
    require_code("ios/Sources/calendar.swift", f"@objc public func {method}(",
                 "CalendarAccess.statusName() == Etat.granted.fil")
for method in ("events", "calendars", "updateEvent", "deleteEvent"):
    require_code("macos/Sources/calendar.swift", f"static func {method}(", "currentState() == Etat.granted.fil")
for method in ("notificationsPost", "notificationsSchedule"):
    require_code("ios/Sources/notifications.swift", f"@objc public func {method}(", "NotificationStatus.canPost(state)")
for method in ("post", "schedule"):
    require_code("macos/Sources/notifications.swift", f"static func {method}(", "guard canPost(state)")
require_code("ios/Sources/local_network.swift", "@objc public func localNetworkStatus(", "Etat.unknown.fil", "LocalNetworkRecord")
require_code("macos/Sources/location.swift", "static func authorized(", "case .authorizedAlways, .authorizedWhenInUse: return true")

parts=['import Foundation',source('ios/Sources/Commun/Etat.swift'),'''
enum CNAuthorizationStatus { case authorized, limited, denied, restricted, notDetermined, future }
enum CLAuthorizationStatus { case authorizedAlways, authorizedWhenInUse, denied, restricted, notDetermined, future }
enum MacLocation { static var fixture = CLAuthorizationStatus.notDetermined; static func currentAuth() -> CLAuthorizationStatus { fixture } }
enum UNAuthorizationStatus { case authorized, provisional, ephemeral, denied, notDetermined, future }
enum AVAuthorizationStatus { case authorized, denied, restricted, notDetermined, future }
enum CMAuthorizationStatus { case authorized, denied, restricted, notDetermined, future }
enum SFSpeechRecognizerAuthorizationStatus { case authorized, denied, restricted, notDetermined, future }
enum PHAuthorizationStatus { case authorized, limited, denied, restricted, notDetermined, future }
enum CBManagerAuthorization { case allowedAlways, denied, restricted, notDetermined, future }
enum EKAuthorizationStatus { case fullAccess, authorized, writeOnly, denied, restricted, notDetermined, future }
''']
for rel,marker,name in [
 ('ios/Sources/camera_mic.swift','static func name(','iosCaptureState'),
 ('macos/Sources/camera_mic.swift','private static func authName(','macCaptureState'),
 ('ios/Sources/photos.swift','static func name(','iosPhotosState'),
 ('macos/Sources/photos.swift','static func stateName(','macPhotosState'),
 ('ios/Sources/motion_activity.swift','static func name(','iosMotionState'),
 ('ios/Sources/speech.swift','private func speechStateName(','iosSpeechState'),
 ('macos/Sources/speech.swift','private static func authName(','macSpeechState'),
 ('ios/Sources/ThisDevicePlugin.swift','static func name(','iosBluetoothState'),
 ('ios/Sources/location.swift','static func name(','iosLocationState'),
 ('ios/Sources/contacts.swift','static func state(','contactsState'),
 ('ios/Sources/contacts.swift','static func canRead(','contactsCanRead'),
 ('ios/Sources/calendar.swift','static func stateName(','iosCalendarState'),
 ('macos/Sources/calendar.swift','static func stateName(','macCalendarState'),
 ('ios/Sources/notifications.swift','static func name(','iosNotificationsState'),
 ('ios/Sources/notifications.swift','static func canPost(','iosNotificationsCanPost'),
 ('macos/Sources/notifications.swift','static func stateName(','macNotificationsState'),
 ('macos/Sources/notifications.swift','static func canPost(','macNotificationsCanPost'),
 ('macos/Sources/location.swift','static func permissionName(','macLocationState'),
 ('macos/Sources/location.swift','static func authorized(','macLocationStreamAuthorized'),
 ('macos/Sources/local_network.swift','static func currentState(','macLocalNetworkState')]:
 parts.append(extract(rel,marker,name))
for rel, marker in [
    ('ios/Sources/health.swift', 'struct HealthRequestArgs:'),
    ('ios/Sources/health.swift', 'struct HealthStatusArgs:'),
    ('ios/Sources/calendar.swift', 'struct CalendarRequestArgs:'),
]:
    text = source(rel)
    start = text.index(marker)
    end = text.index('}', start) + 1  # These declarations contain fields only.
    parts.append(text[start:end])
parts.append('''
struct Reply { let state: String?; let code: String?; static func status(state: String) -> Reply { Reply(state:state,code:nil) }; static func error(code: String) -> Reply { Reply(state:nil,code:code) } }
class Invoke {
 let data: Data; var reply: Reply?
 init(_ json: String) { data=Data(json.utf8) }
 func parseArgs<T: Decodable>(_ type:T.Type) throws -> T { try JSONDecoder().decode(type,from:data) }
 func resolve(_ value:Reply) { reply=value }
}
struct HKObjectType: Hashable { let id: String; static func workoutType() -> HKObjectType { HKObjectType(id:"workout") } }
enum HealthQuantity: String { case stepCount="step_count", heartRate="heart_rate", bodyMass="body_mass"; var type: HKObjectType { HKObjectType(id:rawValue) } }
class HKHealthStore {
 static func isHealthDataAvailable() -> Bool { true }
 var read = Set<HKObjectType>(); var shares = Set<HKObjectType>(); var calls=0
 func requestAuthorization(toShare: Set<HKObjectType>, read: Set<HKObjectType>, completion: (Bool,Error?)->Void) { self.read=read;self.shares=toShare;calls += 1 }
}
enum HealthKitSession { static let store=HKHealthStore() }
''')
parts.append(extract('ios/Sources/health.swift','@objc public func healthRequest(','probeHealthRequest').replace('@objc public ',''))
parts.append(extract('ios/Sources/health.swift','@objc public func healthStatus(','probeHealthStatus').replace('@objc public ',''))
parts.append('''
var checks=0
func expect<T: Equatable>(_ got:T, _ expected:T, _ name:String) { precondition(got == expected, "\\(name): \\(got) != \\(expected)"); checks += 1 }
expect(Etat.allCases.map(\\.rawValue), ["granted","denied","limited","prompt","unsupported","restricted","not_observable","provisional","ephemeral","write_only","unknown"], "ordered wire states")
expect(iosCaptureState(.restricted),"restricted","iOS capture restriction")
expect(macCaptureState(.restricted),"restricted","Mac capture restriction")
expect(iosCaptureState(.future),"unknown","iOS capture future")
expect(macCaptureState(.future),"unknown","Mac capture future")
expect(iosPhotosState(.restricted),"restricted","iOS photos restriction")
expect(macPhotosState(.restricted),"restricted","Mac photos restriction")
expect(iosPhotosState(.limited),"limited","iOS photos selected")
expect(macPhotosState(.limited),"limited","Mac photos selected")
expect(iosPhotosState(.future),"unknown","iOS photos future")
expect(macPhotosState(.future),"unknown","Mac photos future")
expect(iosMotionState(.restricted),"restricted","iOS motion restriction")
expect(iosMotionState(.future),"unknown","iOS motion future")
expect(iosSpeechState(.restricted),"restricted","iOS speech restriction")
expect(macSpeechState(.restricted),"restricted","Mac speech restriction")
expect(iosSpeechState(.future),"unknown","iOS speech future")
expect(macSpeechState(.future),"unknown","Mac speech future")
expect(iosBluetoothState(.restricted),"restricted","iOS Bluetooth restriction")
expect(iosBluetoothState(.future),"unknown","iOS Bluetooth future")
expect(iosBluetoothState(nil),"unknown","iOS Bluetooth absent observation")
expect(iosLocationState(.restricted,capability:"location"),"restricted","iOS location restriction")
expect(iosLocationState(.future,capability:"location"),"unknown","iOS location future")
expect(contactsState(.limited),"limited","contacts limited")
expect(contactsCanRead(.limited),true,"contacts limited read")
for s in [CNAuthorizationStatus.denied,.restricted,.notDetermined,.future] { expect(contactsCanRead(s),false,"contacts fail closed") }
expect(contactsState(.restricted),"restricted","contacts restriction")
expect(contactsState(.future),"unknown","contacts future")
let modernMacCalendar: Bool
if #available(macOS 14.0, *) { modernMacCalendar = true } else { modernMacCalendar = false }
for state in [EKAuthorizationStatus.fullAccess,.authorized] {
 expect(iosCalendarState(state),"granted","iOS calendar full")
 expect(macCalendarState(state),(modernMacCalendar || state == .authorized) ? "granted" : "unknown","Mac calendar full")
}
expect(iosCalendarState(.writeOnly),"write_only","iOS write only")
expect(macCalendarState(.writeOnly),modernMacCalendar ? "write_only" : "unknown","Mac write only")
expect(iosCalendarState(.restricted),"restricted","iOS calendar restriction")
expect(macCalendarState(.restricted),"restricted","Mac calendar restriction")
expect(iosCalendarState(.future),"unknown","iOS calendar future")
expect(macCalendarState(.future),"unknown","Mac calendar future")
expect(iosNotificationsState(.provisional),"provisional","iOS provisional")
expect(iosNotificationsState(.ephemeral),"ephemeral","iOS ephemeral")
expect(macNotificationsState(.provisional),"provisional","Mac provisional")
expect(iosNotificationsState(.future),"unknown","iOS notification future")
expect(macNotificationsState(.future),"unknown","Mac notification future")
for s in Etat.allCases {
 let mayPost=["granted","provisional","ephemeral"].contains(s.rawValue)
 expect(iosNotificationsCanPost(s.rawValue),mayPost,"iOS post closed set")
 expect(macNotificationsCanPost(s.rawValue),mayPost,"Mac post closed set")
}
expect(macLocationState(.authorizedWhenInUse,capability:"location_always"),"granted","Mac equivalent scope")
expect(macLocationState(.restricted,capability:"location"),"restricted","Mac location restriction")
expect(macLocationState(.future,capability:"location"),"unknown","Mac location future")
expect(macLocalNetworkState(),"unknown","Mac passive local network")
for state in [CLAuthorizationStatus.authorizedAlways,.authorizedWhenInUse,.denied,.restricted,.notDetermined,.future] {
 MacLocation.fixture = state
 expect(macLocationStreamAuthorized(),state == .authorizedAlways || state == .authorizedWhenInUse,"Mac stream equivalent scope and closed gate")
}
let defaultCalendar = try JSONDecoder().decode(CalendarRequestArgs.self,from:Data("{}".utf8));expect(defaultCalendar.access ?? "full","full","calendar default")
let requests:[(String,[String],String?)] = [
 ("{\\"quantities\\":[\\"step_count\\"]}",["step_count"],nil),
 ("{\\"quantities\\":[],\\"workouts\\":true}",["workout"],nil),
 ("{\\"quantities\\":[\\"heart_rate\\"],\\"workouts\\":true}",["heart_rate","workout"],nil),
 ("{\\"quantities\\":[],\\"workouts\\":false}",[],"internal"),
 ("{\\"quantities\\":[\\"bogus\\"],\\"workouts\\":true}",[],"not_supported")]
for (json,expected,error) in requests {
 let invoke=Invoke(json);let calls=HealthKitSession.store.calls
 try probeHealthRequest(invoke)
 if let error=error { expect(invoke.reply?.code,error,"health invalid scope");expect(HealthKitSession.store.calls,calls,"health no request on invalid scope") }
 else { expect(HealthKitSession.store.read.map(\\.id).sorted(),expected.sorted(),"health explicit read set");expect(HealthKitSession.store.shares.isEmpty,true,"health always read-only") }
}
let healthStatusInvoke=Invoke("{\\"quantity\\":\\"step_count\\"}");try probeHealthStatus(healthStatusInvoke)
expect(healthStatusInvoke.reply?.state,"not_observable","health read not observable")
print("PASS \\(checks) extracted-source assertions; mocked OS enums/stores, no native permission request")
''')

path = out / "native_authorization_probe.swift"
path.write_text("\n\n".join(parts))
files = sorted(str(p.relative_to(root)) for p in root.glob("ios/Sources/**/*.swift"))
files += sorted(str(p.relative_to(root)) for p in root.glob("macos/Sources/*.swift"))
report = {
    "kind": "extracted_source_mock_probe",
    "native_permission_test": False,
    "tauri_integration_test": False,
    "swiftc_version": subprocess.check_output(["/usr/bin/swiftc", "--version"], text=True).strip(),
    "structural_source_checks": static_checks,
    "sources_sha256": {f: hashlib.sha256((root / f).read_bytes()).hexdigest() for f in files},
}

def run(command, log_name):
    result = subprocess.run(command, cwd=repo, capture_output=True, text=True)
    (out / log_name).write_text(result.stdout + result.stderr)
    if result.returncode:
        print(result.stdout + result.stderr)
        raise SystemExit(result.returncode)
    return result.stdout.strip()

# Future mocked cases intentionally exercise @unknown default. Suppression is for the MOCK
# fixture only; real-SDK typechecking below always preserves all compiler diagnostics.
run(["/usr/bin/swiftc", "-suppress-warnings", "-module-cache-path", str(out / "mock-module-cache"),
     str(path), "-o", str(out / "native_authorization_probe")], "mock-build.log")
report["mock_probe_result"] = run([str((out / "native_authorization_probe").resolve())], "mock-result.log")
print(report["mock_probe_result"])
print(f"PASS {static_checks} structural source checks (not native permission tests)")

if args.sdk_typecheck:
    def sdk(name):
        return subprocess.check_output(["xcrun", "--sdk", name, "--show-sdk-path"], text=True).strip()

    mac_sdk, ios_sdk = sdk("macosx"), sdk("iphoneos")
    common = sorted(str(p) for p in (root / "ios/Sources/Commun").glob("*.swift"))
    mac = sorted(str(p) for p in (root / "macos/Sources").glob("*.swift"))
    ios = sorted(str(p) for p in (root / "ios/Sources").glob("*.swift"))
    run(["/usr/bin/swiftc", "-swift-version", "5", "-typecheck", "-module-name", "ThisDeviceMacOS",
         "-target", "arm64-apple-macosx13.0", "-sdk", mac_sdk,
         "-module-cache-path", str(out / "mac-module-cache"), *mac, *common], "mac-sdk-typecheck.log")
    stub_dir = out / "fake-tauri-module"
    stub_dir.mkdir(exist_ok=True)
    stub = root / "tests/fixtures/native_authorization_tauri_stub.swift"
    run(["/usr/bin/swiftc", "-swift-version", "5", "-emit-module", "-module-name", "Tauri",
         "-target", "arm64-apple-ios13.0", "-sdk", ios_sdk,
         "-module-cache-path", str(out / "ios-module-cache"), str(stub),
         "-emit-module-path", str(stub_dir / "Tauri.swiftmodule")], "fake-tauri-build.log")
    run(["/usr/bin/swiftc", "-swift-version", "5", "-typecheck", "-module-name", "ThisDeviceIOS",
         "-target", "arm64-apple-ios13.0", "-sdk", ios_sdk, "-I", str(stub_dir),
         "-module-cache-path", str(out / "ios-module-cache"), *ios, *common], "ios-sdk-typecheck-with-fake-tauri.log")
    report["sdk_typechecks"] = {
        "macos": {"sdk": mac_sdk, "target": "arm64-apple-macosx13.0", "swift_version": "5", "linked": False},
        "ios": {"sdk": ios_sdk, "target": "arm64-apple-ios13.0", "swift_version": "5", "tauri": "FAKE typecheck fixture only", "fake_tauri_fixture_sha256": hashlib.sha256(stub.read_bytes()).hexdigest(), "linked": False},
    }
    print("PASS Apple SDK typechecks (Swift 5); iOS FAKE Tauri fixture, no link/device/permission test")

(out / "proof.json").write_text(json.dumps(report, indent=2) + "\n")
if args.output_dir:
    print(f"Proof and full logs: {out.resolve()}")
