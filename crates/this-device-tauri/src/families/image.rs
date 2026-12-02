//! The image-generation family: the pure part, checked on the host.
//!
//! Image generation is on-device computation (Apple Core ML), not a permission: there is no
//! system dialog, no Info.plist key, no sensor read. What exists today is the **scaffolding** —
//! the bridge routes `imageGenerate`, the native side answers `not_supported_yet` — and this
//! module owns the wire contract the real model will fill in, plus the argument bounds that
//! hold regardless of the engine.
//!
//! No Tauri, no native code: the wire answers and the argument checks, tested without a phone.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Longest prompt accepted, in Unicode scalars. Bounded so a runaway prompt cannot become a
/// runaway computation on the device.
pub const IMAGE_PROMPT_MAX: usize = 1_000;
/// Smallest side, in pixels. Below this a generated image is too small to be useful.
pub const IMAGE_DIM_MIN: u32 = 64;
/// Largest side, in pixels. On-device models are bounded; this keeps a caller from asking for
/// a poster on a phone.
pub const IMAGE_DIM_MAX: u32 = 1_024;
/// Most diffusion steps accepted. More steps cost more battery for no gain the device can
/// afford.
pub const IMAGE_STEPS_MAX: u32 = 50;

/// Why an image generation was not run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageRefusal {
    /// The bridge routes the method, but no Core ML model is wired yet. This is the answer the
    /// native stub sends today, and it is a refusal, not a panic.
    NotSupportedYet,
    /// The prompt is empty, blank, or longer than [`IMAGE_PROMPT_MAX`].
    Prompt,
    /// A dimension is outside [`IMAGE_DIM_MIN`]..=[`IMAGE_DIM_MAX`].
    Dimensions,
    /// The step count is outside 1..=[`IMAGE_STEPS_MAX`].
    Steps,
}

/// Every answer the native side sends for this family, tagged by `kind`.
///
/// The success shape is the contract the real model will fill in; the `error` shape is what the
/// scaffold returns today (`{"kind":"error","code":"not_supported_yet"}`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ImageReply {
    /// A generated image, as base64, with the dimensions, seed and model that produced it.
    Image {
        image_base64: String,
        width: u32,
        height: u32,
        seed: u64,
        model: String,
    },
    Error {
        code: ImageRefusal,
    },
}

/// The refusal an `imageGenerate` call must get, if any, before the native side is touched.
///
/// Missing `prompt` is caught earlier by the bridge's `missing_args` (as `missing_argument`),
/// because the caller can provide it; here the bounds and the blank prompt are checked, because
/// they cannot be fixed by an honest default.
pub fn check(method: &str, args: &Value) -> Option<ImageReply> {
    match method {
        "imageGenerate" => {
            let prompt = args.get("prompt").and_then(Value::as_str).unwrap_or("");
            if prompt.trim().is_empty() || prompt.trim().chars().count() > IMAGE_PROMPT_MAX {
                return Some(ImageReply::Error {
                    code: ImageRefusal::Prompt,
                });
            }
            for key in ["width", "height"] {
                if let Some(side) = args.get(key).and_then(Value::as_u64)
                    && !(IMAGE_DIM_MIN..=IMAGE_DIM_MAX).contains(&(side as u32))
                {
                    return Some(ImageReply::Error {
                        code: ImageRefusal::Dimensions,
                    });
                }
            }
            if let Some(steps) = args.get("steps").and_then(Value::as_u64)
                && !(1..=IMAGE_STEPS_MAX).contains(&(steps as u32))
            {
                return Some(ImageReply::Error {
                    code: ImageRefusal::Steps,
                });
            }
            None
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_scaffold_refusal_decodes_into_the_contract() {
        let reply: ImageReply =
            serde_json::from_str(r#"{"kind":"error","code":"not_supported_yet"}"#).unwrap();
        assert_eq!(
            reply,
            ImageReply::Error {
                code: ImageRefusal::NotSupportedYet
            }
        );
    }

    #[test]
    fn a_generated_image_decodes_its_shape() {
        let reply: ImageReply = serde_json::from_str(
            r#"{"kind":"image","image_base64":"AAEC","width":512,"height":512,"seed":7,"model":"stable-diffusion"}"#,
        )
        .unwrap();
        assert_eq!(
            reply,
            ImageReply::Image {
                image_base64: "AAEC".into(),
                width: 512,
                height: 512,
                seed: 7,
                model: "stable-diffusion".into(),
            }
        );
    }

    #[test]
    fn an_unknown_kind_is_refused_not_guessed() {
        assert!(serde_json::from_str::<ImageReply>(r#"{"kind":"camera","frames":[]}"#).is_err());
    }

    #[test]
    fn a_blank_or_oversized_prompt_is_refused() {
        assert_eq!(
            check("imageGenerate", &json!({ "prompt": "   " })),
            Some(ImageReply::Error {
                code: ImageRefusal::Prompt
            })
        );
        let long = "é".repeat(IMAGE_PROMPT_MAX + 1);
        assert_eq!(
            check("imageGenerate", &json!({ "prompt": long })),
            Some(ImageReply::Error {
                code: ImageRefusal::Prompt
            })
        );
    }

    #[test]
    fn the_default_dimensions_and_steps_pass() {
        assert_eq!(
            check(
                "imageGenerate",
                &json!({ "prompt": "un chat", "width": 512, "height": 512, "steps": 20 })
            ),
            None
        );
    }

    #[test]
    fn dimensions_and_steps_outside_their_bounds_are_refused() {
        assert_eq!(
            check(
                "imageGenerate",
                &json!({ "prompt": "un chat", "width": 0, "height": 512, "steps": 20 })
            ),
            Some(ImageReply::Error {
                code: ImageRefusal::Dimensions
            })
        );
        assert_eq!(
            check(
                "imageGenerate",
                &json!({ "prompt": "un chat", "width": 512, "height": 4096, "steps": 20 })
            ),
            Some(ImageReply::Error {
                code: ImageRefusal::Dimensions
            })
        );
        assert_eq!(
            check(
                "imageGenerate",
                &json!({ "prompt": "un chat", "width": 512, "height": 512, "steps": 0 })
            ),
            Some(ImageReply::Error {
                code: ImageRefusal::Steps
            })
        );
    }

    #[test]
    fn another_method_is_not_checked_by_this_family() {
        assert_eq!(check("faceIdConfirm", &json!({})), None);
    }
}
