// On-device image generation (Apple Core ML), scaffolded on macOS.
//
// The bridge routes `imageGenerate`; the native side answers `not_supported_yet` until a real
// Core ML model is wired. No inference is attempted here.

import Foundation

enum MacImage {

    /// `imageGenerate` — scaffolded: answers `not_supported_yet` whatever the prompt, because
    /// there is no Core ML model behind the method yet. The argument shape is the contract's.
    static func generate(_ args: [String: Any]) -> String {
        return errorReply(code: "not_supported_yet")
    }
}
