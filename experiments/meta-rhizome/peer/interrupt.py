"""Linux process boundary only. Strategy and evidence are native Rust."""
from pathlib import Path
import signal
import subprocess
import sys

binary = str(Path(sys.argv[1]).resolve(strict=True))
run = str(Path(sys.argv[2]).resolve(strict=True))
with subprocess.Popen([binary, "pause", run], stdout=subprocess.PIPE) as writer:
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
subprocess.run([binary, "resume", run], check=True)
print("Restart matched uninterrupted journal and costs")
