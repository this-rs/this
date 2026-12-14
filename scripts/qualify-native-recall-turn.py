#!/usr/bin/env python3
"""Run the opted-in Harness turn against a disposable Obrain graph and local model."""
import argparse
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import tempfile
import time
from urllib.error import URLError
from urllib.request import ProxyHandler, Request, build_opener


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("server", type=Path, help="patched local llama-server")
    parser.add_argument("model", type=Path, help="local Qwen2.5-0.5B-Instruct Q4_K_M GGUF")
    parser.add_argument("obrain", type=Path, help="local Obrain CLI with GQL")
    parser.add_argument("test_binary", type=Path, help="cargo-built native_recall_turn test")
    args = parser.parse_args()
    server, model, cli, tests = (
        p.resolve(strict=True) for p in (args.server, args.model, args.obrain, args.test_binary)
    )
    with tempfile.TemporaryDirectory(prefix="harness-recall-turn-") as directory:
        root = Path(directory)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        address = f"127.0.0.1:{port}"
        opener = build_opener(ProxyHandler({}))

        def fetch(route, payload=None):
            data = None if payload is None else json.dumps(payload).encode()
            req = Request(f"http://{address}{route}", data, {"Content-Type": "application/json"})
            with opener.open(req, timeout=15) as result:
                return json.load(result)

        with (root / "server.log").open("w") as log:
            engine = subprocess.Popen(
                [str(server), "-m", str(model), "--host", "127.0.0.1", "--port", str(port),
                 "-c", "1024", "-b", "128", "-ub", "128", "-np", "3", "-t", "2", "-ngl", "99"],
                cwd=root, stdout=log, stderr=log,
            )
            try:
                deadline = time.monotonic() + 85
                while time.monotonic() < deadline and engine.poll() is None:
                    try:
                        fetch("/health")
                        break
                    except (URLError, TimeoutError):
                        time.sleep(0.25)
                else:
                    raise RuntimeError("local engine did not become ready")
                graph = root / "graph"
                subprocess.run([cli, "init", graph], check=True, capture_output=True, timeout=10)
                for principal, scope, label in (("alice", "study", "blue"), ("bob", "other", "green")):
                    fact = (
                        "Repeat the registered label exactly.\n"
                        f"The registered label is {label}.\n"
                        f"Question: What is the registered label?\nThe registered label is {label}.\n"
                        "Question: What is the registered label?\n"
                    )
                    extract = fetch("/jspace/inject_knowledge", {"fact_text": fact, "extract_only": True})
                    matched = re.fullmatch(r"kv_state:([a-f0-9]{16})", extract["text"])
                    if not matched:
                        raise RuntimeError("local engine returned an invalid state reference")
                    ref = matched[1]
                    query = (
                        "CREATE (:RecallState {"
                        f"principal:'{principal}', scope:'{scope}', session:'local', proof:'demo', "
                        f"rev:'{'0' * 63}a', eligible:true, state:'{ref}'"
                        "})"
                    )
                    subprocess.run([cli, "query", graph, query], check=True, capture_output=True, timeout=10)
                (graph / ".synthetic-native-recall").write_text("disposable harness recall witness\n")
                env = dict(os.environ, THIS_JSPACE_ADDR=address, THIS_OBRAIN_CLI=str(cli),
                           THIS_OBRAIN_GRAPH=str(graph))
                subprocess.run([tests, "live_turn_seals_scope_and_revision", "--ignored", "--exact"],
                               env=env, check=True, timeout=40)
            finally:
                if engine.poll() is None:
                    engine.terminate()
                    try:
                        engine.wait(timeout=12)
                    except subprocess.TimeoutExpired:
                        engine.kill()
                        engine.wait(timeout=5)


if __name__ == "__main__":
    main()
