use serde::Deserialize;
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value, json};
use sha2::{Digest, Sha256};
use std::fmt;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
struct Strict(Value);
impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Json;
        impl<'de> Visitor<'de> for Json {
            type Value = Strict;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("JSON without duplicate keys")
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> std::result::Result<Strict, E> {
                Ok(Strict(Value::Bool(v)))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> std::result::Result<Strict, E> {
                Ok(Strict(Value::from(v)))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> std::result::Result<Strict, E> {
                Ok(Strict(Value::from(v)))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> std::result::Result<Strict, E> {
                Number::from_f64(v)
                    .map(|n| Strict(Value::Number(n)))
                    .ok_or_else(|| E::custom("nonfinite number"))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> std::result::Result<Strict, E> {
                Ok(Strict(Value::String(v.into())))
            }
            fn visit_none<E: de::Error>(self) -> std::result::Result<Strict, E> {
                Ok(Strict(Value::Null))
            }
            fn visit_unit<E: de::Error>(self) -> std::result::Result<Strict, E> {
                Ok(Strict(Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut a: A,
            ) -> std::result::Result<Strict, A::Error> {
                let mut out = Vec::new();
                while let Some(Strict(v)) = a.next_element()? {
                    out.push(v);
                }
                Ok(Strict(Value::Array(out)))
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut a: A,
            ) -> std::result::Result<Strict, A::Error> {
                let mut out = Map::new();
                while let Some((k, Strict(v))) = a.next_entry::<String, Strict>()? {
                    if out.insert(k.clone(), v).is_some() {
                        return Err(de::Error::custom(format!("duplicate key {k}")));
                    }
                }
                Ok(Strict(Value::Object(out)))
            }
        }
        d.deserialize_any(Json)
    }
}
fn decode(bytes: &[u8]) -> Result<Value> {
    Ok(serde_json::from_slice::<Strict>(bytes)?.0)
}

fn require(ok: bool, detail: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(detail.to_owned().into())
    }
}
fn field<'a>(v: &'a Value, k: &str) -> Result<&'a Value> {
    v.get(k).ok_or_else(|| format!("missing field {k}").into())
}
fn arr(v: &Value) -> Result<&Vec<Value>> {
    v.as_array().ok_or("expected array".into())
}
fn obj(v: &Value) -> Result<&Map<String, Value>> {
    v.as_object().ok_or("expected object".into())
}
fn number(v: &Value) -> Result<usize> {
    Ok(usize::try_from(
        v.as_u64().ok_or("expected nonnegative integer")?,
    )?)
}
fn strval(v: &Value) -> Result<&str> {
    v.as_str().ok_or("expected string".into())
}
fn get(v: &Value, n: usize) -> Result<&Value> {
    arr(v)?
        .get(n)
        .ok_or_else(|| format!("index {n} out of range").into())
}
fn load(path: &Path) -> Result<Value> {
    decode(&std::fs::read(path)?)
}
fn digest(raw: &[u8]) -> String {
    Sha256::digest(raw)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn driver(path: &Path, raw: &[u8], query: Option<Value>) -> Result<Vec<u8>> {
    let mut cmd = Command::new(path);
    if let Some(q) = query {
        cmd.arg(serde_json::to_string(&q)?);
    }
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let mut stdin = child.stdin.take().ok_or("missing driver stdin")?;
    let input = raw.to_vec();
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let out = child.wait_with_output()?;
    writer
        .join()
        .map_err(|_| "driver input thread panicked")??;
    require(out.status.success(), "driver failed")?;
    Ok(out.stdout)
}
fn insert_equal(m: &mut Map<String, Value>, k: String, v: Value) -> Result<()> {
    if let Some(previous) = m.get(&k) {
        require(previous == &v, "conflicting repeated page identity")?;
    } else {
        m.insert(k, v);
    }
    Ok(())
}
fn multiset(values: &[Value]) -> Vec<String> {
    let mut out: Vec<_> = values.iter().map(Value::to_string).collect();
    out.sort();
    out
}
fn pages(raw: &[u8], doc: &Value, executable: &Path) -> Result<String> {
    require(driver(executable, raw, None)? == raw, "Atelier bytes")?;
    let d = digest(raw);
    let mut rows = Vec::new();
    let mut receipts = Map::new();
    let mut diagnoses = Map::new();
    let mut refs = Vec::new();
    let expected_rows = arr(field(doc, "rows")?)?;
    loop {
        let page = decode(&driver(
            executable,
            raw,
            Some(json!({"sha256":d,"debut":rows.len(),"limite":4})),
        )?)?;
        require(field(&page, "sha256")? == &json!(d), "Atelier changed head")?;
        for f in ["initial", "units_left", "steps_left"] {
            require(field(&page, f)? == field(doc, f)?, f)?;
        }
        let chunk = arr(field(&page, "rows")?)?;
        require(
            chunk.len() <= 4 && rows.len() + chunk.len() <= expected_rows.len(),
            "pagination bounds",
        )?;
        rows.extend(chunk.iter().cloned());
        for (k, v) in obj(field(&page, "receipts")?)? {
            insert_equal(&mut receipts, k.clone(), v.clone())?;
        }
        refs.extend(arr(field(&page, "references")?)?.iter().cloned());
        for v in arr(field(&page, "diagnoses")?)? {
            insert_equal(
                &mut diagnoses,
                number(field(v, "id")?)?.to_string(),
                v.clone(),
            )?;
        }
        let next = field(&page, "suivant")?;
        if next.is_null() {
            break;
        }
        require(
            number(next)? == rows.len() && !chunk.is_empty(),
            "pagination did not advance",
        )?;
    }
    require(&rows == expected_rows, "Atelier rows")?;
    let wanted: Map<_, _> = arr(field(doc, "receipts")?)?
        .iter()
        .enumerate()
        .map(|(i, r)| (i.to_string(), r.clone()))
        .collect();
    require(receipts == wanted, "Atelier receipts")?;
    require(
        multiset(&refs) == multiset(arr(field(doc, "references")?)?),
        "Atelier references",
    )?;
    let mut wanted = Map::new();
    for x in arr(field(doc, "diagnoses")?)? {
        let mut v = obj(x)?.clone();
        let id = number(field(x, "id")?)?.to_string();
        v.remove("journal");
        insert_equal(&mut wanted, id, Value::Object(v))?;
    }
    require(diagnoses == wanted, "Atelier diagnoses")?;
    Ok(d)
}
fn projections(directory: &Path, tag: &str, doc: &Value, composed: bool) -> Result<()> {
    for domain in ["3d", "game"] {
        let projected = load(&directory.join(format!("{tag}-{domain}.json")))?;
        for table in ["rows", "diagnoses"] {
            let mut wanted = Vec::new();
            for r in arr(field(doc, table)?)? {
                if strval(field(r, "object")?)?.starts_with(&format!("{domain}/")) {
                    wanted.push(r.clone());
                }
            }
            require(
                arr(field(&projected, table)?)? == &wanted
                    && (!wanted.is_empty()
                        || (tag == "rescue" && domain == "3d")
                        || (composed && domain == "game")),
                &format!("{domain} {table}"),
            )?;
        }
        let mut wanted = Map::new();
        for r in arr(field(&projected, "rows")?)? {
            let r = field(r, "receipt")?;
            if !r.is_null() {
                let n = number(r)?;
                wanted.insert(n.to_string(), get(field(doc, "receipts")?, n)?.clone());
            }
        }
        require(
            obj(field(&projected, "receipt_by_id")?)? == &wanted,
            &format!("{domain} receipts"),
        )?;
    }
    Ok(())
}
fn composed_views(directory: &Path, executable: &Path) -> Result<()> {
    for (folder, names) in [
        (
            "primary",
            &["monitor", "withdrawn", "conflict-2", "conflict-4"][..],
        ),
        ("corrected", &["monitor", "withdrawn"][..]),
        ("revised", &["revision", "retired"][..]),
    ] {
        for name in names {
            let tag = format!("{folder}/{name}");
            let raw = std::fs::read(directory.join(format!("{tag}.json")))?;
            let doc = decode(&raw)?;
            let d = pages(&raw, &doc, executable)?;
            projections(directory, &tag, &doc, true)?;
            println!(
                "{tag} {d} {} receipts {} diagnoses",
                arr(field(&doc, "receipts")?)?.len(),
                arr(field(&doc, "diagnoses")?)?.len()
            );
        }
    }
    Ok(())
}
fn compare(directory: &Path, executable: &Path) -> Result<()> {
    for tag in ["monitor", "fixed", "withdrawn", "rescue"] {
        let raw = std::fs::read(directory.join(format!("views/{tag}.json")))?;
        let doc = decode(&raw)?;
        let d = pages(&raw, &doc, executable)?;
        let text = std::fs::read_to_string(directory.join(format!("{tag}-archive.jsonl")))?;
        let archived: Vec<Value> = text
            .lines()
            .map(|x| decode(x.as_bytes()))
            .collect::<Result<_>>()?;
        let diagnoses = arr(field(&doc, "diagnoses")?)?;
        require(
            archived.len() == diagnoses.len()
                && diagnoses.len() == if tag == "rescue" { 1 } else { 4 },
            "archive count",
        )?;
        for (d, a) in diagnoses.iter().zip(&archived) {
            require(field(d, "id")? == field(a, "id")?, "archive order")?;
            if matches!(strval(field(d, "status")?)?, "Invalidated" | "Refused") {
                require(
                    field(a, "skip")? == field(d, "status")?,
                    "retired evidence reused",
                )?;
            } else {
                let mut ids = arr(field(d, "support")?)?.clone();
                for f in arr(field(d, "forecasts")?)? {
                    if !field(f, "accepted")?.is_null() {
                        ids.push(field(f, "receipt")?.clone());
                    }
                }
                let mut x = ids.iter().map(number).collect::<Result<Vec<_>>>()?;
                let mut y = arr(field(a, "history_links")?)?
                    .iter()
                    .map(number)
                    .collect::<Result<Vec<_>>>()?;
                x.sort();
                y.sort();
                require(x == y, "OBRain journal links")?;
            }
        }
        projections(directory, tag, &doc, false)?;
        println!(
            "{tag} {d} {} receipts {} references {} diagnoses",
            arr(field(&doc, "receipts")?)?.len(),
            arr(field(&doc, "references")?)?.len(),
            diagnoses.len()
        );
    }
    let scene = load(&directory.join("views/rescue.json"))?;
    let reading = load(&directory.join("views/rescue-iris.json"))?;
    require(
        field(field(&reading, "row")?, "object")? == "game/sauvetage",
        "wrong game",
    )?;
    require(
        field(&reading, "receipt")?
            == get(
                field(&scene, "receipts")?,
                number(field(field(&reading, "row")?, "receipt")?)?,
            )?,
        "scene receipt",
    )?;
    let original = load(&directory.join("views/monitor.json"))?;
    let withdrawn = load(&directory.join("views/withdrawn.json"))?;
    require(
        field(&original, "receipts")? == field(&withdrawn, "receipts")?,
        "history changed",
    )?;
    for n in [1, 2] {
        require(
            get(field(&original, "diagnoses")?, n)? == get(field(&withdrawn, "diagnoses")?, n)?,
            "collateral withdrawal",
        )?;
    }
    let answers = load(&directory.join("views/iris.json"))?;
    let answers = arr(&answers)?;
    require(
        answers.len() == arr(field(&original, "receipts")?)?.len(),
        "Iris coverage",
    )?;
    for (i, item) in answers.iter().enumerate() {
        require(
            field(item, "actor")? == "Iris" && number(field(item, "id")?)? == i,
            "Iris identity",
        )?;
        let ev = field(item, "evidence")?;
        require(
            field(ev, "row")? == get(field(&original, "rows")?, i)?,
            "Iris row",
        )?;
        require(
            field(ev, "receipt")? == get(field(&original, "receipts")?, i)?,
            "Iris receipt",
        )?;
    }
    let old = load(&directory.join("views/withdrawn-iris.json"))?;
    let row = field(&old, "row")?;
    let n = number(field(row, "receipt")?)?;
    require(
        row == get(field(&withdrawn, "rows")?, n)? && field(row, "status")? == "Invalidated",
        "Iris expiry",
    )?;
    require(
        field(&old, "receipt")? == get(field(&original, "receipts")?, n)?,
        "Iris history",
    )?;
    println!("Iris {} exact reads and one withdrawal", answers.len());
    Ok(())
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--metadata-driver" {
        let mut bytes = Vec::new();
        std::io::stdin().read_to_end(&mut bytes)?;
        let v = decode(&bytes)?;
        println!(
            "{}",
            Path::new(strval(field(&v, "target_directory")?)?)
                .join("debug/atelier-monitor")
                .display()
        );
        return Ok(());
    }
    require(
        args.len() == 2 || (args.len() == 3 && args[2] == "--composed"),
        "usage: this-verify-views <directory> <driver> [--composed]",
    )?;
    let directory = Path::new(&args[0]);
    let driver = Path::new(&args[1]);
    if args.len() == 3 {
        composed_views(directory, driver)
    } else {
        compare(directory, driver)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_duplicate_json() {
        assert!(decode(br#"{"id":1,"id":2}"#).is_err());
    }
    #[test]
    fn missing_proof() {
        assert!(field(&json!({"rows":[]}), "receipts").is_err());
    }
    #[test]
    fn repeated_identity() {
        let mut m = Map::new();
        insert_equal(&mut m, "a".into(), json!(1)).unwrap();
        assert!(insert_equal(&mut m, "a".into(), json!(2)).is_err());
    }
    #[test]
    fn multiset_preserves_counts() {
        assert_ne!(multiset(&[json!(1), json!(1)]), multiset(&[json!(1)]));
    }
    #[test]
    fn known_digest() {
        assert_eq!(
            digest(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
