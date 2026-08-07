# htoon

Transcodes HTML into a dense, LLM-legible dialect so agents spend far fewer
tokens reading web pages and HTML files — and reason better about what is left.

### On real pages

These matter more than the fixtures, because synthetic markup flatters the
tool. Fetched 2026-08-08, converted with the default profile:

| page | in | out | saved |
|---|---:|---:|---:|
| `news.ycombinator.com` | 11971 | 5391 | **55.0%** |
| Rust Book, *What is Ownership?* | 17488 | 8256 | **52.8%** |
| Wikipedia, *Rust (programming language)* | 331293 | 167520 | **49.4%** |

```bash
curl -sL https://news.ycombinator.com/ -o /tmp/hn.html && htoon stats /tmp/hn.html
```

Real pages are not vendored into the repo (size and licensing), so these
numbers are reproduced by fetching rather than asserted in CI.

### On the fixture corpus

**74.3% fewer tokens**, asserted in CI against per-fixture floors.

| fixture | what it is | in | out | saved |
|---|---|---:|---:|---:|
| `docs.html` | prose documentation with a sidebar | 857 | 460 | 46.3% |
| `search.html` | ten search-result cards | 1327 | 568 | 57.2% |
| `table.html` | wide data table | 1525 | 383 | 74.9% |
| `listing.html` | 24 product cards, class soup | 4831 | 955 | 80.2% |
| `spa.html` | framework shell, deep wrappers | 1990 | 295 | 85.2% |
| `template.html` | small hand-written repo template | 135 | 81 | 40.0% |
| **total** | | **10665** | **2742** | **74.3%** |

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
    a[4]{_,@href}: §31
      Home,/
      Products,/products
      About,/about
      Support,/support
main#catalogue.main.main--grid>div.container.container--wide §38
  h1.page-title Housewares §40
  ul.product-grid.grid §42
    li.product-card>div.product-card__inner[24]{img@alt,img@src,a.product-card__title,a@href,span.product-card__price,span.product-card__rating,span.product-card__stock}: §43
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
quoted.

Column names come from a real `<thead>` when the table has one:
`tr[12]{Region,Q1,Q2,Q3,Q4,YoY,Head-count,Pipeline}:`.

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
htoon convert --lossless page.html # round-trippable output
htoon decode page.htoon            # lossless output back to HTML
```

Flags: `--profile`, `--lossless`, `--anchors`, `--max-text`, `--min-rows`,
`--no-legend`.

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
this definition, verified in CI.

Lossless output is roughly 20% smaller than its input; it is a fidelity mode,
not a compression mode.

## Testing

```bash
cargo test --workspace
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

## Architecture

```
crates/htoon-core/   parse → prune → collapse → tabularize → emit
crates/htoon-cli/    binary `htoon`, plus the hook handler
crates/htoon-mcp/    stdio MCP server (HTTP-free; the fetcher is injected)
corpus/              fixtures, question sets, snapshots
```

Parsing uses `html5ever` with a delegating `TreeSink` that records each
element's source line via `set_current_line`, then lowers into a flat arena IR.

Design notes: `docs/superpowers/specs/2026-08-08-htoon-design.md`.

## Known limitations

- No JavaScript execution. A client-rendered page transcodes to its
  server-delivered shell.
- Shape matching is exact: two cards differing by one optional `<span>` land in
  separate runs, and neither may reach the 3-row threshold. This is the single
  biggest remaining source of missed savings on real pages — optional fields
  are everywhere. Tolerant matching, where a shape may skip an absent slot,
  is the obvious next step.
- Repetition is only detected between *siblings*. Records split across
  different parents are not grouped.
- Cycles longer than 4 siblings are not detected.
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
