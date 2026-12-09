//! What the model reads to find a tool and learn how to call it. Pure.

use serde_json::{Map, Value, json};

use crate::ToolSpec;

/// Lowercase words only: `device_grants`, `device-grants` and `Device grants`
/// are the same two words. French accents are folded.
fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect()
}

/// Tools matching every word of the query; failing that, tools matching some of
/// them (`partial`). Name hits rank first, otherwise surface order is kept.
pub(super) fn search<'a>(specs: &'a [ToolSpec], query: &str) -> (Vec<&'a ToolSpec>, bool) {
    let folded = fold(query);
    let words: Vec<&str> = folded.split_whitespace().collect();
    let mut scored: Vec<(usize, usize, &ToolSpec)> = specs
        .iter()
        .map(|spec| {
            let name = fold(&spec.name);
            let compact: String = name.split_whitespace().collect();
            let description = fold(&spec.description);
            let in_text = |text: &str, word: &str| {
                text.contains(word)
                    || (word.len() > 3 && word.strip_suffix('s').is_some_and(|w| text.contains(w)))
            };
            let in_name = words
                .iter()
                .filter(|w| in_text(&name, w) || in_text(&compact, w))
                .count();
            let hits = words
                .iter()
                .filter(|w| in_text(&name, w) || in_text(&compact, w) || in_text(&description, w))
                .count();
            (hits, in_name, spec)
        })
        .collect();
    let partial = !words.is_empty() && !scored.iter().any(|(hits, ..)| *hits == words.len());
    if partial {
        scored.retain(|(hits, ..)| *hits > 0);
    } else {
        scored.retain(|(hits, ..)| *hits == words.len());
    }
    scored.sort_by_key(|(hits, in_name, _)| std::cmp::Reverse((*hits, *in_name)));
    (scored.into_iter().map(|(.., spec)| spec).collect(), partial)
}

/// An argument skeleton from the required parameters; types, never values.
fn skeleton(parameters: &Value) -> Value {
    let mut out = Map::new();
    for key in parameters["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let kind = parameters["properties"][key]["type"]
            .as_str()
            .unwrap_or("value");
        out.insert(key.to_owned(), json!(format!("<{kind}>")));
    }
    Value::Object(out)
}

/// How to call THIS tool.
pub(super) fn how_to_call(spec: &ToolSpec, direct: bool) -> Value {
    let args = skeleton(&spec.parameters);
    if direct {
        json!({"direct":true,"tool":spec.name,"arguments":args,
            "note":"This tool is in your tool list: call it by its own name, not through execute."})
    } else {
        json!({"direct":false,"tool":"execute",
            "arguments":{"op":"call","name":spec.name,"args":args},
            "note":"Not a direct tool, even now that you have seen it: call execute with these arguments."})
    }
}
