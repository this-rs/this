//! The test executable doubles as the three child programs. Use only loopback,
//! an empty model file and a disposable directory. No GPU or installed CLI.
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener},
    path::{Path, PathBuf},
    process::Command,
};

fn serve(args: &[String]) {
    assert_eq!(&args[2..5], ["--host", "127.0.0.1", "--port"]);
    assert!(Path::new(&args[1]).is_file());
    let port: u16 = args[5].parse().unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
    for (i, label) in ["", "blue", "green"].into_iter().enumerate() {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(&stream);
        let mut headers = (&mut reader).lines().map(Result::unwrap);
        let line = headers.next().unwrap();
        let mut len = 0;
        for header in headers.take_while(|line| !line.is_empty()) {
            if let Some(size) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                len = size.trim().parse().unwrap();
            }
        }
        let body = if i == 0 {
            assert!(line.starts_with("GET /health "));
            "{}".to_owned()
        } else {
            assert!(line.starts_with("POST /jspace/inject_knowledge "));
            let mut payload = vec![0; len];
            reader.read_exact(&mut payload).unwrap();
            let data: serde_json::Value = serde_json::from_slice(&payload).unwrap();
            assert_eq!(data["extract_only"], true);
            assert!(
                data["fact_text"]
                    .as_str()
                    .unwrap()
                    .contains(&format!("is {label}."))
            );
            format!(r#"{{"text":"kv_state:{i:016x}"}}"#)
        };
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    }
}

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("-m") => serve(&args),
        Some("init") => fs::create_dir(&args[1]).unwrap(),
        Some("query") => {
            let graph = Path::new(&args[1]);
            let (who, scope, id) = if graph.join("alice").exists() {
                ("bob", "other", 2)
            } else {
                ("alice", "study", 1)
            };
            assert!(args[2].contains(&format!("principal:'{who}', scope:'{scope}'")));
            assert!(args[2].contains(&format!("state:'{id:016x}'")));
            fs::write(graph.join(who), &args[2]).unwrap();
        }
        Some("live_turn_seals_scope_and_revision") => {
            assert_eq!(&args[1..], ["--ignored", "--exact"]);
            let graph = PathBuf::from(env::var_os("THIS_OBRAIN_GRAPH").unwrap());
            for name in ["alice", "bob", ".synthetic-native-recall"] {
                assert!(graph.join(name).is_file());
            }
            assert_eq!(
                env::var_os("THIS_OBRAIN_CLI").unwrap(),
                env::current_exe().unwrap().as_os_str()
            );
            let addr: SocketAddr = env::var("THIS_JSPACE_ADDR").unwrap().parse().unwrap();
            assert!(addr.ip().is_loopback());
            fs::write(
                env::var_os("RECALL_WITNESS").unwrap(),
                graph.to_str().unwrap(),
            )
            .unwrap();
        }
        _ => {
            let tmp = tempfile::tempdir().unwrap();
            let witness = tmp.path().join("witness");
            let model = tmp.path().join("empty model.gguf");
            fs::write(&model, []).unwrap();
            let exe = env::current_exe().unwrap();
            let exit = Command::new(env!("CARGO_BIN_EXE_qualify-native-recall-turn"))
                .args([&exe, &model, &exe, &exe])
                .env("RECALL_WITNESS", &witness)
                .status()
                .unwrap();
            assert!(exit.success());
            let graph = fs::read_to_string(witness).unwrap();
            assert!(!Path::new(&graph).exists(), "temporary graph leaked");
            println!("Synthetic native recall and cleanup passed");
        }
    }
}
