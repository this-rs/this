//! Host adapter for a controlled-language dialogue experiment. No language model.
use crate::descent::{self, Below, Question, Scales};
use crate::resolve::{self, Theory};
use serde::Deserialize;
use serde_json::{Value, json};
#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;

#[cfg(target_arch = "wasm32")]
const MAX_INPUT: usize = 96 * 1024;
#[derive(Clone, Debug, Deserialize)]
struct Form {
    literal: String,
    text: String,
    #[serde(default = "one")]
    count: u32,
}
fn one() -> u32 {
    1
}
#[derive(Clone)]
enum Part {
    Intention,
    Structure(usize),
    Words(usize),
}
struct Dialogue {
    slots: Vec<Vec<String>>,
    forms: Vec<Form>,
    mode: Option<usize>,
    chosen: Vec<usize>,
    returned: usize,
}
impl Dialogue {
    fn options(&self, mode: usize) -> Vec<(usize, usize)> {
        self.slots[mode]
            .iter()
            .enumerate()
            .flat_map(|(slot, lit)| {
                self.forms
                    .iter()
                    .enumerate()
                    .filter(move |(_, f)| &f.literal == lit)
                    .map(move |(i, _)| (slot, i))
            })
            .collect()
    }
}
impl Scales for Dialogue {
    type Part = Part;
    fn question(&mut self, p: &Part) -> Question {
        match *p {
            Part::Intention => {
                let n = self.slots.len();
                Question {
                    worth: (0..n).map(|i| (i + 1) as i64).collect(),
                    one_of: vec![(0..n as u32).collect()],
                    apart: (0..n as u32)
                        .flat_map(|a| (a + 1..n as u32).map(move |b| [a, b]))
                        .collect(),
                    needs: vec![],
                }
            }
            Part::Structure(_) => Question {
                worth: vec![1],
                one_of: vec![vec![0]],
                ..Question::default()
            },
            Part::Words(mode) => {
                let opts = self.options(mode);
                let mut groups = vec![vec![]; self.slots[mode].len()];
                for (i, (s, _)) in opts.iter().enumerate() {
                    groups[*s].push(i as u32);
                }
                let apart = groups
                    .iter()
                    .flat_map(|g| {
                        g.iter()
                            .enumerate()
                            .flat_map(move |(i, &a)| g[i + 1..].iter().map(move |&b| [a, b]))
                    })
                    .collect();
                Question {
                    worth: opts
                        .iter()
                        .map(|(_, i)| i64::from(self.forms[*i].count.clamp(1, 1000)))
                        .collect(),
                    one_of: groups,
                    apart,
                    needs: vec![],
                }
            }
        }
    }
    fn settle(&mut self, p: &Part, taken: &[u32]) -> Vec<Below<Part>> {
        match *p {
            Part::Intention => {
                let m = taken[0] as usize;
                self.mode = Some(m);
                vec![Below {
                    part: Part::Structure(m),
                    left: 1,
                    because: taken.to_vec(),
                }]
            }
            Part::Structure(m) => vec![Below {
                part: Part::Words(m),
                left: 1,
                because: taken.to_vec(),
            }],
            Part::Words(m) => {
                let opts = self.options(m);
                let mut pairs = taken.iter().map(|&i| opts[i as usize]).collect::<Vec<_>>();
                pairs.sort_unstable();
                self.chosen = pairs.into_iter().map(|(_, i)| i).collect();
                vec![]
            }
        }
    }
    fn unsettle(&mut self, p: &Part, _: &[u32]) {
        match p {
            Part::Intention => {
                self.mode = None;
                self.returned += 1
            }
            Part::Words(_) => self.chosen.clear(),
            Part::Structure(_) => {}
        }
    }
}
pub(crate) fn inverse(input: &Value) -> Result<Value, String> {
    let request = input.get("theory").ok_or("théorie absente")?;
    let forms: Vec<Form> = serde_json::from_value(input.get("forms").cloned().unwrap_or(json!([])))
        .map_err(|e| e.to_string())?;
    if forms.len() > 192
        || forms
            .iter()
            .any(|f| f.literal.len() > 160 || f.text.trim().is_empty() || f.text.len() > 360)
    {
        return Err("formes trop nombreuses ou invalides".into());
    }
    let (t, q) = Theory::parse(request)?;
    if q.why.len() != 1 {
        return Err("une affirmation à interroger par tour".into());
    }
    let a = t.resolve(&q, resolve::Limits::DEFAULT);
    let receipt = a.json(&t);
    let why = receipt["why"].get(0).ok_or("aucun verdict")?;
    let lit = why["literal"].as_str().ok_or("lit absent")?;
    let verdict = why["verdict"].as_str().unwrap_or("unsettled");
    let proved = why["proved"].as_bool().unwrap_or(false);
    let certain = why["level"].as_str() == Some("certain");
    if !proved || !certain || !matches!(verdict, "follows" | "ruled_out") || !a.known_holds() {
        return Ok(
            json!({"text":"Je ne peux pas établir une réponse certaine avec les connaissances dont je dispose.","semantic":receipt,"descent":null,"kind":"unknown"}),
        );
    }
    let signed = if verdict == "follows" {
        lit.to_string()
    } else if let Some(l) = lit.strip_prefix('!') {
        l.to_string()
    } else {
        format!("!{lit}")
    };
    let mut support = Vec::new();
    if let Some(grounds) = why["from"].as_array() {
        for g in grounds {
            if g["kind"] == "known" {
                if let Some(s) = g["literal"].as_str() {
                    if s != signed && !support.iter().any(|v| v == s) {
                        support.push(s.to_string());
                    }
                }
            }
        }
    }
    // Only premises appearing in an independently checked reason can become
    // explanation slots. A linguistic observation never adds a semantic fact.
    let mut slots = vec![vec![signed.clone()]];
    if !support.is_empty() && support.len() <= 6 {
        let mut detail = vec![signed.clone()];
        detail.extend(support);
        slots.push(detail);
    }
    let mut d = Dialogue {
        slots,
        forms,
        mode: None,
        chosen: vec![],
        returned: 0,
    };
    let lim = descent::Limits {
        steps: 400_000,
        parts: 64,
        enough: 1,
        ..Default::default()
    };
    let run = descent::descend(
        &mut d,
        vec![Below {
            part: Part::Intention,
            left: 1,
            because: vec![],
        }],
        lim,
    );
    match run {
        Ok(r)
            if d.mode.is_some()
                && d.chosen.len() == d.slots[d.mode.unwrap()].len()
                && r.scales
                    .iter()
                    .all(|s| s.cut == 0 && s.let_be == 0 && s.parts == s.proved) =>
        {
            let words = d
                .chosen
                .iter()
                .map(|&i| d.forms[i].text.trim().to_string())
                .collect::<Vec<_>>();
            let chosen=d.chosen.iter().map(|&i|json!({"literal":d.forms[i].literal,"text":d.forms[i].text,"observations":d.forms[i].count})).collect::<Vec<_>>();
            let scales=r.scales.iter().map(|s|json!({"parts":s.parts,"proved":s.proved,"worth":s.worth,"most":s.most,"cut":s.cut})).collect::<Vec<_>>();
            Ok(
                json!({"text":words.join(" "), "semantic":receipt,"kind":"proved", "chosen":chosen,
                "descent":{"scales":scales,"steps":r.steps,"returned":r.returned,"mode":if d.mode==Some(1){"explanation"}else{"concise"}}}),
            )
        }
        Ok(r) => Ok(
            json!({"text":"Le raisonnement est établi, mais la formulation n’est pas encore complète ou qualifiée.","kind":"unformulated","semantic":receipt,"descent":{"steps":r.steps,"returned":r.returned},"missing":signed}),
        ),
        Err(e) => Ok(
            json!({"text":"Le raisonnement est établi, mais je dois apprendre à le formuler.","kind":"unformulated","semantic":receipt,"descent":{"refusal":format!("{e:?}"),"returned":d.returned},"missing":signed}),
        ),
    }
}
#[cfg(target_arch = "wasm32")]
thread_local! {static INPUT:RefCell<Vec<u8>>=const{RefCell::new(Vec::new())};static OUTPUT:RefCell<Vec<u8>>=const{RefCell::new(Vec::new())};}
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn input_buffer(len: u32) -> u32 {
    if len == 0 || len as usize > MAX_INPUT {
        return 0;
    }
    INPUT.with(|v| {
        let mut b = v.borrow_mut();
        b.resize(len as usize, 0);
        b.as_mut_ptr() as usize as u32
    })
}
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn run_inverse(len: u32) -> u32 {
    let v = INPUT.with(|b| {
        let b = b.borrow();
        if b.len() != len as usize || b.len() > MAX_INPUT {
            return json!({"error":"input length"});
        }
        match serde_json::from_slice::<Value>(&b)
            .map_err(|e| e.to_string())
            .and_then(|v| inverse(&v))
        {
            Ok(r) => r,
            Err(e) => json!({"error":e}),
        }
    });
    OUTPUT.with(|buf| {
        let mut b = buf.borrow_mut();
        *b = serde_json::to_vec(&v).unwrap_or_default();
        b.as_ptr() as usize as u32
    })
}
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn output_len() -> u32 {
    OUTPUT.with(|b| b.borrow().len() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn proof_then_descent_and_learning() {
        let mut x = json!({"theory":{"known":["locked","!key"],"rules":[{"if":["locked","enter"],"then":["key"]}],"why":["enter"]},"forms":[{"literal":"!enter","text":"Entrée impossible."}]});
        let r = inverse(&x).unwrap();
        assert_eq!(r["kind"], "proved");
        assert_eq!(r["text"], "Entrée impossible.");
        assert!(r["descent"]["returned"].as_u64().unwrap() > 0);
        x["forms"].as_array_mut().unwrap().extend([
            json!({"literal":"locked","text":"La porte est verrouillée."}),
            json!({"literal":"!key","text":"La clé manque."}),
        ]);
        let r = inverse(&x).unwrap();
        assert_eq!(r["kind"], "proved");
        assert_eq!(r["descent"]["mode"], "explanation");
        assert_eq!(r["chosen"].as_array().unwrap().len(), 3);
        x["theory"]["known"] = json!([]);
        let r = inverse(&x).unwrap();
        assert_eq!(r["kind"], "unknown");
    }
}
