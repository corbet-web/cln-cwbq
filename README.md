# cwbq

The check a finished web page passes before it goes online. You give it the folder that would be
published. It looks for faults, compares the pages with the design they were built by, and answers
`passed`, `failed` or `unproven`. It does not care who made the page: a generator, an AI model or a
person.

## The loop

1. Get the design as one JSON file: each wanted value and who checks it
   ([its shape](docs/REPORT.md); our design store, `cds`, writes it with `cds checks --json`).
2. Build the folder.
3. `cwbq check` the folder against the design and for faults.
4. What fails goes back to whoever built it. Go to 2.
5. Only a folder that passed goes online.

## Run it

```sh
cwbq check public                                   # faults only; the design part stays unproven
cwbq check public --design design.json              # faults and design
cwbq check public --design design.json --json       # the report for a program
cwbq look  public --design design.json --out ../look   # pictures and questions
cwbq check public --design design.json --answers ../look/answers.json --report ../report.json
cwbq check public --report ../report.json --place org/site   # and ../judged.json
cwbq check public --served /mcp                     # the host answers /mcp itself
cwbq digest public                                  # names this exact state of the folder
cwbq --version                                      # the version and the commit it was built from
```

`--design -` reads the design from standard input. Reports, answers and pictures must lie outside
the checked folder.

`--served <path>`, which may be given several times, names a path the host answers itself, so no
file of the folder stands for it. `cwbq.link` then takes a link to exactly that path as kept (a
query or `#part` is not part of the path; there are no patterns). The path begins with `/`. The
report names every path it was told, so that a reader sees what was excused; one that no link uses
is no fault.

Whoever publishes does not check a folder again: they take the maker's report, made with exit
code 0, see that `cwbq digest` of what they publish is its `folder.digest`, and read `served` and
`allowed` to know what was let through. A scan made elsewhere judges like this one only with the
same pattern file (`CWBQ_LEAK_PATTERNS`).

| Exit code | Meaning |
|---|---|
| 0 | passed |
| 1 | failed |
| 2 | the check could not run; a problem (RFC 9457) is on standard error |
| 3 | unproven |

## What a check can say

| State | Meaning | In the verdict |
|---|---|---|
| `passed` | it was looked at and it holds | |
| `failed` | it was looked at and it does not hold | the folder fails |
| `unproven` | somebody could have looked and did not: a missing tool, a scanner without patterns, a question nobody answered, no design, something on the page the program cannot read (text on a picture) | blocks: exit 3 |
| `unmeasured` | nobody can look yet: the measure is not built, or needs something no run of ours has (`web.vitals`, `mcp-endpoint`, an example to compare with). Or only a person can say, and none has | does not count; always said |

The verdict is `passed`, `failed` or `unproven`. Nothing is passed because nobody looked. What is
unmeasured stands in `unmeasured[]` and in the last line for people:

```
PASSED: 0 failed, 0 unproven, 21 passed, 1 that nobody can measure yet: cdsq.web.whole.web.vitals; …
```

## What is checked for every folder

| Rule | Fails when |
|---|---|
| `cwbq.page` | the folder holds no `.html` page |
| `cwbq.placeholder` | `{{`, `}}`, `{%`, `TODO`, `lorem`, `undefined` or `NaN` is in the text a visitor reads (template braces inside code samples are fine) |
| `cwbq.link` | a link, picture, script, style sheet or `srcset` entry points at no file of the folder (`_redirects` counts, and `--served`) |
| `cwbq.leak` | `leak-scan` finds a private string, or the folder brings `.leak-allow`. What an `@allow-line` of the pattern file lets through passes and is named in `allowed` |
| `cwbq.secret` | `gitleaks` finds a secret, or the folder brings `.gitleaks.toml` or `.gitleaksignore` |
| `cwbq.overflow` | the page is wider than a window of 360, 768 or 1280 px |
| `cwbq.offscreen` | an element reaches outside the window |
| `cwbq.empty` | a section shows nothing |
| `cwbq.image` | a picture does not load |
| `cwbq.a11y` | axe-core finds a violation (WCAG A and AA rules and its best practices) |
| `cwbq.console` | the console holds an error |
| `cwbq.request` | a request fails |
| `cwbq.csp` | the page's own `Content-Security-Policy` refuses something the page wants |

The pages run in headless Chromium in light and dark, served on this machine with the headers that
`_headers` sets. The policy you publish is the policy they are checked under. Addresses work as on
Cloudflare's static hosting: `/about` leads to `about.html`, redirects in `_redirects` win.

## Design checks

The design file lists checks, each with the wanted value. Those a program can take are measured:
width of the page container, line length, number of sections, weight of the first load, font
loading, share card, machine-readable views, landmarks, alternative texts, reflow, target size,
ground, ink, accent, light or dark, contrast (also over half-transparent fills), body text size and
typefaces. Any other measure is `unmeasured` with its name. Where the design shows an example
instead of a value, or wants something part by part, a program cannot measure it: `unmeasured`, as
is every field the design sets that has no check.
The design file is what `cds checks --json` writes. The details are in
[docs/REPORT.md](docs/REPORT.md).

## Code first, eyes where code cannot see

