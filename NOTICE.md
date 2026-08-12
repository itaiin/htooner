# Third-party notices

## TOON

htoon embeds **TOON** tabular blocks and follows the TOON specification for
value quoting, escaping, key quoting and delimiter declaration.

- Format and reference implementation: <https://github.com/toon-format/toon>
- Specification: <https://github.com/toon-format/spec>
- Site: <https://toonformat.dev>

TOON is MIT licensed, Copyright (c) 2025-PRESENT Johann Schopplich. htooner is
licensed under the same terms, so the two are compatible.

No TOON source code is vendored or derived here. The encoder in
`crates/htoon-core/src/toon.rs` is an independent Rust implementation written
against the published specification. The reference TypeScript implementation is
used only as an external cross-check when verifying conformance — see
[docs/toon-conformance.md](docs/toon-conformance.md) — and is not a build or
runtime dependency.

htoon output as a whole is **not** a TOON document. It is a hybrid: an indented
Pug-like skeleton with TOON tabular blocks embedded in it. Those blocks, taken
on their own, are TOON.
