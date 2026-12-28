# Dependency security triage — 2026-12-28 local validation round

Scope: the four vulnerability advisories reported by `cargo audit` at the final
release audit (`11dd9bb3350fc670cd234931fead7b1df571fea9`). Raw before/after
JSON lives in `target/local-validation-1228/cargo-audit-*.json` (not committed;
`target/` is machine-local evidence). Everything below was verified against the
real lockfile and the published crate sources on this machine.

## Results at a glance

| Advisory | Package | Path before | Disposition |
|---|---|---|---|
| RUSTSEC-2026-0594 | `cookie 0.16.2` | `webdriver 0.54.0` → servo embedder/script traits | **Fixed** — vendored `webdriver` with the unused `cookie` dependency removed |
| RUSTSEC-2026-0459 | `libsqlite3-sys 0.36.0` | `rusqlite 0.38.0` → `sea-query-rusqlite`, `servo-net`, `servo-storage` | **Fixed** — vendored `rusqlite 0.38.0` re-pinned to `libsqlite3-sys 0.41.0` (fixed), one-line FFI adaptation plus two call-site adaptations in vendored `servo-storage` |
| RUSTSEC-2026-0724 | `zbus 6.8.0` | `notify-rust 4.19.1` → `gpui_platform_linux` | **Fixed** — lockfile update to `zbus 6.9.0` (patched `>=6.9.0`); constraint already allowed it |
| RUSTSEC-2026-0724 | `zbus 5.19.0` | `accesskit_unix`/`atspi`/`ashpd`/`oo7` → `gpui_platform_linux`; `servo` geolocation feature | **Unresolved — upstream-blocked**, documented below, not hidden |

`cargo audit` after the fixes: 1 vulnerability (`zbus 5.19.0`) + 12
unmaintained-crate warnings (unchanged; unmaintained warnings are distinct from
vulnerabilities and were triaged in the release audit).

## What was changed and why it is honest

### `cookie 0.16.2` — removed, not upgraded

`webdriver 0.54.0` is the latest published release and still declares
`cookie = "0.16"`. Inspection of its actual sources shows the crate never uses
any `cookie` type: the only reference is a vestigial `extern crate cookie;` in
`src/lib.rs`; the WebDriver cookie wire types in `src/common.rs` are plain
serde structs. The vendored copy (`vendor/webdriver`, exactly `0.54.0` as
published) deletes the dependency declaration and the `extern crate` line only.
No behavioral surface changes; `cargo tree` no longer contains `cookie 0.16`.

### `libsqlite3-sys 0.36.0` — fixed bindings with the stable rusqlite API kept

Upgrading the tree to `rusqlite 0.44` would require vendoring `servo-net`
(crates.io, 1.3 MiB) and `sea-query-rusqlite` plus adapting three consumers to
a semver-breaking API. Instead `vendor/rusqlite` is the published `0.38.0`
crate with one dependency line moved to `libsqlite3-sys 0.41.0` (the fixed
release line). The only FFI-visible change that affects the crate is
`libsqlite3_sys::Error::extended_code` becoming `NonZero<i32>`; this required:

- `vendor/rusqlite/src/error.rs`: `err.extended_code` → `err.extended_code.into()`
  (the exact conversion rusqlite 0.44 itself uses);
- `vendor/servo-storage/shared/mod.rs`: two comparisons now use
  `extended_code.get()`.

`cargo check --workspace --locked` passes. Runtime exposure note: IndexedDB is
unsupported/default-disabled in this product and the Servo disk cache is not
used (memory-only cache), so SQLite is largely dormant here — but the linked
library is now the fixed one regardless.

### `zbus 6.8.0 → 6.9.0`

`notify-rust 4.19.1` constrains `zbus = "6"`, so `cargo update -p zbus@6.8.0
--precise 6.9.0` was sufficient; no source changes.

### `zbus 5.19.0` — precise upstream blocker

The advisory (local denial of service: a D-Bus peer can halt a victim
connection with an unknown header field/flag; CVSS availability-only, local
user) is fixed in `zbus >= 6.9.0` only. The remaining `5.19.0` copy enters
through `gpui_platform_linux` (the Ely-pinned GPUI fork, a git dependency this
repo does not own) and Servo's `geolocation` feature:

- `accesskit_unix 0.24.2` — the **latest published** version — requires
  `zbus = "5.19"` directly (verified against the published crate).