| What a measure finds | The check |
|---|---|
| nothing it applies to (a line length on a page without running text, alt texts without pictures) | `passed`, with a note that says so |
| something it cannot read (text on a picture, sections it cannot count) | `unproven`, and a question |
| something it can read | `passed` or `failed`; no answer changes that |

## Answering the questions

Some things only a model or a person can judge. `cwbq look` writes, for every page, pictures on a
desktop and a phone, light and dark, the first screen and the whole page, and `questions.json`.
There are the design's own questions, and one for every check of code that could not read a page:
"Is this so: " and the sentence that says when it is kept. Somebody who did **not** build the page
looks and writes `answers.json`:

```json
{
  "contract": 1,
  "digest": "the digest from questions.json",
  "design": "the design from questions.json",
  "by": { "who": "person" },
  "answers": [
    { "id": "cdsq.web.signature", "answer": "yes" },
    { "id": "cdsq.web.never", "answer": "no", "note": "a pop-up covers the text" }
  ]
}
```

| Rule | |
|---|---|
| `answer` | `yes` (the design is kept), `no`, or `cannot-tell` (stays unproven) |
| `digest` | answers count only for the folder they were given about |
| `design` | and only for the design they were asked for: change a wanted value and ask again |
| `by` | `{"who":"person"}`, or `{"who":"model","maker":"…","model":"…"}` |
| | a person may answer a question meant for a model, never the other way round |
| a question for a person | never holds a page up: open, it stands in `unmeasured[]`. A person's `no` fails the folder |
| measured | an answer for a check that code decided is refused (exit code 2) |

## judged.json

So that whoever collects results can learn which model makes good pages, `check` writes one line
of JSON, `judged.json`, beside the `--report` file, when `--place <org/repo>` says where the piece
is from. The gate judges and writes it down; it rates no model. Without `--place` no line is
written and the program says so. What the caller does not say is left out. The line is the one
every quality gate shares (`corbet-ai/caie`); it names the commit of `cwbq`, so a build that does
not know its commit writes none.

| Option | Member of the line |
|---|---|
| `--place <org/repo>` | `piece.place` |
| `--type <word or path>` | `piece.type`, `web.page` unless said |
| `--previous <sha256:…>` | `piece.previous` |
| `--request-id <id>` | `request_id` |
| `--maker`, `--model`, `--session` | `made_by` |

`result` is `passed`, `failed` (the page's doing) or `void` (something of ours did not judge it).
What `cwbq` puts into it is in [docs/REPORT.md](docs/REPORT.md).

## Where the program comes from

A release holds `cwbq` for Linux x86_64 as one static program,
`cwbq-v<version>-x86_64-unknown-linux-musl`, with its `SHA256SUMS`. What it needs at run time is
below.

## What it needs

| Tool | Found by | Without it |
|---|---|---|
| Chromium | `CWBQ_CHROMIUM`, else `chromium` on PATH | the browser checks are unproven |
| axe-core 4 | `CWBQ_AXE` (the `axe.min.js` of the npm package `axe-core`) | accessibility is unproven |
| [leak-scan](https://git.corbet.ch/corbet-nix/nixtest/src/commit/54d176172cd9a7eb47718142078f3773c415351c/tools/leak-scan) (a Python script) | `CWBQ_LEAKSCAN` and its patterns `CWBQ_LEAK_PATTERNS` | `cwbq.leak` is unproven |
| gitleaks | on PATH | `cwbq.secret` is unproven |

| Setting | Effect |
|---|---|
| `CWBQ_STEP_SECS` | time limit for one page on one screen, default 30 |
| `CWBQ_OFFLINE=1` | the browser resolves no other host, so nothing leaves this machine |
| `CWBQ_NO_SANDBOX=1` | for containers where Chromium's sandbox cannot start |

The page's scripts really run, and unless `CWBQ_OFFLINE` is set it asks other hosts for what it
asks a visitor's browser for. The report lists those hosts under `origins`. The graphics card is
never used.

## Build and test

```sh
cargo build --release
CWBQ_AXE=/path/to/axe.min.js cargo test
```

The tests need Chromium and axe-core and fail when one is missing. They send nothing to other hosts
and use stand-ins for the two scanners. With `CWBQ_TEST_REAL=1` one more test runs the real ones
(`CWBQ_LEAKSCAN`, `gitleaks` on PATH) over an invented secret and an invented private name.
The build notes the commit it was made from (`CWBQ_COMMIT`, else HEAD of an unchanged
checkout).

## Dependencies

| Crate | Why |
|---|---|
| `serde`, `serde_json` | the report, the design and answers files, the DevTools protocol |
| `caie`, `anyhow` | the line of `judged.json`, the same for every quality gate |
| `sha2` | the digest |
| `regex` | placeholders, `_headers` patterns, addresses in style sheets |
| `html5gum` | reads HTML as a browser tokenizes it, without building a tree |
| `roxmltree` | tells whether a feed or sitemap is well-formed |
| `brotli` | counts the weight as a host would send it |
| `base64` | the pictures arrive in base64 |
| `rustix` | ends the browser's whole process group without `unsafe` |

The browser is driven over `--remote-debugging-pipe`, so no port is open for it. A small `sh`
command moves the two pipes to the descriptors Chromium expects, and removes the browser's profile
folder even when `cwbq` itself is killed.
