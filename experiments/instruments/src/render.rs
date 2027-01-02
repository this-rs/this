//! Offline read model. It has no access to the solver, sensors or promotion path.
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write;

const START: &str = r#"<!doctype html>
<html lang="fr"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<title>This · Observatoire des instruments</title>
<style>
*{box-sizing:border-box}
body{margin:0;color:#1c3135;background:#f3f5f2;font:15px/1.5 system-ui,sans-serif}
header{background:#102e33;color:#f1faf6;border-top:5px solid #65dfbd}
.wrap{width:min(1460px,95%);margin:auto}
header .wrap{padding:32px 0;display:flex;align-items:center;justify-content:space-between;gap:26px;flex-wrap:wrap}
h1,h2,p{margin:0} h1{font-size:clamp(25px,3vw,41px);letter-spacing:-.04em}
header p{color:#c3dad7} .eyebrow{letter-spacing:.16em;font-size:12px;font-weight:750;color:#7be6c5}
.budget{padding-left:22px;border-left:1px solid #679390}
.budget b{font:600 23px monospace;margin-right:5px}
main{display:grid;grid-template-columns:235px minmax(0,1fr);gap:24px;padding:24px 0}
nav{position:sticky;top:14px;max-height:calc(100vh - 28px);overflow:auto;align-self:start;padding:4px 8px 0 0}
nav h2{font-size:15px;margin-bottom:12px}
a{color:inherit;text-decoration:none}
nav a{display:block;padding:9px 5px;border-top:1px solid #cbd6d1;overflow-wrap:anywhere}
a:hover,a:focus-visible,summary:hover{color:#086554;text-decoration:underline}
section,.note{background:white;border:1px solid #d5dfda;border-radius:12px;margin-bottom:20px;overflow:hidden}
section{scroll-margin:10px}
section:target{border-color:#12816e;box-shadow:0 0 0 3px #c5eadd}
.note{padding:18px 22px}
.legend{display:flex;gap:6px;flex-wrap:wrap;margin-bottom:9px}
.tag{display:inline-block;font-size:13px;font-weight:680;border-radius:5px;line-height:1.75;padding:0 8px}
.ok{color:#075b45;background:#dcf7ed}
.est{color:#234e8b;background:#e5efff}
.wait{color:#5c4a0f;background:#fff2c7}
.old{color:#673c72;background:#f4e9f8}
.bad{color:#932c25;background:#fce5e0}
.title{display:flex;justify-content:space-between;align-items:baseline;gap:12px;background:#e7efeb;padding:15px 20px}
h2{font-size:20px;letter-spacing:-.02em;overflow-wrap:anywhere}
.title a{flex:none;font-size:13px}
.diag{padding:12px 20px;overflow-wrap:anywhere}
.diag p{margin:4px 0}
.scroll{overflow-x:auto}
table{width:100%;border-collapse:collapse;font-size:14px;text-align:left}
th,td{padding:13px 15px;vertical-align:top;border-top:1px solid #dfe6e2;overflow-wrap:anywhere}
thead th{font-weight:550;color:#465c60;background:#f7f9f8}
tbody th{max-width:210px}
tbody td{min-width:115px}
tbody td:nth-child(4){min-width:190px}
tr.alert{background:#fff8f5;box-shadow:inset 4px 0 #c44834}
small{display:block;color:#546469;font:13px/1.55 system-ui,sans-serif}
code{font:14px/1.5 ui-monospace,monospace}
summary{cursor:pointer;color:#196657}
details code{display:block;max-width:200px;font-size:12px}
@media(max-width:850px){main{display:block}nav{position:static;max-height:190px;margin-bottom:20px}
thead{display:none}table,tbody,tr,th,td{display:block}
tr{padding:12px 16px;border-top:1px solid #cad6d0}
tbody th,tbody td{padding:4px 0;border:none;max-width:none;min-width:0}
td:before{content:attr(data-label);color:#51686b;display:inline-block;width:94px}}
@media print{nav,.title a{display:none}main{display:block}tr,.diag{break-inside:avoid}section,.scroll{overflow:visible}}
</style></head>
<body id="top"><header><div class="wrap"><div><p class="eyebrow">THIS · LABORATOIRE</p>
<h1>Observatoire des instruments</h1><p>Instantané local · Lecture seule</p></div>
<div class="budget"><p>Budget restant</p>"#;

const LEGEND: &str = r#"</nav><div><div class="note"><div class="legend">
<span class="tag ok">Mesuré</span><span class="tag est">Estimé</span><span class="tag wait">Inconnu</span>
<span class="tag old">Invalidé</span><span class="tag bad">Refusé</span></div>
<p>Chaque décision porte sur un contrôle. Une estimation décrit un indicateur indirect.
Les valeurs invalidées restent visibles pour l’audit. Les contrôles audio ne constituent pas une étude d’écoute.</p>
<small>Les valeurs sont exprimées dans les unités indiquées. Le signe ± donne l’incertitude déclarée.</small></div>"#;

// Data are only ever inserted into text nodes. No object name becomes a URL or an ID.
fn text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn field(v: &Value) -> String {
    match v {
        Value::String(s) if !s.is_empty() => text(s),
        Value::Number(n) => n.to_string(),
        _ => "—".into(),
    }
}

fn list(v: &Value) -> String {
    match v.as_array() {
        Some(items) if !items.is_empty() => items.iter().map(field).collect::<Vec<_>>().join(", "),
        _ => "—".into(),
    }
}

fn row(out: &mut String, r: &Value) {
    let (tone, state) = match r["status"].as_str() {
        Some("Measured") => ("ok", "Mesuré"),
        Some("Estimated") => ("est", "Estimé"),
        Some("Invalidated") => ("old", "Invalidé"),
        Some("Refused") => ("bad", "Refusé"),
        _ => ("wait", "Inconnu"),
    };
    let (style, decision) = match r["decision"].as_str() {
        Some("Pass") => ("ok", "Conforme"),
        Some("Reject") => ("bad", "Rejet"),
        _ => ("wait", "En attente"),
    };
    let alert = if style == "bad" || tone == "bad" {
        "alert"
    } else {
        ""
    };
    write!(out,r#"<tr class="{alert}"><th scope="row">{} <small>Instrument v{} · Objet r{}</small>
<small>Époque {} · Pas {}</small></th><td data-label="État"><span class="tag {tone}">{state}</span></td>
<td data-label="Lecture"><code>{}</code>"#,field(&r["instrument"]),field(&r["version"]),field(&r["revision"]),
field(&r["epoch"]),field(&r["tick"]),field(&r["value"])).unwrap();
    if r["value"].is_number() {
        write!(out, " ± {}", field(&r["uncertainty"])).unwrap();
    }
    let bounds = match r["goal"]["acceptable"].as_array().map(Vec::as_slice) {
        Some([lo, hi]) => format!("Limites [{}, {}]", field(lo), field(hi)),
        _ => "Sans objectif".into(),
    };
    write!(
        out,
        r#"<small>{}</small></td>
<td data-label="Décision"><span class="tag {style}">{decision}</span><small>{bounds}</small><small>{}</small></td>
<td data-label="Reçu"><code>{}</code><small>Coût {}</small>"#,
        field(&r["unit"]),
        field(&r["reason"]),
        field(&r["receipt"]),
        field(&r["cost"])
    )
    .unwrap();
    if let Some(proof) = r["proof"].as_str().filter(|s| !s.is_empty()) {
        write!(
            out,
            "<details><summary>Empreinte de preuve</summary><code>{}</code></details>",
            text(proof)
        )
        .unwrap();
    }
    out.push_str("</td></tr>");
}

#[derive(Default)]
struct Group<'a> {
    rows: Vec<&'a Value>,
    diagnoses: Vec<&'a Value>,
}

/// Render the supplied snapshot without reevaluating any decision.
pub fn html(view: &Value) -> String {
    let mut groups = BTreeMap::<&str, Group>::new();
    for key in ["rows", "diagnoses"] {
        for entry in view[key].as_array().into_iter().flatten() {
            let g = groups
                .entry(entry["object"].as_str().unwrap_or("Objet inconnu"))
                .or_default();
            if key == "rows" {
                g.rows.push(entry);
            } else {
                g.diagnoses.push(entry);
            }
        }
    }
    let mut out = START.to_owned();
    write!(
        out,
        r#"<div><b>{}</b> unités</div><div><b>{}</b> pas du solveur</div></div></div></header>
<main class="wrap"><nav aria-label="Objets"><h2>Objets ({})</h2>"#,
        field(&view["units_left"]),
        field(&view["steps_left"]),
        groups.len()
    )
    .unwrap();
    for (i, (name, g)) in groups.iter().enumerate() {
        let rejects = g.rows.iter().filter(|r| r["decision"] == "Reject").count();
        let pending = g.rows.iter().filter(|r| r["decision"] == "Hold").count();
        write!(
            out,
            "<a href=\"#o{i}\">{}<small>Rejets {} · En attente {}</small></a>",
            text(name),
            rejects,
            pending
        )
        .unwrap();
    }
    out.push_str(LEGEND);
    for (i, (name, g)) in groups.into_iter().enumerate() {
        write!(out,"<section id=\"o{i}\"><div class=\"title\"><h2>{}</h2><a href=\"#top\">Haut ↑</a></div>",text(name)).unwrap();
        for d in g.diagnoses {
            let status = match d["status"].as_str() {
                Some("Invalidated") => "Invalidé",
                Some("Estimated") => "Estimé",
                Some("Refused") => "Refusé",
                Some("Ambiguous") => "Ambigu",
                Some("Conditional") => "Conditionnel au catalogue",
                Some("Contradiction") => "Contradiction",
                _ => "Inconnu",
            };
            write!(
                out,
                r#"<div class="diag"><p><b>Diagnostic</b> · {}</p>
<p>Hypothèses restantes · {}</p><p>Observations manquantes · {}</p>
<small>Reçus à l’appui · {}</small></div>"#,
                status,
                list(&d["remaining"]),
                list(&d["missing"]),
                list(&d["support"])
            )
            .unwrap();
        }
        if !g.rows.is_empty() {
            out.push_str(
                r#"<div class="scroll"><table><thead><tr><th>Instrument</th><th>État</th>
<th>Lecture</th><th>Décision et motif</th><th>Reçu</th></tr></thead><tbody>"#,
            );
            for r in g.rows {
                row(&mut out, r);
            }
            out.push_str("</tbody></table></div>");
        }
        out.push_str("</section>");
    }
    out.push_str("</div></main></body></html>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn inert_text_in_rows_diagnoses_and_links() {
        let hostile = "</code><script>alert('x')</script>&";
        let result = html(&json!({
            "rows":[{"object":hostile,"status":"Refused","reason":hostile,"decision":"Reject","proof":hostile}],
            "diagnoses":[{"object":hostile,"missing":[hostile],"status":hostile}]
        }));
        assert!(!result.contains("<script"));
        assert!(result.contains("&lt;script&gt;"));
        assert_eq!(result.matches("<section ").count(), 1);
        assert!(result.contains("Rejets 1"));
        assert!(result.contains("href=\"#o0\""));
    }

    #[test]
    fn no_uncertainty_or_numeric_zero_in_place_of_absent_value() {
        let mut line = String::new();
        row(
            &mut line,
            &json!({"status":"Unknown","value":null,"uncertainty":0,"decision":"Hold"}),
        );
        assert!(line.contains("Inconnu") && line.contains("En attente"));
        assert!(!line.contains('±'));
    }
}
