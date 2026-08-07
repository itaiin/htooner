# htoon — Token-Efficient HTML Encoding for Agents

**Date:** 2026-08-08
**Status:** Approved design, pending implementation

## Problem

Agents (Claude Code and similar) read HTML constantly — fetched web pages and local
`.html` files in repos. Raw HTML is catastrophically token-expensive: attribute soup,
inline scripts and styles, deeply nested wrapper `div`s, and endless repetition of the
same markup shape for every row in a list. A single product listing page can consume
tens of thousands of tokens to convey a few hundred tokens of actual information.

This burns context window, costs money, and measurably degrades reasoning — the signal
is buried in markup noise.

## Goal

A Rust tool, `htoon`, that transcodes HTML into a dense, LLM-legible representation, and
integrates into Claude Code transparently so that existing agent behavior benefits with
no prompt changes.

Success means: large token reduction on real pages **without** loss of comprehension.

## Key Insight

The naive idea — "convert HTML to TOON" — does not work on its own.

[TOON](https://github.com/toon-format/toon) wins by hoisting repeated object keys into a
single header row. That requires *uniform* data. HTML is the opposite: a deep, irregular
tree where sibling elements share a tag name (so a DOM node is not a valid JSON object —
duplicate keys), forcing strict TOON into verbose list-form wrappers. A naive
DOM → JSON → TOON pipeline can produce output *larger* than minified HTML.

The savings decompose into two different problems needing two different solutions:

1. **The irregular skeleton** — best served by Pug/Slim-style indentation notation, which
   is the most compact HTML representation in existence and which models already know
   well from training data.
2. **The repeated regions** — table rows, `<li>` lists, product cards, nav links. These
   genuinely *are* uniform arrays, and this is exactly where TOON's header hoisting pays
   off enormously.

Therefore htoon is a **hybrid dialect**: a Pug-like skeleton with TOON tabular blocks
embedded wherever repetition is detected, and markdown for prose runs.

Independently, a large share of the savings comes from **pruning and wrapper collapsing**,
which is format-agnostic but essential.

### Example output

```
nav
  a[4]{_,@href}:
    Home,/
    Docs,/docs
    Blog,/blog
    API,/api
main#content
  h1 Quarterly Results
  p Revenue grew **12%** yoy, driven by...
  table.data
    tr[3]{region,q1,q2}:
      EMEA,120,134
      APAC,88,97
      AMER,210,203
```

## Scope

**In scope**

- Fetched web pages, both prose content and structured/tabular data.
- Local `.html` / `.htm` files in a repository.
- Two fidelity modes: lossy (default) and lossless with a decoder.
- Three integration surfaces: CLI, Claude Code hook, MCP server.

**Out of scope**

- Browser automation / live DOM interaction trees.
- JavaScript execution or rendering. Input is HTML source as received.

## Architecture

Cargo workspace. All logic in the core library; every surface is a thin shell over it.

```
htoon-core/   parse → prune → collapse → tabularize → emit
htoon-cli/    binary `htoon` — convert | fetch | decode | stats | hook | mcp
htoon-mcp/    stdio MCP server
corpus/       fixture HTML + snapshot goldens + comprehension question sets
```

The Claude Code hook is a **subcommand of the same binary** (`htoon hook`), not a shell or
Python script. It runs on every `Read`, so process startup cost is a real constraint and a
single static Rust binary is the right shape.

### Module boundaries

Each pass is an independent unit with a clear contract, testable in isolation:

| Unit | Input | Output | Depends on |
|---|---|---|---|
| `parse` | bytes | `Dom` (arena of `Node`, line-stamped) | html5ever |
| `prune` | `Dom`, `Profile` | `Dom` | — |
| `collapse` | `Dom` | `Dom` | — |
| `tabularize` | `Dom`, `Profile` | `Dom` (with `TableGroup` nodes) | — |
| `emit` | `Dom`, `EmitOpts` | `String` | TOON quoting rules |
| `decode` | `String` (lossless) | HTML `String` | — |

`Profile` and `EmitOpts` are plain config structs, so each pass can be exercised
directly from tests without constructing a CLI invocation.

## Pipeline

### Parse

`html5ever` with a custom `TreeSink` that stamps each element with its source line number,
captured via the sink's `set_current_line` callback. html5ever is error-tolerant per the
HTML5 spec and always yields a tree, so malformed input never fails the pipeline.

Chosen over `tl` (fast but not spec-compliant) and `lol_html` (a streaming rewriter, not a
DOM) because we need both spec compliance and source positions.

The IR is an arena — `Vec<Node>` with index references — rather than `Rc`-based, so passes
can restructure the tree cheaply.

```rust
struct Node {
    tag: Atom,
    id: Option<Str>,
    classes: Vec<Str>,
    attrs: Vec<(Str, Str)>,
    children: Vec<NodeId>,
    text: Option<Str>,
    line: u32,
}
```

### Prune

Profile-driven. At the balanced default:

- Drop entirely: `script`, `style`, `noscript`, `template`, comments.
- `svg` → a bare placeholder element (its content is never useful, its presence sometimes is).
- `head` reduced to `title` and `meta[name=description]`.
- Attribute allowlist: `href src alt id role aria-* name type value placeholder data-testid`.
- Presentational classes dropped; the first ~2 retained as a hint for selector context.
- Whitespace normalized; empty text nodes dropped.
- Elements with no attributes, no text, and no children removed.
- Text nodes beyond `--max-text` truncated with an explicit marker.

### Collapse

- **Wrapper chains**: a chain of single-child elements merges into one line,
  `div.wrap>div.inner>p`. This is the single largest win on modern framework markup.
- **Inline formatting → markdown**: `<strong>` → `**`, `<em>` → `*`, `<code>` → backticks,
  `<a href>` → `[text](href)`.
- **Prose runs**: an element whose children are all inline or text collapses to a single
  markdown line.

### Tabularize

The TOON payload, and the part that most needs care.

Consecutive siblings are hashed by **subtree shape** — the canonical sequence of
`(depth, tag, has_text, attr_keys)` over the subtree. When `>= min_rows` (default 3)
consecutive siblings share a shape, they collapse into a TOON tabular block.

Column names are **derived to be self-describing**, so the block needs no separate shape
legend: a slot is named by its leaf's tag plus distinguishing class (`a.title`), attribute
slots by `tag@attr` (`a@href`), and the row element's own text by `_`. When a slot belongs
to the row element itself rather than a descendant, the tag prefix is omitted — the row
element's own `href` is `@href`, not `a@href`. Collisions get numeric suffixes.

```
li[24]{a.title,a@href,span.price}:
  Widget,/p/1,9.99
  Gadget,/p/2,19.99
```

Delimiter is selected per block: `,` by default, escalating to `|` then tab when values
contain the current delimiter, using TOON's `[24|]` / `[24<TAB>]` header syntax. Values
that still need it are quoted per TOON's rules (§7.2): empty strings, leading/trailing
whitespace, `true`/`false`/`null`, numeric-looking strings, and strings containing
`: " \ [ ] { }`, the active delimiter, or a leading `-` or `#`.

Shapes with too many variable slots (above a threshold) are left untabularized — a table
with 40 sparse columns is worse than the nested form.

### Emit

Pug-style lines, 2-space indent. A ~60-token format legend is prepended by default;
`--no-legend` suppresses it once the model is known to have it in context.

## Fidelity Modes

**Lossy (default)** — the full pipeline above.

**Lossless (`--lossless`)** — keeps every element and attribute, no wrapper collapse, no
markdown inlining, no truncation. `htoon decode` reconstructs HTML from it. Verified by
re-parsing both the original and the decoded output and comparing normalized DOM trees;
byte equality is explicitly *not* the criterion, since insignificant whitespace and
attribute ordering are not meaningful.

## Anchors and Editing

A consequence worth stating plainly: Claude Code's `Edit` tool matches on **exact strings**,
not line numbers. A lossy view therefore can never support editing directly, no matter how
it is annotated. Anchors exist for **navigation**, not editing.

- `--anchors landmarks` (default for local files) — marks elements carrying an `id`,
  elements at depth ≤ 2, and the start of each tabular block, as `§142`.
- `--anchors none` (default for fetched URLs — there is nothing to edit).
- `--anchors all` — every line, for debugging the tool itself.

Lossy output for a local file ends with a footer stating that the view is lossy and that
editing requires re-reading the raw file, with the anchor line ranges making that cheap
and targeted.

## Profiles

`--profile conservative | balanced | aggressive`, default `balanced`.

- **conservative** — drop only `script`/`style`/comments, collapse whitespace. Keep all
  elements and attributes. Expected savings ~30–40%.
- **balanced** — as described under Prune/Collapse above.
- **aggressive** — balanced, plus drop all classes, drop chrome regions
  (`nav`/`footer`/`aside`/`header`) in content mode, and dedupe boilerplate. Highest
  savings, highest risk of dropping a needed selector or link.

The profile is selectable per invocation and per hook rule, so the hook can choose by source.

## CLI

```
htoon convert <path>          # local file
htoon fetch <url>             # HTTP fetch then convert
htoon decode <path.htoon>     # lossless output only
htoon stats <path|url>        # token counts before/after, savings %
htoon hook [--install]        # PostToolUse hook handler / installer
htoon mcp                     # stdio MCP server
```

Flags: `--profile`, `--lossless`, `--anchors`, `--max-text`, `--min-rows`, `--delim`,
`--no-legend`, `--json`.

## Integration

### Claude Code hook

A `PostToolUse` hook returning `hookSpecificOutput.updatedToolOutput`, which replaces the
tool's result **before the model sees it**. This is what makes the integration fully
transparent — the raw HTML never enters context, and no prompt or agent-behavior change is
required.

Trigger rules:

- `Read` where `file_path` ends in `.html` / `.htm`.
- `Bash` where the command matches `curl|wget` **and** the captured output sniffs as HTML.
- `WebFetch` is **skipped by default** — it already converts to markdown internally, so
  there is little left to win.
- Inputs under ~2 KB are skipped; the transform is not worth its own overhead.

**Fail-open is non-negotiable.** Any error, panic, timeout, or unparseable hook payload
results in an empty `{}` response, leaving the original tool output untouched. A hook that
runs on every `Read` must never be able to break reading.

`htoon hook --install` writes the settings.json entry.

### MCP server

`htoon mcp`, stdio transport, two tools:

- `html_fetch(url, profile?)`
- `html_convert(path | html, profile?)`

Thin wrapper over core, primarily for MCP clients other than Claude Code.

## Testing

**Compression** — `htoon stats` over the fixture corpus with `tiktoken-rs` token counts.
Corpus covers the realistic span: a documentation page, a search-results page, a product
listing, a dense data table, an SPA shell with heavy wrapper nesting, and a repo template
file. Savings thresholds are asserted in tests so regressions surface immediately.

**Comprehension** — the metric that actually validates the dialect choice. A format that
is 90% smaller but 20% misread is a net loss. Each fixture carries a small fixed question
set with known answers ("what is the price of X", "where does the third nav link point").
Questions are answered from raw HTML and from htoon output, and accuracy is compared.

**Per-pass unit tests** — small focused fixtures for `prune`, `collapse`, and
`tabularize`, exercising the core library directly.

**Snapshot tests** — `insta` goldens on the emitter over the corpus, so any output change
is visible in review.

**Round-trip property test** — lossless encode → decode → normalized-DOM comparison.

**Hook tests** — recorded `PostToolUse` JSON payloads (valid, malformed, oversized,
non-HTML) asserting correct output shape and fail-open behavior on every error path.

## Error Handling

| Condition | Behavior |
|---|---|
| Malformed HTML | html5ever recovers per spec; always yields a tree |
| Non-HTML content sniffed | Passed through unchanged |
| Network error in `fetch` | Non-zero exit, clear message on stderr |
| Any error inside the hook | Emit `{}`; original tool output preserved |
| Panic inside the hook | Caught; same as above |

## Dependencies

- `html5ever` — parsing, with a custom line-stamping `TreeSink`
- `clap` — CLI
- `reqwest` (blocking, rustls) — fetch
- `serde_json` — hook and MCP payloads
- `rmcp` — MCP server; hand-rolled stdio JSON-RPC as fallback if the SDK proves heavy
- `tiktoken-rs`, `insta` — dev-dependencies only

## Decisions Made Without Explicit Direction

- `html5ever` over `tl` / `lol_html`, for spec compliance plus source positions.
- Anchors are navigation-only, because `Edit` is string-matched.
- `WebFetch` excluded from hook interception, since its output is already markdown.
- Comprehension testing included in the POC rather than deferred, because it is the only
  check that validates the custom dialect.

## Open Risks

- **Dialect comprehension** is the central bet. Mitigated by the legend header and by
  measuring comprehension directly rather than assuming it.
- **Shape-hash tuning** — too loose and unrelated siblings collapse into a nonsense table;
  too strict and real repetition is missed. Needs iteration against the corpus.
- **Aggressive profile** can drop information the agent needed. It is opt-in, not default.
