# Changelog

## 0.1.0

First release: the gate a finished web page passes before it goes online.

- `cwbq check <folder>` looks for faults in a real browser: overflow, broken links and pictures, accessibility, console and policy errors, private strings and secrets.
- With `--design` it holds the pages against what `cds checks --json` says was wanted, and answers passed, failed or unproven.
- `cwbq look` writes pictures and questions for what only a model or a person can judge.
- With `--place` it writes the one `judged.json` line that every quality gate shares.
- With `--served <path>` a path the host answers itself needs no file: a link to it is no dead link, and the report names the paths it was told.
- The report names in `allowed` what an `@allow-line` of the pattern file let through: path, line and kind.
