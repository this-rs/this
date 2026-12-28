//! The tool as the model sees it.
use super::*;

pub(super) fn list_schema(description: &str) -> Value {
    json!({"type": "array", "description": description})
}

/// The tool as the model sees it.
pub fn spec() -> ToolSpec {
    let words = |description: &str| json!({"type": "string", "description": description});
    let ranges = json!({
        "type": "object",
        "description": "One case per value, {v} standing for it: {\"r\": \"room\"}. One variable: a list, \
            \"1..8\", a set, a map (its places), \"MAP near PLACE\", \"border of MAP\". Two, \"a,b\": a map \
            (its links, once each), \"MAP both ways\", \"MAP right\", \"MAP down\", \"pairs of SET\", or a \
            set or list of rows."
    });
    let filter = json!({
        "type": ["string", "array"],
        "description": "keep only these cases: \"{a} != {b}\", or a list of comparisons"
    });
    let count = json!({"type": ["integer", "string"]});
    let domain =
        json!({"type": ["array", "string"], "description": "a list, or a set, a map, \"1..8\""});
    ToolSpec {
        name: TOOL.into(),
        description: "Solve a problem of placing, assigning, scheduling, balancing or generating under rules, exactly, \
            instead of reasoning it out: levels, caves, dungeons, tile maps, room layouts, loot tables, \
            puzzles, schedules, budgets. Facts are names that are true or false (no need to declare \
            them); choices take exactly one of their values; numbers are whole numbers in a range. A \
            literal is \"fact\", \"choice=value\", \"number>=3\" (also <=, <, >, =), or one of these after \
            \"!\", which denies it. Write each rule once: \"for\" repeats it over a set or a map, and in \
            any list {\"for\": …, \"each\": …} stands for its cases. A grid's places are \"x,y\" from \"0,0\" \
            at the top left. Every solution returned is checked against every constraint. Impossible \
            comes with a checked proof and the few constraints in conflict. Ask for a second solution with \"solutions\": 2. \
            Linked maps with 16385 to 262144 places support one direct area layout with numbers, \
            spacing and object quotas, without choices or an objective. A missed layout returns unknown. \
            Counts always refer to full assignments, even with display filters or drawings. \
            In structured output, counts.listed is the number returned. Only counts.total = 1 \
            establishes global uniqueness. With \"minimize\" or \"maximize\", counts.optimal counts \
            assignments attaining the proved optimum. Null counts are unknown. A different \"seed\" \
            may change the result. A cave of 24 \
            by 14, in one piece, with four chests in dead ends: \
            {\"maps\": {\"cave\": {\"grid\": [24, 14]}}, \"constraints\": [\
            {\"name\": \"closed edge\", \"for\": {\"c\": \"border of cave\"}, \"all\": [\"!floor_{c}\"]}, \
            {\"name\": \"one piece\", \"connected\": \"cave\", \"places\": \"floor_{p}\", \"from\": \"1,1\"}, \
            {\"name\": \"size\", \"at_least\": 110, \"at_most\": 130, \"of\": [{\"for\": {\"c\": \"cave\"}, \"each\": \"floor_{c}\"}]}, \
            {\"name\": \"chests\", \"exactly\": 4, \"of\": [{\"for\": {\"c\": \"cave\"}, \"each\": \"chest_{c}\"}]}, \
            {\"name\": \"on the floor\", \"for\": {\"c\": \"cave\"}, \"if\": [\"chest_{c}\"], \"then\": [\"floor_{c}\"]}, \
            {\"name\": \"dead ends\", \"for\": {\"c\": \"cave\"}, \"if\": [\"chest_{c}\"], \"at_most\": 1, \
            \"of\": [{\"for\": {\"n\": \"cave near {c}\"}, \"each\": \"floor_{n}\"}]}], \
            \"draw\": {\"map\": \"cave\", \"as\": [[\"$\", \"chest_{p}\"], [\".\", \"floor_{p}\"]], \"else\": \"#\"}, \
            \"show\": [\"chest_*\"], \"seed\": 5}"
            .into(),
        parameters: json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "sets": {
                    "type": "object",
                    "description": "Lists for \"for\": {\"room\": [\"crypt\", \"tower\"], \"day\": \"1..5\"}, or tables, \
                        one row per member: {\"job\": [[\"saw\", 4], [\"drill\", 6]]}."
                },
                "maps": {
                    "type": "object",
                    "description": "Places and links: {\"cave\": {\"grid\": [24, 14]}} (\"diagonal\": true links corners), \
                        {\"castle\": {\"links\": [[\"hall\", \"crypt\"], [\"hall\", \"tower\"]]}} (\"places\" for those without a link)."
                },
                "choices": {
                    "type": ["array", "object"],
                    "description": "Each choice takes exactly one value. A list supports templates. A map associates each name with its domain.",
                    "additionalProperties": domain.clone(),
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["name", "values"],
                        "properties": {
                            "name": {"type": "string"},
                            "values": domain,
                            "for": ranges.clone(),
                            "where": filter.clone()
                        }
                    }
                },
                "numbers": {
                    "type": "array",
                    "description": "Whole numbers: [{\"name\": \"hp\", \"min\": 10, \"max\": 200}].",
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["name", "min", "max"],
                        "properties": {
                            "name": {"type": "string"},
                            "min": count.clone(),
                            "max": count.clone(),
                            "for": ranges.clone(),
                            "where": filter.clone()
                        }
                    }
                },
                "constraints": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "properties": {
                            "name": words("a short name, used in the answer"),
                            "for": ranges,
                            "where": filter,
                            "any": list_schema("literals: at least one holds"),
                            "all": list_schema("literals: all hold"),
                            "if": list_schema("literals: when all of these hold… (with then, then_any, or a count)"),
                            "then": list_schema("…all of these hold"),
                            "then_any": list_schema("…at least one of these holds"),
                            "at_most": count.clone(),
                            "at_least": count.clone(),
                            "exactly": count,
                            "of": list_schema("what at_most / at_least / exactly count or add up: literals (1 each when \
                                true), numbers, with weights: \"3*trap\", \"-20*sword\", \"-end\". To compare two \
                                numbers, a >= b + 4: {\"at_least\": 4, \"of\": [\"a\", \"-b\"]}. With \"allowed\": the choices"),
                            "all_different": list_schema("choices that take pairwise different values"),
                            "allowed": list_schema("rows of values the choices in \"of\" may take together: \
                                [[\"sand\", \"water\"], [\"sand\", \"grass\"]]"),
                            "odd": list_schema("literals: an odd number of these hold"),
                            "even": list_schema("literals: an even number of these hold"),
                            "connected": words("a map: the places in use are in one piece; goes with \"places\". Two zones of a map, on either side of a locked door, are two of these"),
                            "places": words("the literal that says place {p} is in use: \"floor_{p}\""),
                            "links": words("the literal it takes to pass from {a} to {b}, if any: \"door_{a}_{b}\""),
                            "from": words("the place all the others are reached from"),
                            "apart": list_schema("blocks that do not overlap: {\"x\": \"x1\", \"y\": \"y1\", \"w\": 8, \"h\": \"h1\"}, or \
                                {\"x\": \"start1\", \"w\": 3} for tasks on one machine; each a number's name or a \
                                whole number; \"if\": a literal, for a block that may be left out"),
                            "gap": {"type": ["integer", "string"], "description": "the least space between blocks apart"}
                        }
                    }
                },
                "minimize": list_schema("what to make least: the terms of \"of\", added up"),
                "maximize": list_schema("what to make most: the terms of \"of\", added up"),
                "solutions": {"type": "integer", "minimum": 1, "maximum": MAX_SOLUTIONS,
                    "description": "Maximum assignments to list. Reaching this limit leaves completeness open. With an objective, alternatives must be as good as the best found."},
                "differ": {"type": "integer", "minimum": 1, "maximum": MAX_FACTS,
                    "description": "Minimum number of facts, choices and numbers that must differ between any two listed solutions. Above one, closer alternatives may still exist."},
                "seed": {"type": "integer", "minimum": 0},
                "draw": {
                    "type": "object",
                    "description": "Draw a grid with each solution; the first literal that holds gives the character of place {p}.",
                    "additionalProperties": false,
                    "required": ["map", "as"],
                    "properties": {
                        "map": {"type": "string"},
                        "as": list_schema("[[\"$\", \"chest_{p}\"], [\".\", \"floor_{p}\"]]"),
                        "else": {"type": "string"}
                    }
                },
                "show": list_schema("the names to write out, \"chest_*\" for all that begin so; all of them when absent")
            }
        }),
        parallel_safe: false,
    }
}
