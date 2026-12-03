// TYPECHECK-ONLY FAKE Tauri API. Outside the iOS Sources/SPM target. Never link this fake
// module into a product or report it as a Tauri integration result.
// This fixture admits the real iOS Swift sources against Apple SDK signatures without fetching
// the Tauri package. Its methods do not run; parseArgs intentionally traps if executed.
// It proves no link, real Tauri API compatibility, OS authorization, entitlement, or hardware.

import Foundation
import UIKit
public typealias JsonObject = [String: Any]
@objc public class Invoke: NSObject {
  public func parseArgs<T: Decodable>(_ type: T.Type) throws -> T { fatalError("typecheck only") }
  public func resolve<T: Encodable>(_ value: T) {}
  public func resolve(_ value: JsonObject) {}
  public func reject(_ reason: String) {}
}
public class Manager {
  public var viewController: UIViewController? { nil }
}
open class Plugin: NSObject {
  public let manager = Manager()
  public override init() { super.init() }
}
public struct Channel: Decodable {
  public func send(_ value: JsonObject) {}
}
public enum UIUtils {
  public static func centerPopover(rootViewController: UIViewController, popoverController: UIActivityViewController) {}
}
