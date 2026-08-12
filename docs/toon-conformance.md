# TOON conformance

htoon's tabular blocks are [TOON](https://github.com/toon-format/toon). The rest
of the output — the indented element skeleton — is not, by design. This
documents what "conformant" means here, how it is checked, and what once went
wrong.

## What is and isn't TOON

| | TOON? |
|---|---|
| A tabular block: `key[N]{fields}:` plus its rows | **yes** |
| The whole document | **no** — it fails immediately with *"Top-level document must start with a key-value or array-header line"* |
| A block line carrying a `§N` anchor | **no** — `§N` is an htoon annotation with no place in the grammar |

The anchor point matters in practice: `htoon fetch` defaults to `--anchors
none`, so fetched output has TOON-clean blocks. `htoon convert` defaults to
`--anchors landmarks` for local files, where navigating back to source lines is
worth more than block-level TOON purity. Pass `--anchors none` if you intend to
feed blocks to a TOON decoder.

## Checked, not asserted

The claim was once wrong, which is why it is now tested.

An earlier version emitted keys and field names bare regardless of content.
Every block still decoded against the reference implementation, because that
decoder is lenient — but the written grammar (§7.3) requires a bare key to match
`^[A-Za-z_][A-Za-z0-9_.]*$`, and markup-derived names routinely do not. Measured
across 51 real pages at the time:

| | count | violating §7.3 |
|---|---:|---:|
| block keys | 1,828 | 376 (20.6%) |
| field names | 13,540 | 8,684 (64.1%) |

Offending characters were `@` (attribute slots such as `a@href`), `-`
(hyphenated CSS classes), `+` (compound rows of an interleaved cycle, `tr.athing+tr`)
and `:`. A strict decoder would have rejected about a fifth of the block
headers. **A lenient decoder is not a specification.**

Keys and field names are now quoted when the grammar requires it. The cost is
about 0.2% of output, because it applies to the header only — once per block,
never per row.

## How it is checked

**In `cargo test`, with no extra runtime** —
`crates/htoon-cli/tests/toon_conformance.rs` converts the fixture corpus and
verifies that every block key and field name is either bare-legal or quoted,
that each header's declared row count matches the rows that follow, and that
every row carries exactly as many values as the header declares. That last one
catches a value hiding an unquoted delimiter, which would silently shift every
later column. One test asserts the check is not vacuous — that some name really
did need quoting.

**Against the reference implementation, manually.** The reference is TypeScript,
so this needs Node and deliberately stays outside `cargo test`:

```bash
mkdir -p /tmp/toon-check && cd /tmp/toon-check
npm init -y >/dev/null && npm install @toon-format/toon

# Convert with anchors off, then hand each block to the reference decoder.
htoon convert --no-legend --anchors none page.html > page.htoon
```

Extract each `key[N]{...}:` header with its indented rows, dedent so the header
sits at column 0 and rows at two spaces, and call `decode()` on the result.
Verify the row count and per-row field arity, and that `decode(encode(v))`
round-trips — parsing alone does not prove the values survived quoting.

Include a deliberately malformed block as a negative control. A conformance
check that cannot fail proves nothing; this one should reject both an unquoted
delimiter inside a value and a row whose arity disagrees with its header.
