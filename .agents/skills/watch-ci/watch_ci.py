#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Wait for every GitHub Actions run on a commit to finish, then report.

    python -I .agents/skills/watch-ci/watch_ci.py <sha> [--repo owner/name]
        [--interval SECONDS] [--timeout SECONDS] [--min-runs N] [--settle SECONDS]

Exit codes: 0 every run succeeded, 1 a run failed or was cancelled,
2 timed out, 3 usage or API error.

Standard library only. Authenticates with GH_TOKEN, GITHUB_TOKEN or the gh CLI login when one
is set (higher rate limit); otherwise polls anonymously and slower. The token
is only sent to api.github.com and is never printed.
"""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import time
import urllib.error
import urllib.request

API = "https://api.github.com"
GOOD = {"success", "skipped", "neutral"}


def log(msg: str) -> None:
    print(time.strftime("%H:%M:%S"), msg, flush=True)


class Client:
    def __init__(self) -> None:
        self.token = os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN") or self._gh_token()

    @staticmethod
    def _gh_token() -> str:
        """The GitHub CLI's own login, if gh is installed and signed in."""
        try:
            out = subprocess.run(["gh", "auth", "token"], capture_output=True, text=True, timeout=15)
        except (OSError, subprocess.SubprocessError):
            return ""
        return out.stdout.strip() if out.returncode == 0 else ""

    def get(self, path: str) -> dict:
        req = urllib.request.Request(API + path)
        req.add_header("Accept", "application/vnd.github+json")
        req.add_header("X-GitHub-Api-Version", "2022-11-28")
        req.add_header("User-Agent", "skiff-watch-ci")
        if self.token:
            req.add_header("Authorization", "Bearer " + self.token)
        while True:
            try:
                with urllib.request.urlopen(req, timeout=30) as resp:
                    return json.load(resp)
            except urllib.error.HTTPError as e:
                remaining = e.headers.get("X-RateLimit-Remaining")
                if e.code in (403, 429) and remaining == "0":
                    reset = int(e.headers.get("X-RateLimit-Reset", "0"))
                    wait = max(30, reset - int(time.time()) + 5)
                    log(f"rate limited; waiting {wait}s for the limit to reset")
                    time.sleep(wait)
                    continue
                if e.code >= 500:
                    log(f"GitHub returned {e.code}; retrying in 30s")
                    time.sleep(30)
                    continue
                raise
            except (urllib.error.URLError, TimeoutError) as e:
                log(f"network error ({e}); retrying in 30s")
                time.sleep(30)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("sha", help="full or short commit SHA that was pushed")
    p.add_argument("--repo", default="devgalib/skiff")
    p.add_argument("--interval", type=int, default=0, help="poll interval (default 30s with a token, 90s without)")
    p.add_argument("--timeout", type=int, default=3 * 3600)
    p.add_argument("--min-runs", type=int, default=1, help="wait until at least this many runs exist")
    p.add_argument("--settle", type=int, default=180,
                   help="how long to wait for runs to appear before giving up on --min-runs")
    a = p.parse_args()

    gh = Client()
    interval = a.interval or (30 if gh.token else 90)
    try:
        sha = gh.get(f"/repos/{a.repo}/commits/{a.sha}")["sha"]
    except urllib.error.HTTPError as e:
        print(f"cannot resolve {a.sha} in {a.repo}: HTTP {e.code}", file=sys.stderr)
        return 3

    log(f"watching {a.repo}@{sha[:7]} (every {interval}s, {'token' if gh.token else 'anonymous'})")
    start = time.time()
    last = ""
    while True:
        runs = gh.get(f"/repos/{a.repo}/actions/runs?head_sha={sha}&per_page=100")["workflow_runs"]
        state = ", ".join(f"{r['name']}#{r['run_number']}={r['conclusion'] or r['status']}" for r in runs)
        if state != last:
            log(state or "no runs yet")
            last = state
        elapsed = time.time() - start
        enough = len(runs) >= a.min_runs or (runs and elapsed > a.settle)
        if enough and all(r["status"] == "completed" for r in runs):
            break
        if not runs and elapsed > a.settle:
            print("no workflow runs appeared for this commit", file=sys.stderr)
            return 3
        if elapsed > a.timeout:
            print("timed out waiting for runs to finish", file=sys.stderr)
            return 2
        time.sleep(interval)

    failed = [r for r in runs if r["conclusion"] not in GOOD]
    print()
    for r in runs:
        mark = "PASS" if r["conclusion"] in GOOD else "FAIL"
        print(f"{mark}  {r['name']} #{r['run_number']} ({r['event']}): {r['conclusion']}  {r['html_url']}")
    for r in failed:
        jobs = gh.get(f"/repos/{a.repo}/actions/runs/{r['id']}/jobs?per_page=100")["jobs"]
        for j in jobs:
            if j["conclusion"] in GOOD:
                continue
            steps = [s["name"] for s in j.get("steps") or [] if s.get("conclusion") not in GOOD | {None}]
            print(f"  job {j['name']}: {j['conclusion']}  (job id {j['id']})  {j['html_url']}")
            for s in steps:
                print(f"    step failed: {s}")
            print(f"    log: https://github.com/{a.repo}/commit/{sha}/checks/{j['id']}/logs")
    print()
    print("ALL GREEN" if not failed else f"{len(failed)} run(s) not green")
    return 0 if not failed else 1


if __name__ == "__main__":
    sys.exit(main())
