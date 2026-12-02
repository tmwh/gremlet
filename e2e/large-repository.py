"""Generate a disposable, deterministic bare Git repository for workspace tests."""

import argparse
import json
from pathlib import Path
import random
import subprocess
import tempfile
import time


MIB = 1024 * 1024
FULL = (1024, 1024, 161, 64)
SMOKE = (4, 16, 3, 1)
SPARSE_PATH = "projects/0000"
BRANCH = "refs/heads/main"


def git(repo, *args, **kwargs):
    return subprocess.run(["git", "-C", str(repo), *args], check=True, **kwargs)


def generate(repo, groups, per_group, revisions, payload_mib):
    git(repo, "init", "--quiet", "--bare", "--object-format=sha1", "--initial-branch=main")
    git(repo, "config", "uploadpack.allowFilter", "true")
    git(repo, "config", "uploadpack.allowReachableSHA1InWant", "true")
    git(repo, "config", "gc.auto", "0")

    payload = random.Random(0)
    with subprocess.Popen(
        ["git", "-C", str(repo), "-c", "pack.compression=1", "-c", "fastimport.unpackLimit=0",
         "fast-import", "--quiet",
         "--max-pack-size=1g", "--big-file-threshold=1m"],
        stdin=subprocess.PIPE,
    ) as importer:
        with importer.stdin as stream:
            def data(contents):
                stream.write(f"data {len(contents)}\n".encode() + contents + b"\n")

            def commit(revision, message):
                stream.write(
                    f"commit {BRANCH}\n"
                    f"committer Workspace Fixture <fixture@example.invalid> {1700000000 + revision} +0000\n"
                    .encode()
                )
                data(message.encode())

            for revision in range(revisions):
                commit(revision, f"Update fixture history {revision}")
                stream.write(f"M 100644 inline history/payload.bin\ndata {payload_mib * MIB}\n".encode())
                for _ in range(payload_mib):
                    stream.write(payload.randbytes(MIB))
                stream.write(b"\n\n")

            blob_count = min(groups * per_group, 8192)
            for blob in range(blob_count):
                stream.write(f"blob\nmark :{blob + 1}\n".encode())
                data(f"Workspace fixture source {blob:04d}\n".encode())

            commit(revisions, "Populate fixture projects")
            stream.write(b"D history/payload.bin\n")
            for group in range(groups):
                for index in range(per_group):
                    blob = (group * 17 + index) % blob_count + 1
                    stream.write(
                        f"M 100644 :{blob} projects/{group:04d}/src/file-{index:04d}.txt\n".encode()
                    )
            stream.write(b"\ndone\n")
        if importer.wait() != 0:
            raise RuntimeError("git fast-import failed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--profile", choices=("full", "smoke"), default="full")
    args = parser.parse_args()
    destination = args.destination.absolute()
    if destination.exists():
        parser.error(f"{destination} already exists")
    groups, per_group, revisions, payload_mib = FULL if args.profile == "full" else SMOKE
    started = time.monotonic()
    with tempfile.TemporaryDirectory(dir=destination.parent) as work:
        repo = Path(work)
        generate(repo, groups, per_group, revisions, payload_mib)
        tree = git(repo, "ls-tree", "-r", "--name-only", "-z", BRANCH, capture_output=True).stdout
        files = tree.count(b"\0")
        packed_bytes = sum(pack.stat().st_size for pack in (repo / "objects/pack").glob("*.pack"))
        if files != groups * per_group or packed_bytes < revisions * payload_mib * MIB:
            raise RuntimeError(f"fixture has {files} tracked files and {packed_bytes} packed bytes")
        commit = git(repo, "rev-parse", BRANCH, capture_output=True, text=True).stdout.strip()
        repo.rename(destination)
    print(json.dumps({
        "commit": commit,
        "files": files,
        "packed_bytes": packed_bytes,
        "sparse_path": SPARSE_PATH,
        "generation_seconds": round(time.monotonic() - started, 2),
    }))


if __name__ == "__main__":
    main()
