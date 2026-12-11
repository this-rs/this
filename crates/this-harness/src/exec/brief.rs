//! Tool reference derived from the actual exposed surface, never a second catalog.

use crate::ToolSpec;

/// A compact reference. Descriptions and schemas stay in the tool surface (or in
/// on-demand discovery), not duplicated in the stable identity prompt.
pub fn tool_reference(specs: &[ToolSpec]) -> String {
    let mut names: Vec<_> = specs.iter().map(|spec| spec.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let mut text = format!("Direct tools: {}.", names.join(", "));
    if names.contains(&"execute") {
        text.push_str(
            " Other capabilities are NOT direct tools, even once discovered. Discover with execute \
             {\"op\":\"search\",\"query\":\"your task\",\"limit\":5}, then \
             {\"op\":\"describe\",\"name\":\"discovered_tool\"}. \
             Call one with execute {\"op\":\"call\",\"name\":\"discovered_tool\",\"args\":{}}. \
             Chain calls with {\"op\":\"call\",\"steps\":[{\"call\":\"discovered_tool\",\"args\":{},\"save\":\"result\"},\
             {\"select\":\"$result\",\"fields\":[\"id\",\"status\"]}]}. \
             End with select: only the projection returns, not intermediate results. \
             A refusal or needs_a_human is not success; never bypass it. \
             A pipeline is not a transaction: completed calls remain committed. \
             After interruption, inspect the journal and resume remaining steps, never blindly replay completed writes.",
        );
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn spec(name: &str) -> ToolSpec {
        ToolSpec {
            name: name.into(),
            description: "PRIVATE catalog text".into(),
            parameters: json!({}),
            parallel_safe: false,
        }
    }

    #[test]
    fn reference_names_exactly_the_passed_surface_without_catalog() {
        let surface = vec![spec("z"), spec("execute"), spec("a"), spec("z")];
        let text = tool_reference(&surface);
        assert!(text.starts_with("Direct tools: a, execute, z."));
        assert!(!text.contains("PRIVATE"));
        assert!(!text.contains("hidden_tool"));
        assert!(text.contains("End with select"));
        assert!(text.contains("needs_a_human"));
        assert_eq!(
            text,
            tool_reference(&[spec("a"), spec("z"), spec("execute")])
        );
    }

    #[test]
    fn off_mode_does_not_advertise_execute() {
        assert_eq!(tool_reference(&[spec("read")]), "Direct tools: read.");
        assert_eq!(tool_reference(&[]), "Direct tools: .");
    }
}
