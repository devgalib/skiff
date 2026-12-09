# Security policy

## Supported versions

Security fixes go into the latest release. Please update to it before reporting.

| Version | Supported |
|---|---|
| Latest release | Yes |
| Older releases | No |

## Reporting a vulnerability

**Please don't open a public issue for security problems.**

Report it privately through GitHub: go to the [Security tab](https://github.com/devgalib/skiff/security) and choose **Report a vulnerability** ([direct link](https://github.com/devgalib/skiff/security/advisories/new)). Only the maintainers can see it.

Please include:

- the Skiff version and operating systems involved,
- what an attacker can do and what they need (for example "any device on the same LAN"),
- steps or a small proof of concept to reproduce it.

You can expect an acknowledgement within 7 days. Once a fix is released, the advisory is published and you're credited, unless you'd rather stay anonymous.

## Scope and design

Skiff is built for networks you trust, such as a home or office LAN. **Transfers are not encrypted**, so anyone who can watch the local network can read the data in transit. That's a documented limitation, not a vulnerability.

Problems we especially want to hear about:

- writing files outside the chosen download folder (path traversal, symlinks, reserved names),
- a transfer starting without the receiver's approval, or bypassing "trusted device" checks,
- crashes, hangs or unbounded memory use triggered by malformed network messages,
- running code or changing settings on another device over the network.

## Verifying downloads

Every release includes `SHA256SUMS.txt` and signed build provenance created by GitHub Actions. To confirm a file was built from this repository by the official workflow:

```bash
gh attestation verify Skiff-0.1.0-x86_64.AppImage --repo devgalib/skiff
```
