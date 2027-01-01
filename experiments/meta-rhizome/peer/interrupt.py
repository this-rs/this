"""Linux process boundary only. Strategy and evidence are native Rust."""
from pathlib import Path
import json
import signal
import subprocess
import sys

binary = str(Path(sys.argv[1]).resolve(strict=True))
run = str(Path(sys.argv[2]).resolve(strict=True))
prefix = sys.argv[3] if len(sys.argv) > 3 else ""
with subprocess.Popen([binary, prefix + "pause", run], stdout=subprocess.PIPE) as writer:
    try:
        if writer.stdout.readline() != b"DURABLE\n":
            raise RuntimeError("no durable acquisition checkpoint")
        writer.kill()
        if writer.wait(timeout=20) != -signal.SIGKILL:
            raise RuntimeError("simulation did not interrupt a running process")
        print(f"SIGKILL pid={writer.pid} after three durable acquisitions", flush=True)
    finally:
        if writer.poll() is None:
            writer.kill()
subprocess.run([binary, prefix + "resume", run], check=True)
print("Restart matched uninterrupted journal and costs")
# The Rust worker has finished. Only now compare to the unbroken evaluator log.
folder = Path(run)
case = prefix.removeprefix("allocation-").removesuffix("-")
if case in ("reserved", "fresh", "dual"):
    folder = folder / case
receipt = f"recovery-{case}.json" if case else "recovery.json"
report = json.loads((folder / receipt).read_bytes())
if sum(json.loads(line) == report["outcome"] for line in (folder / "runs.jsonl").read_bytes().splitlines()) != 1:
    raise RuntimeError("no unique matching uninterrupted outcome")
