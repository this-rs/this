//! Exercise one opted-in Harness turn with a disposable graph and a local model.
use reqwest::{blocking::Client, redirect::Policy};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{Error, Result},
    net::{Ipv4Addr, SocketAddr, TcpListener},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const USAGE: &str =
    "qualify-native-recall-turn <llama-server> <model.gguf> <obrain> <native_recall_turn>";
const TEST: &str = "live_turn_seals_scope_and_revision";
const HTTP_TIMEOUT: Duration = Duration::from_secs(15);

// Keep ownership across every early return. Reap before deleting the graph.
struct Process<const ENGINE: bool>(Child);

impl<const ENGINE: bool> Drop for Process<ENGINE> {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(Some(_))) {
            return;
        }
        #[cfg(unix)]
        if ENGINE {
            // Give the server time to release its model before forced shutdown.
            use rustix::process::{Pid, Signal, kill_process};
            if kill_process(Pid::from_child(&self.0), Signal::TERM).is_ok() {
                let deadline = Instant::now() + Duration::from_secs(12);
                while Instant::now() < deadline {
                    if matches!(self.0.try_wait(), Ok(Some(_))) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(25));
                }
            }
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn checked(command: &mut Command, timeout: Duration) -> Result<()> {
    let mut process = Process::<false>(command.spawn()?);
    let start = Instant::now();
    loop {
        if let Some(status) = process.0.try_wait()? {
            return if status.success() {
                Ok(())
            } else {
                Err(Error::other(format!(
                    "{:?}: {status}",
                    command.get_program()
                )))
            };
        }
        if start.elapsed() >= timeout {
            return Err(Error::new(
                std::io::ErrorKind::TimedOut,
                format!("{:?} timed out", command.get_program()),
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn local_client() -> Result<Client> {
    Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(HTTP_TIMEOUT)
        .build()
        .map_err(Error::other)
}

fn ready(engine: &mut Child, client: &Client, address: SocketAddr) -> Result<()> {
    let url = format!("http://{address}/health");
    let deadline = Instant::now() + Duration::from_secs(85);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        if let Some(status) = engine.try_wait()? {
            return Err(Error::other(format!(
                "engine exited before readiness: {status}"
            )));
        }
        if client
            .get(&url)
            .timeout(left.min(HTTP_TIMEOUT))
            .send()
            .is_ok_and(|r| r.status().is_success() && r.json::<Value>().is_ok())
        {
            return Ok(());
        }
        thread::sleep(
            Duration::from_millis(250).min(deadline.saturating_duration_since(Instant::now())),
        );
    }
    Err(Error::other("local engine did not become ready"))
}

fn fact(label: &str) -> String {
    format!(
        "Repeat the registered label exactly.\nThe registered label is {label}.\nQuestion: What is the registered label?\nThe registered label is {label}.\nQuestion: What is the registered label?\n"
    )
}

fn query(principal: &str, scope: &str, result: &Value) -> Result<String> {
    let state = result["text"]
        .as_str()
        .and_then(|s| s.strip_prefix("kv_state:"))
        .filter(|s| s.len() == 16 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .ok_or_else(|| Error::other("local engine returned an invalid state reference"))?;
    Ok(format!(
        "CREATE (:RecallState {{principal:'{principal}', scope:'{scope}', session:'local', proof:'demo', rev:'{:064x}', eligible:true, state:'{state}'}})",
        10
    ))
}

fn seed(client: &Client, address: SocketAddr, cli: &Path, graph: &Path) -> Result<()> {
    let timeout = Duration::from_secs(10);
    checked(
        Command::new(cli)
            .arg("init")
            .arg(graph)
            .stdout(Stdio::null()),
        timeout,
    )?;
    let url = format!("http://{address}/jspace/inject_knowledge");
    for (principal, scope, label) in [("alice", "study", "blue"), ("bob", "other", "green")] {
        let response = client
            .post(&url)
            .json(&json!({"fact_text": fact(label), "extract_only": true}))
            .send()
            .map_err(Error::other)?;
        if !response.status().is_success() {
            return Err(Error::other(format!(
                "extraction failed: {}",
                response.status()
            )));
        }
        let result = response.json().map_err(Error::other)?;
        let statement = query(principal, scope, &result)?;
        checked(
            Command::new(cli)
                .arg("query")
                .arg(graph)
                .arg(statement)
                .stdout(Stdio::null()),
            timeout,
        )?;
    }
    fs::write(
        graph.join(".synthetic-native-recall"),
        "disposable harness recall witness\n",
    )
}

fn qualify([server, model, cli, tests]: &[PathBuf; 4]) -> Result<()> {
    let root = tempfile::Builder::new()
        .prefix("harness-recall-turn-")
        .tempdir()?;
    let log = fs::File::create(root.path().join("server.log"))?;
    let graph = root.path().join("graph");
    let client = local_client()?;
    let address = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?;
    let mut engine = Process::<true>(
        Command::new(server)
            .arg("-m")
            .arg(model)
            .args(["--host", "127.0.0.1", "--port"])
            .arg(address.port().to_string())
            .args([
                "-c", "1024", "-b", "128", "-ub", "128", "-np", "3", "-t", "2", "-ngl", "99",
            ])
            .current_dir(root.path())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?,
    );
    ready(&mut engine.0, &client, address)?;
    seed(&client, address, cli, &graph)?;
    checked(
        Command::new(tests)
            .args([TEST, "--ignored", "--exact"])
            .env("THIS_JSPACE_ADDR", address.to_string())
            .env("THIS_OBRAIN_CLI", cli)
            .env("THIS_OBRAIN_GRAPH", graph),
        Duration::from_secs(40),
    )
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!("{USAGE}");
        return Ok(());
    }
    let [server, model, cli, tests] = args.as_slice() else {
        return Err(Error::other(USAGE));
    };
    qualify(&[
        fs::canonicalize(server)?,
        fs::canonicalize(model)?,
        fs::canonicalize(cli)?,
        fs::canonicalize(tests)?,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_labels_and_revision() {
        assert_eq!(fact("blue").matches("is blue.\n").count(), 2);
        assert!(fact("green").ends_with("What is the registered label?\n"));
        let result = json!({"text":"kv_state:1234567890abcdef"});
        let q = query("bob", "other", &result).unwrap();
        assert!(q.starts_with(
            "CREATE (:RecallState {principal:'bob', scope:'other', session:'local', proof:'demo'"
        ));
        assert!(q.ends_with(&format!(
            "rev:'{}a', eligible:true, state:'1234567890abcdef'}})",
            "0".repeat(63)
        )));
    }

    #[test]
    fn rejects_missing_or_malformed_references() {
        for value in [
            json!({}),
            json!({"text":17}),
            json!({"text":"0123456789abcdef"}),
        ] {
            assert!(query("alice", "study", &value).is_err());
        }
        for state in [
            "0123456789abcde",
            "0123456789abcdef0",
            "0123456789abcdef\n",
            "0123456789abcdeF",
            "0123456789abcde'",
        ] {
            assert!(
                query(
                    "alice",
                    "study",
                    &json!({"text":format!("kv_state:{state}")})
                )
                .is_err()
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn rejects_command_failure_and_reaps_on_timeout() {
        assert!(checked(&mut Command::new("false"), Duration::from_secs(2)).is_err());
        let error = checked(Command::new("sleep").arg("60"), Duration::ZERO).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    }
}
