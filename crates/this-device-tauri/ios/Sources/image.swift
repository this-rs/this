// On-device image generation (Apple Core ML), scaffolded.
//
// The bridge routes `imageGenerate`; the native side answers `not_supported_yet` until a real
// Core ML model is wired. This file already carries the argument decoder of the contract, so the
// parity tests see the method as present and the caller can name `prompt`, `width`, `height`,
// `steps`, `negative_prompt` and `seed` without the bridge answering `internal`.

import Foundation
import Tauri

private struct ImageGenerateArgs: Decodable {
  let prompt: String
  let negativePrompt: String?
  let width: Int
  let height: Int
  let steps: Int
  let seed: Int?

  private enum CodingKeys: String, CodingKey {
    case prompt
    case negativePrompt = "negative_prompt"
    case width
    case height
    case steps
    case seed
  }
}

extension ThisDevicePlugin {
  /// Génère une image sur l'appareil (Apple Core ML). Scaffoldé : répond `not_supported_yet`
  /// tant que le vrai modèle n'est pas branché. Le décodeur d'arguments est celui du contrat ;
  /// aucune inférence n'est tentée ici.
  @objc public func imageGenerate(_ invoke: Invoke) throws {
    _ = try invoke.parseArgs(ImageGenerateArgs.self)
    invoke.resolve(Reply.error(code: "not_supported_yet"))
  }
}

/// Ancre de l'éditeur de liens — voir `ThisDevicePlugin.famillesAncrees`.
final class FamilleImage: NSObject {}
