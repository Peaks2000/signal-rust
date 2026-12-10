#!/usr/bin/env python3
"""Compare Signal Rust's pinned sources with official upstream releases."""

import argparse
import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path
from urllib.error import URLError
from urllib.parse import urlsplit
from urllib.request import Request, urlopen

RELEASE_TAG = re.compile(r"v\d+\.\d+\.\d+")
COMMIT = re.compile(r"[a-f0-9]{40}")
GITHUB_API = "https://api.github.com/repos/signalapp"
MAX_BYTES = 4 * 1024 * 1024


def get_json(url):
    request = Request(url, headers={
        "Accept": "application/json",
        "User-Agent": "signal-rust-upstream-check",
    })
    with urlopen(request, timeout=20) as response:
        if urlsplit(response.url).hostname not in {
            "api.github.com", "raw.githubusercontent.com",
        }:
            raise ValueError("Unrecognized upstream response host.")
        payload = response.read(MAX_BYTES + 1)
    if len(payload) > MAX_BYTES:
        raise ValueError("Upstream response exceeded the size limit.")
    return json.loads(payload)


def official_tag_commit(repo, tag):
    ref = f"refs/tags/{tag}"
    entries = subprocess.run(
        ["git", "ls-remote", "--exit-code", f"https://github.com/signalapp/{repo}.git", ref, f"{ref}^{{}}"],
        check=True, capture_output=True, text=True, timeout=30,
    ).stdout.splitlines()
    refs = dict(reversed(entry.split("\t", 1)) for entry in entries)
    commit = refs.get(f"{ref}^{{}}", refs.get(ref, ""))
    if not COMMIT.fullmatch(commit):
        raise ValueError(f"Could not resolve {repo} {tag} to a commit.")
    return commit


def stable_release(repo):
    release = get_json(f"{GITHUB_API}/{repo}/releases/latest")
    tag = release["tag_name"]
    if release["draft"] or release["prerelease"] or not RELEASE_TAG.fullmatch(tag):
        raise ValueError(f"Expected an official stable release for {repo}.")
    return {
        "tag": tag,
        "rev": official_tag_commit(repo, tag),
        "published_at": release["published_at"],
        "url": f"https://github.com/signalapp/{repo}/releases/tag/{tag}",
    }


def public_advisories(repo):
    url = f"https://github.com/signalapp/{repo}/security/advisories"
    try:
        advisories = get_json(f"{GITHUB_API}/{repo}/security-advisories?per_page=20")
    except (URLError, TimeoutError) as error:
        return {"url": url, "status": "unavailable", "error": str(error)}
    return {
        "url": url,
        "status": "checked_recent_public_advisories",
        "items": [
            {key: item.get(key) for key in ("ghsa_id", "cve_id", "severity", "published_at", "html_url")}
            for item in advisories
        ],
    }


def read_project(project):
    with (project / "Cargo.toml").open("rb") as file:
        package = tomllib.load(file)["package"]
    if package["name"] != "signal-rust":
        raise ValueError("Select the root of a Signal Rust checkout.")
    with (project / "UPSTREAM.toml").open("rb") as file:
        upstream = tomllib.load(file)
    version = package["version"].split("+", 1)[0]
    if f"v{version}" != upstream["desktop"]["tag"]:
        raise ValueError("Cargo.toml version and the tracked Desktop tag disagree.")
    with (project / "Cargo.lock").open("rb") as file:
        packages = tomllib.load(file)["package"]
    sources = {
        package["source"] for package in packages
        if package.get("source", "").startswith("git+https://github.com/signalapp/libsignal?")
    }
    libsignal = upstream["libsignal"]
    expected = f"git+https://github.com/signalapp/libsignal?tag={libsignal['tag']}#{libsignal['rev']}"
    if sources != {expected}:
        raise ValueError("Cargo.lock and UPSTREAM.toml disagree on the libsignal source.")
    return upstream


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--project", type=Path, default=Path.cwd())
    args = parser.parse_args()
    try:
        pinned = read_project(args.project)
        desktop = stable_release("Signal-Desktop")
        libsignal = stable_release("libsignal")
        for name, release in (("desktop", desktop), ("libsignal", libsignal)):
            if pinned[name]["tag"] == release["tag"] and pinned[name]["rev"] != release["rev"]:
                raise ValueError(f"The official {name} tag no longer matches the recorded commit.")
        package_url = f"https://raw.githubusercontent.com/signalapp/Signal-Desktop/{desktop['rev']}/package.json"
        manifest = get_json(package_url)
        if f"v{manifest['version']}" != desktop["tag"]:
            raise ValueError("The official Desktop manifest and release tag disagree.")
        desktop["manifest_libsignal"] = manifest["dependencies"]["@signalapp/libsignal-client"]
        desktop["manifest_ringrtc"] = manifest["dependencies"]["@signalapp/ringrtc"]
        if pinned["desktop"]["tag"] == desktop["tag"]:
            for component in ("manifest_libsignal", "manifest_ringrtc"):
                if pinned["desktop"][component] != desktop[component]:
                    raise ValueError("Recorded Desktop dependency versions disagree with the tagged manifest.")
        print(json.dumps({
            "tracked": pinned,
            "official_desktop": desktop,
            "official_libsignal": libsignal,
            "advisories": {repo: public_advisories(repo) for repo in ("Signal-Desktop", "libsignal", "ringrtc")},
        }, indent=2))
    except (KeyError, OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"Upstream check failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
