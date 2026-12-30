# The shapes

All files are JSON with camelCase names and `contract` 1, except `judged.json`, which every
quality gate writes alike.

## Report (`--json`, `--report`)

Schema: [schema/report.schema.json](../schema/report.schema.json). Example from a real run:
[schema/report.example.json](../schema/report.example.json).

| Member | Content |
|---|---|
| `contract` | 1 |
| `tool` | `name`, `version` |
| `folder` | `digest`, `digestIs` (how it is made), `files` |
| `design` | `kind`, `entries`, `provenance` as the design file gave them; absent without a design |
| `verdict` | `passed`, `failed` or `unproven` |
| `unproven` | the ids that are unproven; any blocks a pass |
| `unmeasured` | the ids nobody can measure yet, and those only a person can say while none has; they do not count |
| `checks` | one entry per finding; a rule or check that holds everywhere has one `passed` entry |
| `origins` | every other host the pages asked for something |
| `allowed` | what an `@allow-line` of the pattern file let through, as `path:line: kind`, never the text or the pattern; empty when nothing |
| `served` | every path given with `--served`, whether a link used it or not; absent when none was given |

One entry of `checks`:

| Member | Content |
|---|---|
| `id` | `cwbq.<rule>` or `cdsq.<category>.<field>` |
| `state` | `passed`, `failed`, `unproven`, `unmeasured` |
| `who` | `code`, `model`, `person` |
| `page`, `width` | where it was seen; the first screen when several show the same (`note` names them all) |
| `wanted`, `seen` | the value asked for and what was found |
| `where` | element, file and line (for the scanners only that and the kind, never the text of the line), or the other findings of the same kind |
| `reason` | in plain words, why it failed, stayed unproven or cannot be measured |
| `note` | further detail: screens, how it was counted, when it would be kept |

## Digest

For every file of the folder the line `<sha256 in hex>  <path with />`, sorted by the bytes of the
path; the digest is the sha256 of those lines. In the folder, the same number comes from:

```sh
find . -type f -printf '%P\n' | LC_ALL=C sort | xargs -d '\n' sha256sum | sha256sum
```

Symbolic links and special files are refused.

## Design file (read)

What `cds checks --json` writes: `contract`, `kind`, `provenance`, `checks[]`, `unchecked[]`.
Used of a check: `id`, `category`, `entry`, `field`, `value`, `examples`, `parts`, `unit`, `who`,
`how`, `ask`, `measure`, `kept`, `reason`. A range is `[min, max]`.

| In the design | In the report |
|---|---|
| `examples` instead of `value` | a check for code is unmeasured: a program cannot measure against an example |
| `parts` instead of `value` | a check for code is unmeasured: nobody measures parts yet |
| a measure that is not in the table below | unmeasured, with its name |
| a field in `unchecked` | unmeasured: set in the design, no check exists |
| `who` is `person` and no person has answered | unmeasured: a page never waits for a person; a person's `no` fails it |

For a model or a person, examples and parts are handed on as `wanted`.

### Where a measure finds nothing, or cannot read

| Found | State |
|---|---|
| no running text (line length, body typeface), no text (ink, contrast), no pictures (alt texts), no code, no headings, no pointer targets | `passed`; `note` begins "nothing to measure: no … on this page", or names the pages without it |
| text on pictures or gradients, no `<main>` or no sections to count, running text that no paragraph holds or that does not wrap though it is long, a wanted value in a form the measure does not know | `unproven` and a question (`who`: model or person) |
| the browser, axe-core or a scanner did not do its part | `unproven`, no question |

## Measures

The pages of the design are all pages but `404.html`.

