# htooner

[![CI](https://github.com/itaiin/htooner/actions/workflows/ci.yml/badge.svg)](https://github.com/itaiin/htooner/actions/workflows/ci.yml)
[![Live benchmark](https://github.com/itaiin/htooner/actions/workflows/live.yml/badge.svg)](https://github.com/itaiin/htooner/actions/workflows/live.yml)

Transcodes HTML into a dense, LLM-legible dialect so agents spend far fewer
tokens reading web pages and HTML files — and reason better about what is left.

**54% fewer bytes across 51 real pages**, with **100% median word retention**
and 99% median link retention — the content an agent actually reads survives.

### On real pages

These matter more than the fixtures, because synthetic markup flatters the
tool. No page is vendored into the repo — they are large, they belong to other
people, and a copy would rot — so the suite fetches them on demand:

```bash
htoon bench --live                                    # the report below
cargo test -p htoon-cli --test live -- --ignored      # with savings floors
```

`corpus/live-pages.json` pins 15 pages spanning the range of real markup:

| page | saved | | page | saved |
|---|---:|---|---|---:|
| sqlite.org, `SELECT` | **96.4%** | | Wikipedia, *HTML* | **40.2%** |
| scrapethissite, countries | **87.5%** | | W3C WCAG 2.1 | **39.6%** |
| books.toscrape | **77.1%** | | rustdoc, `Vec` | **31.9%** |
| quotes.toscrape | **64.4%** | | Rust Book chapter | **27.6%** |
| Wikipedia, *Comparison of languages* | **62.6%** | | RFC 2616 | **10.5%** |
| example.com | **63.0%** | | Project Gutenberg novel | **4.6%** |
| Python `stdtypes` | **54.8%** | | | |
| Wikipedia, *Rust* | **49.4%** | | | |

A wider one-off sweep of **51 pages / 19.8 MB** — Wikipedia in four languages
including RTL Arabic, MDN, Python and Rust docs, WHATWG and W3C specs, RFCs,
Hacker News, Lobsters, blogs, shopping sandboxes, Project Gutenberg, man pages,
arXiv, GitHub — gave **54.3% saved, 100% median word retention, 99.1% median
link retention, zero crashes**. That sweep is what surfaced the bugs in *Design
notes* below.

Every URL in `corpus/live-pages.json` is **content-stable** — Wikipedia entries
are `oldid` permalinks naming one immutable revision, the rest are versioned
docs or frozen standards — so the floors in that manifest mean something across
runs rather than drifting with someone else's edits.

The two low numbers are the honest shape of the problem, not a bug. Both pages
are mostly preformatted text, whose whitespace *is* the content: RFC 2616 is one
giant `<pre>`, and the Rust Book is prose around syntax-highlighted code blocks.
htoon preserves that byte-for-byte, so there is very little to remove. A large
number on RFC 2616 would mean we had started destroying it.

### On the fixture corpus

**70.3% fewer tokens**, asserted against per-fixture floors on every push and
pull request. These fixtures are hand-written and live in the repo, so the
gating suite needs no network.

| fixture | what it is | in | out | saved |
|---|---|---:|---:|---:|
| `code.html` | API reference: highlighted code, ASCII diagram | 2108 | 1113 | 47.2% |
| `docs.html` | prose documentation with a sidebar | 857 | 462 | 46.1% |
| `search.html` | ten search-result cards | 1327 | 564 | 57.5% |
| `table.html` | wide data table | 1525 | 406 | 73.4% |
| `optional.html` | cards with irregular optional fields | 2674 | 711 | 73.4% |
| `listing.html` | 24 product cards, class soup | 4831 | 939 | 80.6% |
| `spa.html` | framework shell, deep wrappers | 1990 | 306 | 84.6% |
| `template.html` | small hand-written repo template | 135 | 81 | 40.0% |
| **total** | | **15447** | **4582** | **70.3%** |

Token counts from `htoon bench` using the `o200k` tokenizer. Reproduce with
`cargo run -p htoon-cli -- bench --no-legend`.

## The idea

The obvious approach — "convert HTML to [TOON](https://github.com/toon-format/toon)"
— does not work on its own. TOON wins by hoisting repeated object keys into one
header row, which needs *uniform* data. HTML is the opposite: a deep, irregular
tree whose sibling elements share a tag name, so strict TOON is forced into
verbose list-form wrappers and the output can end up **larger** than minified
HTML.

The savings actually come from two different problems needing two different
solutions:

- **The irregular skeleton** — best served by Pug/Slim-style indentation, the
  most compact HTML notation there is, and one models already know well.
- **The repeated regions** — table rows, `<li>` lists, product cards, nav
  links. These genuinely *are* uniform arrays, and this is where TOON's header
  hoisting pays off enormously.

So htoon is a hybrid: a Pug-like skeleton with TOON tabular blocks embedded
wherever repetition is detected, plus aggressive pruning and wrapper collapsing
that are worth as much as the format itself.

```
title Catalogue — Northwind Housewares §7
header.site-header>div.site-header__inner.container §27
  nav.site-nav(aria-label=Primary) §30
    "a.site-nav__link"[4]{_,"@href"}: §31
      Home,/
      Products,/products
      About,/about
      Support,/support
main#catalogue.main.main--grid>div.container.container--wide §38
  h1.page-title Housewares §40
  ul.product-grid.grid §42
    "li.product-card.card--grid"[24]{"img@alt","img@src","a.product-card__title","a@href","span.product-card__price","span.product-card__rating","span.product-card__stock"}: §43
      Aurora Desk Lamp,/img/p0.jpg,Aurora Desk Lamp,/products/0,"86.49","3.9",Backorder
      Basalt Mug,/img/p1.jpg,Basalt Mug,/products/1,"16.00","4.8",In stock
      ...
```

## Reading the dialect

| syntax | meaning |
|---|---|
| `tag#id.class` | an element; `>` joins a collapsed single-child chain |
| `(attr=val attr2=val2)` | attributes; boolean attributes appear bare |
| `tag text` | the element's text, when it is the only child |
| `\| text` | a standalone text line |
| `tag[N]{cols}:` | N repeated siblings as TOON rows |
| `_` | the row element's own text |
| `@href` | the row element's own attribute |
| `span.price` | a descendant's text, named by tag and class |
| `a@href` | a descendant's attribute |
| `§142` | the source line the element came from |
| `[N\|]`, `[N⇥]` | the block declares a non-comma delimiter |

Values inside tabular blocks follow TOON's quoting rules, so numeric-looking
strings, `true`/`false`/`null`, and anything containing the active delimiter are
quoted. Keys and field names are quoted when they fall outside TOON's bare-key
grammar, which markup-derived names usually do — `"a@href"`, `"Head-count"`,
`"li.product-card.card--grid"`. See [TOON conformance](#toon-conformance).

Column names come from a real `<thead>` when the table has one:
`tr.row[12]{Region,Q1,Q2,Q3,Q4,YoY,"Head-count",Pipeline}:` — far better than
the positional `td.td2` fallback.

## Install

```bash
cargo build --release
cp target/release/htoon ~/.local/bin/
```

## Use

```bash
htoon convert page.html            # convert a local file
htoon fetch https://example.com    # fetch and convert
htoon stats page.html              # token counts before/after
htoon bench --dir corpus           # savings table across a directory
htoon bench --live                 # same, against real pages over the network
htoon convert --lossless page.html # round-trippable output
htoon decode page.htoon            # lossless output back to HTML
```

Flags: `--profile`, `--lossless`, `--anchors`, `--max-text`, `--min-rows`,
`--max-slots`, `--shape-similarity`, `--no-legend`.

`--shape-similarity` controls how readily two siblings tabularize together. It
measures *containment* — how completely the smaller field set sits inside the
larger — so even `1.0` still groups a row that merely omits optional fields.

### Profiles

| profile | behaviour |
|---|---|
| `conservative` | drops only `script`/`style`, keeps every attribute |
| `balanced` *(default)* | drops noise tags, filters attributes to a semantic allowlist, keeps 2 classes, collapses wrapper chains, renders inline formatting as markdown |
| `aggressive` | balanced, plus drops all classes and page chrome (`nav`/`footer`/`aside`/`header`) |
| `lossless` | keeps everything; output is decodable back to HTML |

## Claude Code integration

A `PostToolUse` hook replaces a tool's output *before the model sees it*, so
existing `Read` and `curl` habits benefit with no prompt changes and the raw
HTML never enters context.

```bash
htoon hook --install   # prints the settings.json snippet
```

It converts `Read` of `.html`/`.htm` files, and `Bash` output from `curl`/`wget`
that sniffs as HTML. `WebFetch` is skipped — it already returns markdown.

**The hook fails open.** Any error, panic, malformed payload, or conversion that
would not actually shrink the output yields `{}`, leaving the original untouched.
A hook that runs on every `Read` must never be able to break reading.

### MCP

`htoon mcp` serves `html_convert` and `html_fetch` over stdio for other MCP
clients.

## Anchors and editing

`Edit` matches on exact strings, not line numbers, so a lossy view can never
support editing directly. Anchors exist for **navigation**: `§142` tells the
agent which lines of the original to re-read when it needs to make a change.

`--anchors landmarks` (default for files) marks elements with an `id`, shallow
structure, and each tabular block. `--anchors none` is the default for fetched
URLs, where there is nothing to edit.

## Fidelity

Lossless round-tripping is defined as **normalized DOM equivalence** — same
elements, attributes, and text — not byte equality. Insignificant whitespace and
attribute ordering are not preserved. Every corpus fixture round-trips under
this definition, checked on every push and pull request.

Lossless output is roughly 20% smaller than its input; it is a fidelity mode,
not a compression mode.

## Testing

```bash
cargo test --workspace
```

`cargo test` is fully offline. The live benchmark is a separate, `#[ignore]`d
suite — a test that fails on a train is a test people stop running:

```bash
cargo test -p htoon-cli --test live -- --ignored --nocapture
```

Beyond unit tests per pass, the corpus suite asserts three things:

- **Savings floors** per fixture, set below measured values as regression
  guards. `template.html` has a lower floor by design: a hand-written template
  is already terse, and the form-semantics attributes htoon keeps are most of
  what remains.
- **Answer survival** — compression alone is not a quality signal, since output
  that is 90% smaller but has dropped the answer is a net loss. Each fixture
  carries questions in `corpus/questions.json` whose answers must appear in the
  converted output.
- **Snapshots** of the emitter, so any change to the dialect is visible in review.

The live suite additionally checks that each fetched page keeps its `<title>`
and at least 80% of its link *targets* — counting URLs, not `href` occurrences,
since a tabularized column writes `@href` once in its header and then a hundred
URLs in the rows.

## TOON conformance

A tabular block is a valid [TOON](https://github.com/toon-format/toon) document
on its own. The output *as a whole* is not, by design — it is a Pug-like
skeleton with TOON blocks embedded in it, and feeding the whole file to a TOON
decoder fails on line 1.

`§N` anchors are an htoon annotation with no place in the TOON grammar, so pass
`--anchors none` if you intend to hand blocks to a decoder. `htoon fetch`
already defaults to that.

This is checked rather than claimed, because the claim was once wrong: an
earlier version emitted every key bare regardless of content. Blocks still
decoded — the reference implementation is lenient — while violating the written
grammar for 20.6% of block keys and 64.1% of field names across 51 real pages.
A lenient decoder is not a specification. Details and the manual cross-check
procedure are in [docs/toon-conformance.md](docs/toon-conformance.md).

## Continuous integration

| workflow | when | what |
|---|---|---|
| `ci.yml` | every push and PR to `main` | `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --workspace`, and a fixture-corpus benchmark run |
| `live.yml` | nightly, on demand, and on PRs touching the manifest or fetch path | the `--ignored` live suite against the fifteen pinned real pages |

The live suite is deliberately **not** a merge gate. It takes around 80 seconds
and depends on fifteen third-party servers, so gating on it would turn someone
else's outage into a red pull request. Nightly still surfaces a real regression
within a day, and a one-off network flake is recognisable for what it is.

## Architecture

```
crates/htoon-core/   parse → prune → collapse → tabularize → emit
crates/htoon-cli/    binary `htoon`, plus the hook handler
crates/htoon-mcp/    stdio MCP server (HTTP-free; the fetcher is injected)
corpus/              fixtures, question sets, live-page manifest, snapshots
```

The pipeline is `parse → prune → inline-markdown → tabularize → merge-wrappers
→ emit`. The split of collapsing into two phases either side of tabularization
is load-bearing rather than cosmetic — see *Design notes*.

Parsing uses `html5ever` with a delegating `TreeSink` that records each
element's source line via `set_current_line`, then lowers into a flat arena IR.

Design notes: `docs/superpowers/specs/2026-08-08-htoon-design.md`.

## Credits and licence

htoon is MIT licensed — see [LICENSE](LICENSE).

The tabular blocks are [**TOON**](https://github.com/toon-format/toon), created
by [Johann Schopplich](https://github.com/johannschopplich): a compact
serialisation that hoists repeated object keys into a single header row. htoon
would not be worth building without it — the whole design rests on the
observation that HTML's repeated regions are exactly the uniform arrays TOON
encodes well.

- Format and reference implementation: <https://github.com/toon-format/toon>
- Specification: <https://github.com/toon-format/spec>
- Site: <https://toonformat.dev>

TOON is MIT licensed, Copyright (c) 2025-PRESENT Johann Schopplich; htooner uses
the same licence so the two are compatible. No TOON source is vendored or
derived here — `crates/htoon-core/src/toon.rs` is an independent Rust
implementation written against the published spec, and the reference TypeScript
implementation is used only as an external cross-check. See
[NOTICE.md](NOTICE.md).

## Known limitations

- No JavaScript execution. A client-rendered page transcodes to its
  server-delivered shell.
- Repetition is only detected between *siblings*. Records split across
  different parents are not grouped.
- Cycles longer than 4 siblings are not detected.
- Preformatted text is folded onto one line with `\n` escapes. It round-trips
  exactly, but a long code block reads worse than it would as real lines.
- The `aggressive` profile can drop information you wanted. It is opt-in.

## Design notes

Two findings from measuring real pages, both of which cost most of the savings
before they were fixed:

**Interleaving.** Hacker News gives each story a title row and a *separate*
subtext row, so no two consecutive siblings ever match and period-1 run
detection finds nothing at all. Detecting a repeating *cycle* of shapes — one
logical record per k siblings — took that page from 17.3% to 50.7%.

**Ids are values, not structure.** Collapsing `td>center>a#up_49214008` bakes a
per-record unique id into the selector chain, which made every row's signature
different and defeated matching entirely. Signatures now record *that* an
element has an id, never *which*, and the id becomes a column.

**Optional fields need containment, not similarity.** Most cards carry a badge
and some do not, so exact matching splits a 30-card grid into five short runs
and leaves the rest ungrouped — 39% saved instead of 73%. Rows now group when
the smaller field set is *contained* in the larger, and the table is built from
the union of every member's fields with absent cells left empty. Jaccard
similarity was the wrong measure: it scores a 3-field row against a 7-field row
at 0.43 and splits exactly the run this exists to keep together. The comparison
is also against the accumulated union rather than the first row, because the
seed is an arbitrary sample — if it happens to be the one fully-populated card,
every plainer card after it is rejected.

**Wrapper collapsing had to move.** Merging single-child chains depends on a
node having exactly one child, so a card with an optional second field collapses
to `li` while one without it collapses to `li>a` — and the two stop looking like
the same kind of record at all. Wrapper merging now runs *after* tabularization
rather than before it.

**Highlighted code exploded, one line per token.** Syntax highlighters wrap
every identifier, number and operator in its own `<span class=…>`. Nothing
collapsed them, so a single rustdoc page emitted over 3,600 span lines and saved
**3%** of 950 KB. Preformatted blocks are now flattened to one text node —
highlighting is presentational, the code is the content, and links inside
survive as markdown. That page went to **32%**, and `docs.python.org` from 38%
to 55%.

**Diagram labels are content.** Dropping whole `<svg>` subtrees also dropped
SQLite's railroad diagrams, which carry the actual keywords — `RECURSIVE`,
`CAST`, `LIKE` — as SVG text. Geometry is discarded, text is kept; that page's
word retention went from 93.8% to 100%.

**A truncated link is worse than a long one.** Capping attribute values at 300
characters looked like a win until measured: corpus-wide it saved under 2% while
breaking a fifth of one page's links. The cap now sits at 1000 — insurance
against unbounded values like base64 data URIs, not a compressor.

**Whitespace is content inside `<pre>`.** Collapsing runs of spaces silently
destroyed every code block and ASCII table — RFC 2616's entire table of contents
came out as one unreadable line. Preformatted subtrees are now preserved
byte-for-byte, which is why that page compresses so little.
