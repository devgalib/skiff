---
name: watch-ci
description: Use after every git push to this repository (and after starting a workflow by hand, such as a Release dry run). Watches all GitHub Actions runs for the pushed commit in the background and keeps the task open, fixing and re-pushing, until every run is green. The task is not finished while any run is queued, running, failed or cancelled.
---

# Watch CI until it is green

A push is not "done" when `git push` returns. It is done when every GitHub
Actions run for that commit has finished successfully. Follow this loop after
**every** push to `devgalib/skiff`, and after starting any workflow by hand.

## The loop

1. **Push, then note the commit.**
   `git rev-parse HEAD` gives the SHA that was pushed.

2. **Start the watcher in the background** (Bash tool, `run_in_background: true`):

   ```bash
   python -I .agents/skills/watch-ci/watch_ci.py <sha>
   ```

   - For a push to `main`, add `--min-runs 2 --settle 900`: CI runs first,
     and when it passes the Release workflow starts on the same commit. It
     publishes a release when the `Cargo.toml` version is new, and otherwise
     stops after "Check version". Wait for both.
   - Also use `--min-runs 2` when you started a workflow by hand on the same
     commit (for example a Release dry run).
   - The watcher needs no extra tools. It authenticates with `GH_TOKEN`,
     `GITHUB_TOKEN` or the `gh` CLI's login when one is available (polls every
     30 s); otherwise it polls anonymously every 90 s and waits out GitHub's
     60-requests-per-hour anonymous limit if it hits it. Never read a token out
     of a credential store to set one.
   - Exit code 0 means every run passed, 1 means a run failed or was
     cancelled, 2 means a timeout, 3 means a usage or API error.

3. **Do not end the task while the watcher runs.** Keep the step "Watch CI"
   in progress on the task list, and do not call the final wrap-up or write a
   "done" message. You are re-invoked automatically when the background
   command exits. Do other useful work meanwhile, or simply wait for it.
   Do not poll the output file, and do not run foreground sleeps.

4. **When the watcher exits, read its output.**
   - **0, ALL GREEN:** the task may now be completed. Report which runs passed.
   - **1, a run failed:** the output lists each failing job, the step that
     failed, and a log URL. Read the log:
     - with `gh`: `gh run view <run-id> --log-failed`;
     - without `gh`: open the printed `.../checks/<job id>/logs` URL in the
       browser, which redirects to the plain-text log. The error is usually
       near the end; search for `error`, `##[error]`, `FAILED`, `exit code`.

     Find the root cause, fix it locally, verify what can be verified locally
     (`cargo fmt --check`, `cargo clippy --workspace --all-targets`,
     `cargo test --workspace`), commit, push, and **go back to step 1** with
     the new SHA.
   - **A job was cancelled** ("Canceling since a higher priority waiting
     request exists"): a newer push superseded it, so it is not a real
     failure. Watch the newer commit instead. If it happened on `main`, check
     that CI's `concurrency.cancel-in-progress` is still limited to pull
     requests.
   - **2 or 3:** check https://www.githubstatus.com and the Actions page,
     then restart the watcher.

5. **Repeat until green.** Stop early only when the fix needs something only
   the user can give: a repository secret (for example the signing
   certificate), a settings change, an approval, or a decision between
   approaches. Then ask that one question and say exactly what is still red.

## Rules while fixing

- Commit only as `devgalib <86350811+devgalib@users.noreply.github.com>`.
  No personal email may appear in a commit, file or log.
- Never weaken a check to make it pass (no `continue-on-error`, no deleted
  tests, no blanket `#[allow]`). A documented, narrow exception is fine when
  the finding does not apply, for example an advisory ignore in `deny.toml`
  with its reason and the condition for removing it.
- Fix the cause, not the symptom. If the same job fails twice for different
  reasons, read the whole job definition before the next push so you don't
  learn about problems one run at a time.
- Do not merge Dependabot or contributor pull requests as part of this loop.

## Where things live

| What | Where |
|---|---|
| CI (every push and PR) | `.github/workflows/ci.yml` |
| Release (automatic after CI on a version bump; a tag `v*`; or by hand as a dry run) | `.github/workflows/release.yml`, steps in `docs/RELEASING.md` |
| Linux packaging (tar, deb, rpm, AppImage) | `scripts/package-linux.sh`, `packaging/linux/skiff.spec` |
| Windows packaging (zip, Inno Setup installer) | `scripts/build-windows.ps1`, `packaging/windows/skiff.iss` |
| Dependency policy | `deny.toml` |