- `atspi 0.30.0` — the **latest published** version — still requires
  `zbus = "5.5"` (verified). The entire AT-SPI accessibility stack
  (`atspi-common`, `atspi-proxies`, `zbus_names`, `zvariant` v5) has no zbus-6
  release line as of 2026-12-28.
- `ashpd 0.14.3` and `oo7 0.7.3` did move to zbus 6, but the copies in this
  tree are pinned by `gpui_platform_linux`'s own manifest, which this repo
  cannot change without forking the Ely-pinned GPUI platform crate — explicitly
  out of bounds per the GPUI patch rules this workspace follows.
- Cutting the accessibility/portal/secret-service stack out of GPUI or
  disabling Servo's geolocation feature would remove real (if partial) product
  surface — upstream parity would regress, which the owner explicitly
  disallowed ("isolate unsupported functionality only if parity preserved").

Mitigating context, honestly scoped: the product is already documented as an
unsandboxed local-preview browser; the attack requires a hostile local process
on the same D-Bus session/system bus and causes denial of service only (no
integrity or confidentiality impact). This does **not** make the advisory
resolved: it remains a known unresolved security advisory and, per the owner's
release gate, blocks integration into `main`.

## Reproduce

```sh
cargo audit --json   # expect: exactly one vulnerability, zbus 5.19.0
cargo tree --locked -i zbus@5.19.0
cargo tree --locked -i libsqlite3-sys   # 0.41.0 only
cargo tree --locked -i zbus@6.9.0       # notify-rust path
```

## Update 2026-12-28: zbus 5.19.1 backport applied (`OWNER-SECURITY-BACKPORT-1228-0600-ZEN`)

Upstream published `zbus 5.19.1` + `zbus_macros 5.19.1` on crates.io at
2026-12-28 ~01:00 UTC (non-yanked; crate sha256
`2da099b19fd41254aef284ef9072100ec53f8f456bad64bd819155c333253b0b` verified
against the crates.io API metadata before use). Verified evidence:

- Official changelog at tag `zbus-5.19.1` (release commit
  `b3af732dcebcdb42deac9574013059d6bfe3adff`, confirmed via GitHub API)
  explicitly lists the security fixes: ignore header fields with unknown codes
  as the D-Bus specification requires (RUSTSEC-2026-0724, #2264) and ignore
  unknown message flags.
- The published 5.19.0→5.19.1 source diff was inspected directly: `FieldCode`
  gains `#[serde(other)] Unknown` (code 0 remains an error), message flags
  deserialize with `BitFlags::from_bits_truncate`, and upstream added the
  regression tests `unknown_field_and_early_fds` and `unknown_flags`.

The lockfile now resolves `zbus 5.19.1` / `zbus_macros 5.19.1` with no other
dependency changes (`cargo update -p zbus@5.19.0 --precise 5.19.1`; caret
constraints in `accesskit_unix`/`atspi`/`ashpd`/`oo7`/Servo all accept 5.19.1).
Accessibility, portals, secret-service and Servo geolocation are untouched.

**Residual scanner blocker, stated exactly:** `cargo audit` (RustSec database
as of 2026-12-28) still flags RUSTSEC-2026-0724 for `zbus 5.19.1`, because the
advisory metadata currently names only `>= 6.9.0` as patched — the database has
not yet been updated for the official 5.19.1 backport. The code-level fix is
verifiably present in the tree; the scanner flag is a metadata lag, but it is
**not** hidden, ignored or overridden here: no `audit.toml` ignore was added.
Per the owner's instruction, main integration is not performed while the
scanner still reports the advisory; the exact upstream fix evidence above is
the input for an explicit human security-review decision.


## Update 2026-12-28: audit-fix re-scan (feature branch `audit-fixes/go-20261228-1751`)

Re-running `cargo audit --json` on the unchanged lockfile during the owner
audit-fix round, with a freshly fetched RustSec advisory DB, now exits **0**:
**0 vulnerability advisories** and **12 unmaintained-crate warnings** remain.
The earlier metadata lag for `zbus 5.19.1` is no longer reported by this
advisory snapshot; no `audit.toml` ignore was added. Raw output and exit code
are retained in the external fix evidence under `logs/cargo-audit.json` /
`logs/cargo-audit.exit`. Unmaintained transitive crates (`bincode`, `chrono`,
`paste`, `ttf-parser`, `unic-*`, zbus support crates) remain risk to replace as
upstream allows; zero vulnerabilities does not make the unsandboxed preview
production-safe.
