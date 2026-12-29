import argparse
import json
import shutil
import subprocess
import tarfile
import tempfile
from pathlib import Path

from installer import (
    ARCHIVE,
    BINS,
    BOOT,
    FILES,
    MANIFEST,
    SIGNATURE,
    check_pair,
    digest,
    prepare,
    require,
    unpack,
    version,
)


def build(source, output, pair):
    check_pair(pair)
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        staging = Path(tmp)
        (staging / "pair.json").write_text(json.dumps(pair, sort_keys=True))
        shutil.copyfile("LICENSE", staging / "LICENSE")
        with tarfile.open(output / ARCHIVE, "w:gz", compresslevel=1) as bundle:
            for name in FILES:
                file = (source if name in BINS or name == "REALITY-NOTICES" else staging) / name
                require(file.is_file() and not file.is_symlink(), f"Invalid input {name}")
                bundle.add(file, arcname=name)
    shutil.copyfile(Path(__file__).with_name("installer.py"), output / BOOT)


def sign(output, pair, tag, private_key):
    version(tag)
    check_pair(pair)
    require(
        digest(output / BOOT) == digest(Path(__file__).with_name("installer.py")),
        "Installer does not match this revision",
    )
    with tempfile.TemporaryDirectory() as tmp:
        stage = Path(tmp)
        unpack(output / ARCHIVE, stage, pair)
        sums = {name: digest(stage / name) for name in FILES}
        sums.update({name: digest(output / name) for name in (BOOT, ARCHIVE)})
        manifest = {"format": 1, "tag": tag, "pair": pair, "sha256": sums}
        (output / MANIFEST).write_text(json.dumps(manifest, sort_keys=True, indent=2) + "\n")
        subprocess.run(
            [
                "openssl",
                "dgst",
                "-sha256",
                "-sign",
                private_key,
                "-out",
                output / SIGNATURE,
                output / MANIFEST,
            ],
            check=True,
        )
        public = stage / "public.pem"
        subprocess.run(["openssl", "pkey", "-in", private_key, "-pubout", "-out", public], check=True)
        verified = stage / "verified"
        verified.mkdir()
        prepare(tag, output, public, verified)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=["build", "sign"])
    parser.add_argument("directory", type=Path)
    parser.add_argument("didvan")
    parser.add_argument("zurvan")
    parser.add_argument("--source", type=Path)
    parser.add_argument("--tag")
    parser.add_argument("--private-key", type=Path)
    args = parser.parse_args()
    pair = {"platform": "linux-x86_64", "didvan": args.didvan, "zurvan": args.zurvan}
    if args.action == "build":
        build(args.source, args.directory, pair)
    else:
        sign(args.directory, pair, args.tag, args.private_key)
