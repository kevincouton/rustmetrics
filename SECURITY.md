# Security Policy

## Supported versions

Security fixes are applied to the latest released minor line only.

| Version | Supported | Notes |
| --- | --- | --- |
| Latest `0.2.x` release (`v0.2.1`) | Yes | Latest release; prebuilt binaries ship with `.sha256` checksums. |
| Older `v0.2.0` and earlier tags (`< v0.2.1`) | No | Upgrade to the latest release before reporting or applying workarounds. |
| `main` (unreleased commits) | Best effort | Fixes land on `main` first and ship in the next tag. |

## Scope

rustmetrics is a CLI tool that aggregates test coverage, dead-code, and
function-size metrics for Rust projects. In scope for security reports:

- Vulnerabilities in rustmetrics itself (e.g. unsafe handling of untrusted
  project paths or TOML configuration, code execution via wrapped cargo
  subcommands beyond their documented purpose).
- Vulnerabilities in dependencies that rustmetrics pulls in and exposes to
  users.
- Leaked credentials or sensitive data in this repository.

Out of scope: issues in the Rust projects you analyze *with* rustmetrics, and
vulnerabilities already publicly disclosed and tracked in the RustSec advisory
database.

## Reporting a Vulnerability

Please report vulnerabilities **privately** via GitHub:

- Use [GitHub private vulnerability reporting](https://github.com/kevincouton/rustmetrics/security/advisories/new)
  to open a private security advisory. Private vulnerability reporting is
  enabled on `kevincouton/rustmetrics` (verified via GitHub repository security
  settings and API).

Do **not** open a public issue for undisclosed vulnerabilities. Please do not
post PoC exploit code or credentials in public issue comments.

## Response Expectations

- Acknowledgement within 7 days.
- An initial assessment and, if accepted, a remediation plan within 30 days.
- Reporters will be credited in the fix commit/release notes unless they
  prefer to remain anonymous.

This project is maintained by a single maintainer on a best-effort basis;
thank you for your patience and responsible disclosure.

## Threat model summary

Understand what running `rustmetrics` in CI or pre-push hooks executes and emits:

- **Executes local tools and builds project code.** rustmetrics spawns `cargo llvm-cov` (which compiles and **executes your crate's build scripts, proc macros, and tests**), `cargo check` (compiles build scripts/proc macros), and `cargo-machete`. It also runs `git diff` / `git rev-parse` in the repository. Treat running rustmetrics on an untrusted pull request the same way you treat running `cargo test` on it.
- **TOML `command` values execute binaries.** Provider config keys such as `coverage.command` and `unused_deps.command` (see `src/config.rs`) name external binaries that rustmetrics executes. **A `rustmetrics.toml` change from an untrusted PR is code execution**: review config changes in CI with least-privilege, read-only `GITHUB_TOKEN` permissions (`permissions: contents: read`), no secrets exposed to fork jobs, and pinned GitHub Actions. Also pin `--config` or review config paths in reusable workflows.
- **Report escaping.** Untrusted function names, file paths, and diagnostic strings are escaped in rendered reports: HTML escaping lives in `src/reporter/html.rs` and is covered by `html_reporter_is_self_contained_and_escaped` in `tests/reporter_formats_test.rs`; Markdown escapes table pipes (`markdown_reporter_has_summary_and_escapes_pipes`); XML/JUnit escapes entities and strips control characters in `escape_xml` (`src/reporter/junit.rs`), covered by `junit_direct_render_escapes_and_parses_with_elementtree` in `tests/sarif_junit_annotate_test.rs` and unit test `escape_xml_strips_control_chars_and_escapes_entities`; SARIF is serialized via `serde_json` (JSON string encoding, never string concatenation). Self-contained HTML never loads third-party scripts. If you find an escaping bypass (XSS in HTML, broken XML, terminal escape injection), report it privately via the advisory link above.
- **No source code bodies in SARIF or reports by default.** SARIF and standard reports contain rule IDs, file paths, line/column ranges, function names, and metric counts — not source code snippets. Source snippets, when added behind explicit opt-in flags, are opt-in only; never upload SARIF or HTML reports from private repositories to public artifact stores without reviewing what paths and metadata they contain.
- **Supply-chain and binary checksum policy.** Release archives and helper tools (`cargo-llvm-cov`, `cargo-machete`) are pinned by version and verified with `.sha256` checksums. `action.yml` fails closed on checksum mismatch **once a tarball downloads** (mandatory `.sha256` verification; missing or mismatched checksum aborts installation). Supply-chain hardening was completed in [#31](https://github.com/kevincouton/rustmetrics/issues/31) (closed), and is enforced continuously by `zizmor` offline workflow audits, `cargo-deny` (`deny.toml`), SHA-pinned `uses:` references, and checksum-verified release/helper downloads. Never disable checksum verification or download binaries over plaintext HTTP. When installing from source, prefer `cargo install --locked` with a pinned `--tag`.
