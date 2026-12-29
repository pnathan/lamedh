# Security Policy

Do not report vulnerabilities in the public issue tracker.

Use GitHub's private vulnerability reporting: the repository's **Security** tab, then **Report a vulnerability**. Include the version, build configuration, a minimal reproducer, and the impact.

In scope: sandbox and capability-gate escapes (`READ-FS`, `CREATE-FS`, `TEMP-FS`, `SHELL`, `IO`), memory-safety bugs in the Rust kernel, and fuel/depth-limit bypasses in sandboxed worlds. Supported: the latest release on `main`.
