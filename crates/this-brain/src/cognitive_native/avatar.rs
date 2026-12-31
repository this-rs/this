//! Bounded command contract for the user-confirmed Nadir v55 embodiment.
use super::*;
pub const SOURCE: &str = "61f72cdf62a162276760c38194b3b493cd7c7ab1d3a565735134bb0bfec8a6eb";
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Request {
    pub id: String,
    pub control: String,
    pub value: String,
    pub source: String,
}
pub fn admitted(control: &str, value: &str) -> bool {
    match control {
        "expression" => [
            "rest",
            "joy",
            "tenderness",
            "surprise",
            "anger",
            "effort",
            "doubt",
            "fear",
            "sorrow",
            "disgust",
            "contempt",
            "weariness",
        ]
        .contains(&value),
        "angle" => ["0", "-36", "52", "75", "155"].contains(&value),
        "cadrage" => [
            "portrait",
            "cou",
            "regard",
            "bouche",
            "silhouette",
            "bras",
            "foulee",
            "coiffure",
        ]
        .contains(&value),
        _ => false,
    }
}
pub fn request(text: &str, previous: &str) -> Option<Request> {
    let n = normal(text);
    let n = n.strip_prefix("iris ").unwrap_or(&n);
    let (control, value) = match n {
        "souris" | "fais un sourire" | "montre un sourire" => ("expression", "joy"),
        "visage neutre" | "reprends ton expression neutre" | "reviens au repos" => {
            ("expression", "rest")
        }
        "montre ta surprise" | "air surpris" => ("expression", "surprise"),
        "regarde moi" | "tourne toi de face" | "de face" => ("angle", "0"),
        "tourne toi de profil" | "de profil" => ("angle", "75"),
        "montre ton visage" | "portrait" => ("cadrage", "portrait"),
        "montre ta bouche" => ("cadrage", "bouche"),
        "montre ton corps" => ("cadrage", "silhouette"),
        _ => return None,
    };
    let id = hash(&(VERSION, previous, control, value, SOURCE)).ok()?;
    Some(Request {
        id,
        control: control.into(),
        value: value.into(),
        source: SOURCE.into(),
    })
}
pub fn valid(r: &Request) -> bool {
    r.source == SOURCE && r.id.len() == 64 && admitted(&r.control, &r.value)
}
