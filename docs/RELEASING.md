# Releasing Skiff

Every push to `main` runs CI. A release is published automatically when the version number changes:

| Trigger | Workflow | Result |
|---|---|---|
| Push to `main`, or a pull request | [CI](../.github/workflows/ci.yml) | Checks only: formatting, lints, tests on Linux, Windows and Fedora, metadata, dependency audit |
| CI passes on a `main` commit whose `Cargo.toml` version has no release yet | [Release](../.github/workflows/release.yml) | Builds every package from that commit, creates the tag `v<version>` and publishes a GitHub Release |
| CI passes on a `main` commit whose version is already released | [Release](../.github/workflows/release.yml) | Nothing to do: the run stops after "Check version" |
| Push a tag like `v0.2.0` by hand | [Release](../.github/workflows/release.yml) | Same as an automatic release; the tag must match `Cargo.toml` |
| Run "Release" by hand in the Actions tab | [Release](../.github/workflows/release.yml) | Dry run: builds every package and keeps them as a workflow artifact, no release |

## Cutting a release

1. Bump `version` in the root `Cargo.toml` (for example `0.2.0`) and run `cargo build` so `Cargo.lock` updates.
2. In `CHANGELOG.md`, rename the `[Unreleased]` notes to the new version and date, and add a fresh empty `[Unreleased]` section.
3. Add a `<release>` entry in `packaging/linux/io.github.devgalib.Skiff.metainfo.xml`, and update `AppVersion` in `packaging/windows/skiff.iss`.
4. Commit (`git commit -am "Release 0.2.0"`) and push to `main`, or merge a pull request that contains the bump.

That's all. When CI passes on that commit, the Release workflow builds every package from exactly that commit, creates the tag `v0.2.0` and publishes the release with generated notes, usually within 10 minutes. If CI fails, nothing is published; fix it and push again. A version containing a hyphen (`0.2.0-beta.1`) becomes a pre-release.

## What gets built

| File | Platform |
|---|---|
| `Skiff-<ver>-windows-x64-setup.exe` | Windows 10/11, x64 (also installs on Windows 11 on ARM) |
| `Skiff-<ver>-windows-arm64-setup.exe` | Windows 11 on ARM, native |
| `Skiff-<ver>-windows-<arch>-portable.zip` | Same, without installing |
| `skiff-<ver>-1.<arch>.rpm` | Fedora, RHEL, CentOS Stream, openSUSE |
| `skiff_<ver>_<amd64\|arm64>.deb` | Debian, Ubuntu, Linux Mint, Pop!_OS, elementary |
| `Skiff-<ver>-<arch>.AppImage` | Any Linux distribution |
| `skiff-<ver>-linux-<arch>.tar.gz` | Any Linux distribution, manual install |
| `SHA256SUMS.txt` | Checksums of all of the above |

Linux binaries are built on Ubuntu 22.04 (glibc 2.35), so they also run on older distributions.

## Integrity and signing

**Linux and all files:** every release gets `SHA256SUMS.txt` and signed [build provenance attestations](https://docs.github.com/actions/security-for-github-actions/using-artifact-attestations) (Sigstore, keyless). They prove a file was built from this repository by the Release workflow, with no signing key to manage or leak. Users verify with:

```bash
gh attestation verify <file> --repo devgalib/skiff
```

**Windows Authenticode (optional):** unsigned `.exe` files work, but Windows SmartScreen shows an "unknown publisher" warning until the app builds reputation. Signing removes the warning. It needs a code-signing certificate, which GitHub can't create for you. Options:

- [SignPath Foundation](https://signpath.org): free code signing for open-source projects (apply with the repository).
- [Azure Trusted Signing](https://learn.microsoft.com/azure/trusted-signing/): low monthly cost.
- A commercial OV/EV code-signing certificate.

With a `.pfx` certificate, add two repository secrets under **Settings → Secrets and variables → Actions**:

| Secret | Value |
|---|---|
| `WINDOWS_CERTIFICATE` | The `.pfx` file, base64-encoded: `[Convert]::ToBase64String([IO.File]::ReadAllBytes("cert.pfx"))` |
| `WINDOWS_CERTIFICATE_PASSWORD` | The `.pfx` password |

The Release workflow then signs `skiff.exe`, `skiff-cli.exe` and the installer automatically. Without the secrets, it skips signing. Never commit a certificate or password to the repository.

## Analytics and telemetry

Skiff has no analytics, telemetry or crash reporting, and makes no internet connections. That's intentional: it moves private files between your own devices, and adding tracking (such as Firebase Analytics) would undermine that trust. Please keep it this way. If usage numbers are ever needed, GitHub's release download counts and repository traffic insights are enough.