| Measure | How it is taken |
|---|---|
| `layout.content_width` | window of at least 1440 px (wanted + 160): the first box from `<body>` to `<main>` that does not fill the window, else the widest such box inside; ±2 px |
| `type.line_measure` | median characters of the full lines of paragraphs in `<main>` |
| `web.section_count` | `<section>` elements of `<main>` not inside another one, without a first one that holds the `h1`; `h2` when `section-flow` is `continuous-prose` |
| `web.transfer_kb` | first load at 1280 px without scrolling: the files' bodies, text compressed with brotli quality 4; other hosts as received; 1 KB = 1000 bytes |
| `web.font_loading` | `@font-face` rules, loaded fonts and font requests; a foreign style sheet counts as a font sheet when its address says `font` or `typekit` |
| `web.share_card` | the `og:` and `twitter:` metadata of each page; a picture on the page's own host must be in the folder |
| `web.machine_views` | feed and sitemap well-formed, JSON-LD parses and has `@context`, `llms.txt` begins with a heading, a `.md` beside each page; `mcp-endpoint` is unmeasured |
| `web.landmarks`, `web.alt_text` | the matching axe-core rules; an `alt` of only spaces fails |
| `web.reflow` | at 320, 390 and 1280 px: no sideways scrolling, no overlapping or cut sections, no broken picture or style sheet |
| `layout.target_size` | every pointer target on every screen; links inside a sentence are excepted |
| `colour.srgb` | ground, ink, accent: CIELAB distance (1976) at most 2 |
| `colour.polarity` | ground lighter than ink and above middle grey (luminance 0.18) for light; the reverse for dark |
| `colour.contrast` | every text on its background at 1280 px, light and dark; text on pictures or gradients leaves it unproven |
| `type.font_family` | the first family each heading, paragraph and code element asks for |
| `colour.contrast_composited` | every text on what lies behind it, half-transparent fills laid over each other; at least `contrast-min` (4.5 when unset), 4.6 on such fills; no readable text or disabled control below opacity 1; hover and selection are not set off |
| `type.font_size` | `type-base`: the size most of the running text of `<main>` has, that of `<body>` without any; ±0.5 px |
| `web.vitals` | unmeasured: needs Lighthouse |

Ground, ink and typefaces are read in the dark scheme when the design's `polarity` is `dark`,
otherwise in the light one.

## Questions (`cwbq look`)

`questions.json`: `contract`, `digest`, `design`, `questions[]` with `id`, `who`, `wanted`, `unit`, `ask`
(yes means kept), `how`, `pictures[]`. Pictures are named
`<page>-<desktop|phone>-<light|dark>-<first|whole>.png`; `/` in a page's path becomes `__`.

Besides the checks the design gives a model or a person, a check of code that could not read some
page is a question: `who` is `model` (a person may answer), `ask` is "Is this so: …?" made of the
check's `kept` sentence, and `pictures` are those of the pages in question.

## Answers (`--answers`)

| Member | Content |
|---|---|
| `contract` | 1 |
| `digest` | of the folder the answers are about |
| `design` | as in `questions.json` |
| `by` | `{"who":"person"}` or `{"who":"model","maker":…,"model":…}` |
| `answers[]` | `id`, `answer`: `yes`, `no`, `cannot-tell`; optional `note` |

An id that is no question of the design, or one answered twice, makes the check not run; so does an
answer for a check that the program decided itself, passed or failed. An answer for a check that
stayed open because a tool did not do its part is left aside.

`design` is the sha256 over the checks of the design file, each as JSON with sorted keys on a line,
the lines sorted: order and spacing of the file do not change it, any wanted value or question does.
Answers about another folder or another design count for nothing: their checks stay unproven.

## judged.json

One line beside the report, written when `--report` and `--place` are given; the next run over
the same folder replaces it. Its shape and rules are the ones every quality gate shares:
[`caie`'s schema](https://git.corbet.ch/corbet-ai/caie/src/commit/bbb1d6e36dc417f248684b832e900bca61fd92d3/schemas/judged-event.schema.json)
and the section "What a quality gate says" of its README. What is `cwbq`'s own:

| Member | Content |
|---|---|
| `gate` | `name` `corbet-web/cwbq`, `commit` of the program |
| `judge` | `code` |
| `piece` | `place`, `type` (`web.page` unless said), `digest` (the folder's), `previous` when said |
| `result` | `failed`: a check failed; `void`: the verdict is unproven; else `passed` |
| `reasons` | Failed: `cause` `model`, `code` the check id. Void: `cause` `ours`, `code` the tool that did not do its part (`chromium`, `axe-core`, `leak-scan`, `gitleaks`), else `unproven` |
| `checks` | each id once with its worst result; an unmeasured one is `unproven` and does not make the line void; `judge` (`person` or `{maker, model}`) where somebody answered |
| `request_id`, `made_by` | only what was said |
| `parts` | from the design's provenance: `design` `<piece>:<entry>` for each entry, `checks` for `cdsq`, each with its `commit` |

No line is written, and one sentence on standard error says why, when the program does not know
the commit it was built from (`CWBQ_COMMIT` at build time, else HEAD of an unchanged checkout) or
when what was told or read breaks a rule of the shared line. The verdict and the exit code stand.

## Problem (exit code 2)

On standard error, RFC 9457: `type` (`urn:cwbq:<kind>`), `title`, `detail`.
