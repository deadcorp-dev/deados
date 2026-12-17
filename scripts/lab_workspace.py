"""Windows owns source. DeadOS owns the build directory and a disposable mirror."""
import hashlib
import json
from pathlib import Path
import subprocess

from lab_link import GuestError, LIMIT, relative

WIRE = "crates/protection/src/wpa2/wire.rs"
GEN6 = {"gen6/driver.rs": "scripts/fixtures/gen6_driver.rs",
        "gen6/visibility.rs": "user/triangle/src/visibility.rs"}
DRIVER = {
    WIRE: WIRE,
    "iwl6300/driver.rs": "scripts/fixtures/rust_driver.rs",
    "iwl6300/wlan_abi.rs": "scripts/fixtures/wlan_abi.rs",
    "iwl6300/rust_discovery.rs": "scripts/fixtures/rust_discovery.rs",
    "iwl6300/rust_driver_abi.rs": "scripts/fixtures/rust_driver_abi.rs",
    "iwl6300/beacon.rs": "kernel/src/drivers/wlan/iwl6300/beacon.rs",
}


def encoded(data):
    return json.dumps(data, sort_keys=True, separators=(",", ":"), ensure_ascii=True).encode()


def sha(data):
    return hashlib.sha256(data).hexdigest()


def git(root, *args):
    return subprocess.check_output(["git", "-C", root, "--literal-pathspecs", *args])


def selection(root, paths):
    """Include actual working bytes of tracked and selected non-ignored files."""
    result = {}
    for arg in paths:
        if arg == "iwl6300":
            result.update(DRIVER)
            continue
        if arg == "gen6":
            result.update(GEN6)
            continue
        path = Path(arg)
        if path.is_absolute() or path.drive or ".." in path.parts or not path.parts:
            raise ValueError(f"Select a repository subdirectory or file, got {arg!r}")
        names = git(root, "ls-files", "-z", "--cached", "--others", "--exclude-standard",
                    "--", path.as_posix())
        if not names:
            raise ValueError(f"No source selected by {arg!r}")
        for raw in names.split(b"\0")[:-1]:
            name = raw.decode("utf8")
            if (root / name).exists():
                result[name] = name
    if DRIVER["iwl6300/beacon.rs"] in result:
        result.update(DRIVER)
    if not result:
        raise ValueError("Empty deployment")
    return result


def snapshot(root, selection):
    sources = {}
    for dest, name in selection.items():
        relative("src/" + dest)
        path = root / name
        if (path.resolve(strict=True) != path or not path.is_file()
                or not path.is_relative_to(root) or ".git" in path.parts
                or path.stat().st_size > LIMIT):
            raise ValueError(f"Unsupported source {name!r}")
        sources[dest] = path.read_bytes()
    if len({s.lower() for s in sources}) != len(sources):
        raise ValueError("Case-insensitive destination collision")
    return sources


def verify_receipt(root, receipt):
    """Compare exact working bytes with a successful local job, even offline."""
    record = json.loads(receipt.read_bytes())
    if not isinstance(record, dict) or record.get("exit") != 0:
        raise ValueError("Select a successful build, test or scan receipt")
    job = record.get("job")
    manifest = record.get("manifest")
    if (not isinstance(job, str) or not (job.startswith(("build ", "test ")) or job == "scan iwl6300")
            or not isinstance(manifest, dict) or manifest.get("format") != 1
            or manifest.get("pending") or not manifest.get("files")
            or not isinstance(manifest.get("files"), dict)
            or not isinstance(manifest.get("sources"), dict)
            or not all(isinstance(s, str) for s in manifest["sources"].values())
            or manifest["sources"].keys() != manifest["files"].keys()
            or sha(encoded(manifest["files"])) != manifest.get("snapshot")):
        raise ValueError("Incomplete source identity")
    current = snapshot(root, manifest["sources"])
    changed = [name for name, data in current.items() if sha(data) != manifest["files"][name]]
    if changed:
        raise ValueError("Changed since the guest run: " + ", ".join(changed))
    return job, manifest


