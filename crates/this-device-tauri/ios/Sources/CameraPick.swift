// One photo taken BY THE PERSON, in the system viewfinder (UIImagePickerController, source
// `.camera`): they see what they frame, they press the shutter, or they cancel. The blind
// capture without a viewfinder is `CameraCapture.swift`, kept for the agent's tool.
//
// NO TAURI IMPORT, on purpose: this file is type-checked on its own with the iOS SDK, with the
// other engines (`xcrun --sdk iphoneos swiftc -typecheck -target arm64-apple-ios17.0
// CameraCapture.swift CameraPick.swift …`, as the CI job « Swift (moteurs iOS) » does). The
// selector that parses the arguments and resolves the invocation lives in `camera_mic.swift`.
//
// Info.plist: `NSCameraUsageDescription`, the same key `cameraCapturePhoto` requires (declared
// by the `camera` capability). iOS ends the app without it, so it is checked first.
//
// Storage: the photo stays in memory for the duration of the call, is written to no file and is
// not added to the library. It is re-encoded from its pixels, so no EXIF (no GPS) leaves.

import AVFoundation
import Foundation
import UIKit

/// The size bound of the photo, in bytes before base64. Mirrored by `SHOT_BYTES_MAX` in
/// `families/camera_mic.rs`.
enum CameraPickBytes {
  static let maxImage = 2 * 1024 * 1024
}

/// The photo, as `families/camera_mic.rs` reads it (`Shot`).
struct PickedShot: Encodable {
  let mime = "image/jpeg"
  let data_base64: String
  let width: Int
  let height: Int
  let bytes: Int
}

/// The answers of `cameraPickPhoto` (`PickPhotoReply`): `kind` names the variant.
enum CameraPickReply: Encodable {
  case picked(PickedShot)
  case cancelled
  case error(code: String)

  private enum Key: String, CodingKey {
    case kind, items, code
  }

  func encode(to encoder: Encoder) throws {
    var c = encoder.container(keyedBy: Key.self)
    switch self {
    case let .picked(shot):
      try c.encode("picked", forKey: .kind)
      try c.encode([shot], forKey: .items)
    case .cancelled:
      try c.encode("cancelled", forKey: .kind)
    case let .error(code):
      try c.encode("error", forKey: .kind)
      try c.encode(code, forKey: .code)
    }
  }
}

/// One viewfinder presentation. It keeps itself alive until it answers: the picker holds its
/// delegate weakly.
final class CameraPickSession: NSObject, UIImagePickerControllerDelegate,
  UINavigationControllerDelegate
{
  /// One viewfinder at a time: a second call is refused, not queued. Main thread only.
  private static var active: CameraPickSession?

  private let maxPx: Int
  private let quality: CGFloat
  private let done: (CameraPickReply) -> Void

  private init(maxPx: Int, quality: Double, done: @escaping (CameraPickReply) -> Void) {
    // Same bounds as `checked_photo` on the Rust side.
    self.maxPx = min(max(maxPx, 64), 4096)
    self.quality = CGFloat(min(max(quality, 0.1), 1.0))
    self.done = done
  }

  /// Main thread. `done` is called exactly once, on the main thread.
  static func start(
    maxPx: Int,
    quality: Double,
    presenter: UIViewController?,
    done: @escaping (CameraPickReply) -> Void
  ) {
    // The simulator, and a device whose camera is restricted away.
    guard UIImagePickerController.isSourceTypeAvailable(.camera) else {
      done(.error(code: "unsupported"))
      return
    }
    guard Bundle.main.object(forInfoDictionaryKey: "NSCameraUsageDescription") != nil else {
      done(.error(code: "internal"))
      return
    }
    guard active == nil, let presenter = presenter else {
      done(.error(code: "unavailable"))
      return
    }
    let session = CameraPickSession(maxPx: maxPx, quality: quality, done: done)
    // Reserved before the permission question, so a second call cannot slip in behind it.
    active = session

    switch AVCaptureDevice.authorizationStatus(for: .video) {
    case .authorized:
      session.present(from: presenter)
    case .notDetermined:
      // The person pressed the button: asking here is their gesture, not a surprise.
      AVCaptureDevice.requestAccess(for: .video) { granted in
        DispatchQueue.main.async {
          if granted {
            session.present(from: presenter)
          } else {
            session.finish(.error(code: "not_authorized"))
          }
        }
      }
    default:
      // Already refused, or restricted: a prompt would show nothing, Settings is the way.
      session.finish(.error(code: "denied"))
    }
  }

  private func present(from presenter: UIViewController) {
    // Presenting over a controller that already presents something fails without a word, and
    // this session would then wait for ever: go to the top of the stack.
    var top = presenter
    while let next = top.presentedViewController, !next.isBeingDismissed {
      top = next
    }
    guard top.viewIfLoaded?.window != nil, top.presentedViewController == nil else {
      finish(.error(code: "unavailable"))
      return
    }
    let picker = UIImagePickerController()
    picker.sourceType = .camera
    picker.cameraCaptureMode = .photo
    picker.modalPresentationStyle = .fullScreen
    picker.delegate = self
    top.present(picker, animated: true)
  }

  func imagePickerControllerDidCancel(_ picker: UIImagePickerController) {
    picker.dismiss(animated: true)
    finish(.cancelled)
  }

  func imagePickerController(
    _ picker: UIImagePickerController,
    didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]
  ) {
    picker.dismiss(animated: true)
    guard let image = info[.originalImage] as? UIImage else {
      finish(.error(code: "internal"))
      return
    }
    // Resampling 12 Mpx is not for the main thread.
    DispatchQueue.global(qos: .userInitiated).async {
      let shot = CameraPickSession.encode(image, maxPx: self.maxPx, quality: self.quality)
      DispatchQueue.main.async {
        self.finish(shot.map { CameraPickReply.picked($0) } ?? .error(code: "internal"))
      }
    }
  }

  /// The photo, upright, its largest side at most `maxPx`, as JPEG below the byte bound: the
  /// side is halved until it fits.
  private static func encode(_ image: UIImage, maxPx: Int, quality: CGFloat) -> PickedShot? {
    // `size` is already oriented; drawing applies the camera's rotation to the pixels.
    let width = image.size.width * image.scale
    let height = image.size.height * image.scale
    let largest = max(width, height)
    guard largest > 0 else { return nil }
    var side = min(largest, CGFloat(maxPx))
    while side >= 64 {
      let ratio = side / largest
      let size = CGSize(
        width: max(1, (width * ratio).rounded()), height: max(1, (height * ratio).rounded()))
      let format = UIGraphicsImageRendererFormat.default()
      format.scale = 1
      let jpeg = UIGraphicsImageRenderer(size: size, format: format).jpegData(
        withCompressionQuality: quality
      ) { _ in
        image.draw(in: CGRect(origin: .zero, size: size))
      }
      if jpeg.count <= CameraPickBytes.maxImage {
        return PickedShot(
          data_base64: jpeg.base64EncodedString(),
          width: Int(size.width),
          height: Int(size.height),
          bytes: jpeg.count
        )
      }
      side = (side / 2).rounded(.down)
    }
    return nil
  }

  private func finish(_ reply: CameraPickReply) {
    guard CameraPickSession.active === self else { return }
    CameraPickSession.active = nil
    done(reply)
  }
}
