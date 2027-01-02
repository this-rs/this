use serde::Deserialize;
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
use std::fmt;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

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

struct OwnedChild(Child);
impl Drop for OwnedChild {
    fn drop(&mut self) {
        if let Ok(None) = self.0.try_wait() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}
fn wait(child: &mut Child, limit: Duration) -> Result<ExitStatus> {
    let start = Instant::now();
    loop {
        if let Some(s) = child.try_wait()? {
            return Ok(s);
        }
        if start.elapsed() >= limit {
            return Err("child deadline expired".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
fn receipt_paths(run: &Path, prefix: &str) -> (PathBuf, PathBuf) {
    let case = prefix.strip_prefix("allocation-").unwrap_or(prefix);
    let case = case.strip_suffix('-').unwrap_or(case);
    let folder = if matches!(case, "reserved" | "fresh" | "dual") {
        run.join(case)
    } else {
        run.to_path_buf()
    };
    let name = if case.is_empty() {
        "recovery.json".into()
    } else {
        format!("recovery-{case}.json")
    };
    (folder.join(name), folder.join("runs.jsonl"))
}
fn compare_receipts(run: &Path, prefix: &str) -> Result<()> {
    let (receipt, runs) = receipt_paths(run, prefix);
    let report = decode(&std::fs::read(receipt)?)?;
    let outcome = report.get("outcome").ok_or("recovery outcome absent")?;
    let file = BufReader::new(std::fs::File::open(runs)?);
    let mut count = 0usize;
    for line in file.split(b'\n') {
        let line = line?;
        if decode(&line)? == *outcome {
            count += 1;
        }
    }
    if count != 1 {
        return Err(format!("no unique matching uninterrupted outcome (found {count})").into());
    }
    Ok(())
}
#[cfg(unix)]
fn interrupt(binary: &Path, run: &Path, prefix: &str, deadline: Duration) -> Result<()> {
    use std::os::unix::process::ExitStatusExt;
    let mut writer = OwnedChild(
        Command::new(binary)
            .arg(format!("{prefix}pause"))
            .arg(run)
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let stdout = writer.0.stdout.take().ok_or("missing child stdout")?;
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let result = BufReader::new(stdout.take(9))
            .read_until(b'\n', &mut buf)
            .map(|_| buf);
        let _ = tx.send(result);
    });
    let signal = rx.recv_timeout(deadline)??;
    if signal != b"DURABLE\n" {
        return Err("no durable acquisition checkpoint".into());
    }
    let pid = writer.0.id();
    writer.0.kill()?;
    if wait(&mut writer.0, Duration::from_secs(20))?.signal() != Some(9) {
        return Err("simulation did not interrupt a running process".into());
    }
    println!("SIGKILL pid={pid} after three durable acquisitions");
    let mut resume = OwnedChild(
        Command::new(binary)
            .arg(format!("{prefix}resume"))
            .arg(run)
            .spawn()?,
    );
    if !wait(&mut resume.0, deadline)?.success() {
        return Err("resume failed".into());
    }
    compare_receipts(run, prefix)?;
    println!("Restart matched uninterrupted journal and costs");
    Ok(())
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if !(2..=3).contains(&args.len()) {
        return Err("usage: this-peer-interrupt <binary> <run> [prefix]".into());
    }
    let binary = std::fs::canonicalize(&args[0])?;
    let run = std::fs::canonicalize(&args[1])?;
    let prefix = args
        .get(2)
        .map(|x| x.to_str().ok_or("non-UTF8 prefix"))
        .transpose()?
        .unwrap_or("");
    if !matches!(
        prefix,
        "" | "allocation-"
            | "allocation-15-"
            | "allocation-reserved-"
            | "allocation-fresh-"
            | "allocation-dual-"
    ) {
        return Err("unknown interruption prefix".into());
    }
    #[cfg(unix)]
    {
        interrupt(&binary, &run, prefix, Duration::from_secs(300))
    }
    #[cfg(not(unix))]
    {
        let _ = (binary, run, prefix);
        Err("SIGKILL witness requires Unix".into())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_keys_rejected() {
        assert!(decode(br#"{"outcome":{"x":1,"x":2}}"#).is_err());
    }
    #[test]
    fn typed_values() {
        assert_ne!(decode(b"true").unwrap(), decode(b"1").unwrap());
    }
    #[test]
    fn receipt_layouts() {
        let root = Path::new("/x");
        assert_eq!(
            receipt_paths(root, ""),
            (root.join("recovery.json"), root.join("runs.jsonl"))
        );
        assert_eq!(
            receipt_paths(root, "allocation-15-").0,
            root.join("recovery-15.json")
        );
        for x in ["reserved", "fresh", "dual"] {
            assert_eq!(
                receipt_paths(root, &format!("allocation-{x}-")).0,
                root.join(x).join(format!("recovery-{x}.json"))
            );
        }
    }
}