class Workspace:
    def __init__(self, link):
        self.link = link
        self.receiver = None
        self.tested = None
        self.gen6 = None

    def manifest(self):
        try:
            raw = self.link.get("manifest.json", 1024 * 1024)
        except GuestError as e:
            if e.code not in (2, 3):
                raise
            return {"files": {}, "sources": {}}
        data = json.loads(raw)
        if (not isinstance(data, dict) or data.get("format") != 1
                or not isinstance(data.get("files"), dict)
                or not isinstance(data.get("sources"), dict)
                or data["sources"].keys() != data["files"].keys()):
            raise ValueError("Invalid lab manifest")
        for name, digest in data["files"].items():
            relative("src/" + name)
            if not isinstance(digest, str) or len(bytes.fromhex(digest)) != 32:
                raise ValueError("Invalid file digest")
        return data

    def deploy(self, root, paths, mirror):
        selected = selection(root, paths)
        sources = snapshot(root, selected)
        old = self.manifest()
        if not mirror and old.get("pending"):
            raise ValueError("Interrupted sync. Repeat the original sync before pushing")
        files = {} if mirror else old["files"].copy()
        origin = {} if mirror else old["sources"].copy()
        files.update({k: sha(v) for k, v in sources.items()})
        origin.update(selected)
        if len({s.lower() for s in files}) != len(files):
            raise ValueError("Case-insensitive filename collision")
        removed = old["files"].keys() - files.keys()
        if any(name.lower() in {s.lower() for s in files} for name in removed):
            raise ValueError("Case-only rename requires a fresh workspace")
        record = {"format": 1, "revision": git(root, "rev-parse", "HEAD").decode().strip(),
                  "sources": origin, "files": files, "snapshot": sha(encoded(files))}
        pending = {**record, "pending": True, "files": {**old["files"], **files},
                   "sources": {**old["sources"], **origin}}
        if len(encoded(pending)) > 1024 * 1024:
            raise ValueError("Manifest exceeds 1 MiB")
        # Never purge unrelated workspace files. A previously mirrored file
        # can disappear only when its recorded content is still intact.
        remove = []
        for name in sorted(removed):
            previous = self.link.digest("src/" + name)
            if previous is not None:
                if previous.hex() != old["files"][name]:
                    raise ValueError(f"Guest file changed. Pull {name!r} first")
                remove.append((name, previous))
        upload = []
        for name, expected in sorted(files.items()):
            previous = self.link.digest("src/" + name)
            if previous is None or previous.hex() != expected:
                if name not in sources:
                    raise ValueError(f"Guest copy of {name!r} is stale. Sync the workspace")
                upload.append(name)
        if upload or remove or old != record:
            self.receiver = None
            self.tested = None
            self.gen6 = None
            self.link.put("manifest.json", encoded(pending))
            for name in upload:
                self.link.put("src/" + name, sources[name])
            for name, digest in remove:
                self.link.request(b"X", digest + relative("src/" + name))
            self.link.put("manifest.json", encoded(record))
        return {"manifest": record, "sent": upload, "removed": [n for n, _ in remove],
                "skipped": len(files) - len(upload)}

    def job(self, job, emit, cancel, *, tile=None):
        record = {}
        if job.startswith(("build ", "test ")) or job == "scan iwl6300":
            record = self.manifest()
            if record.get("pending") or record.get("snapshot") != sha(encoded(record["files"])):
                raise ValueError("No complete deployment. Run sync first")
            target = job.split(" ", 1)[1]
            required = {"iwl6300": DRIVER, "gen6": GEN6}.get(target, [target])
            if any(name not in record["files"] for name in required):
                raise ValueError(f"Sync {target!r} before building")
            for name, digest in record["files"].items():
                if self.link.digest("src/" + name) != bytes.fromhex(digest):
                    raise ValueError(f"Stale guest file {name!r}")
            if job in ("test iwl6300", "scan iwl6300"):
                if self.receiver is None or self.receiver != (
                        record["snapshot"], self.link.digest("out/driver.dll")):
                    raise ValueError("Build the current receiver before testing it")
                if job == "scan iwl6300" and self.tested != self.receiver:
                    raise ValueError("Test the current receiver before scanning")
            if job == "build iwl6300":
                self.receiver = None
            if job == "build gen6":
                self.gen6 = None
            if job == "test gen6":
                if self.gen6 is None or self.gen6 != (record["snapshot"], self.link.digest("out/gen6.dll")):
                    raise ValueError("Build the current Gen6 DLL before testing it")
                if tile is None or cancel():
                    raise ValueError("Missing or cancelled Gen6 tile")
                self.link.put("exchange/gen6/tile.bin", tile)
            if job in ("build iwl6300", "test iwl6300"):
                self.tested = None
        code = self.link.job(job, emit, cancel)
        if job == "test iwl6300" and code == 0:
            self.tested = self.receiver
        if job == "build iwl6300" and code == 0:
            digest = self.link.digest("out/driver.dll")
            if digest is None:
                raise ValueError("Linker produced no receiver")
            self.receiver = record["snapshot"], digest
        if job == "build gen6" and code == 0:
            digest = self.link.digest("out/gen6.dll")
            if digest is None:
                raise ValueError("Linker produced no Gen6 DLL")
            self.gen6 = record["snapshot"], digest
        return code, record
