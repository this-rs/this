//! Typed YAML for descriptors and host configuration, with the same parser
//! budgets and scalar rules as Project Orchestrator.

use serde::{Serialize, de::DeserializeOwned};
use serde_saphyr::options::{AliasLimits, NonFiniteFloatPolicy};
use serde_saphyr::{Budget, DuplicateKeyPolicy, Options, SerializerOptions};

const MAX_INPUT_BYTES: usize = 4 * 1024 * 1024;
const MAX_DEPTH: usize = 64;

/// A typed YAML document could not be read.
#[derive(Debug, thiserror::Error)]
pub enum YamlError {
    #[error("YAML document is {size} bytes, over the {MAX_INPUT_BYTES}-byte limit")]
    TooLarge { size: usize },
    #[error(transparent)]
    Parse(#[from] Box<serde_saphyr::DeserializeError>),
}

fn options() -> Options {
    let mut budget = Budget::default();
    budget.max_depth = MAX_DEPTH;
    budget.max_aliases = 1_000;
    budget.max_anchors = 1_000;
    budget.max_nodes = 100_000;
    budget.max_events = 250_000;
    budget.max_total_scalar_bytes = MAX_INPUT_BYTES;
    budget.max_reader_input_bytes = Some(MAX_INPUT_BYTES);

    let mut alias_limits = AliasLimits::default();
    alias_limits.max_total_replayed_events = 100_000;
    alias_limits.max_replay_stack_depth = MAX_DEPTH;

    let mut options = Options::default();
    options.budget = Some(budget);
    options.alias_limits = alias_limits;
    options.strict_booleans = true;
    options.duplicate_keys = DuplicateKeyPolicy::Error;
    options.with_snippet = false;
    options.non_finite_float_policy = NonFiniteFloatPolicy::PassThrough;
    options.leading_zero_numbers_as_strings = true;
    // serde-saphyr 3.0 : `underscored_numbers_as_strings: true` est devenu
    // `allow_numeric_underscores: false` (sens inversé, défaut `true`). Même
    // comportement qu'avant : `1_000` n'est pas un nombre.
    options.allow_numeric_underscores = false;
    // Legacy files may use a plain null-like scalar for a typed string.
    options.null_as_string = true;
    options
}

/// Read one YAML document into its declared Rust type.
pub fn from_str<T: DeserializeOwned>(input: &str) -> Result<T, YamlError> {
    if input.len() > MAX_INPUT_BYTES {
        return Err(YamlError::TooLarge { size: input.len() });
    }
    match serde_saphyr::from_str_with_options(input, options()) {
        Ok(value) => Ok(value),
        // Empty configuration documents have historically allowed default fields.
        Err(err) if is_null_document(input) => {
            serde_saphyr::from_str_with_options("{}", options()).map_err(|_| Box::new(err).into())
        }
        Err(err) => Err(Box::new(err).into()),
    }
}

fn is_null_document(input: &str) -> bool {
    let mut markers = input
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .peekable();
    let _ = markers.next_if(|line| *line == "---");
    let _ = markers.next_if(|line| matches!(*line, "~" | "null" | "Null" | "NULL"));
    let _ = markers.next_if(|line| *line == "...");
    markers.next().is_none()
}

/// Write YAML with quoted ambiguous strings and without folded block scalars.
pub fn to_string<T: Serialize>(value: &T) -> Result<String, serde_saphyr::SerializeError> {
    let mut options = SerializerOptions::default();
    options.prefer_block_scalars = false;
    serde_saphyr::to_string_with_options(value, options)
}

#[cfg(test)]
mod tests {
    use super::from_str;
    use serde::Deserialize;
    use std::collections::BTreeMap;

    #[test]
    fn a_null_configuration_is_empty_and_must_be_a_single_document() {
        type Config = BTreeMap<String, String>;
        assert!(
            from_str::<Config>("---\n# no configuration\nnull\n...\n")
                .unwrap()
                .is_empty()
        );
        assert!(from_str::<Config>("---\nnull\n---\n~\n").is_err());
    }

    #[test]
    fn plain_null_spelling_is_preserved_only_for_strings() {
        #[derive(Deserialize)]
        struct Config {
            name: String,
            optional: Option<String>,
        }

        for spelling in ["null", "Null", "NULL", "~", ""] {
            let document = format!("name: {spelling}\noptional: {spelling}\n");
            let parsed: Config = from_str(&document).unwrap();
            assert_eq!(parsed.name, spelling);
            assert_eq!(parsed.optional, None);
        }
    }
}
