# Front Matter

`--front-matter` starts the Markdown with a YAML block built from the input's metadata, so the metadata travels with the text into a RAG index or knowledge base:

```sh
mq-conv report.pdf --front-matter
```

```yaml
---
title: "Annual report"
author: "Jane Doe"
created: "2026-01-15T09:30:00+09:00"
pages: 12
source: "report.pdf"
format: "pdf"
---
```

Fields without a value are left out. Every string is double-quoted and escaped; `pages` is a number.

## Fields

`title`, `author`, `subject`, `description`, `keywords`, `publisher`, `language`, `album`, `genre`, `created`, `modified`, `date`, `pages`, `source` (the input file name, not set for stdin) and `format`.

| Input | Read from |
| - | - |
| PDF | the Info dictionary and the page count |
| Word, PowerPoint, Excel (xlsx) | `docProps/core.xml` and `app.xml` |
| ODT, ODP, ODS | `meta.xml` |
| EPUB, MOBI | the OPF package document, the MOBI headers |
| RTF | the `\info` group |
| E-mail | subject, sender and date |
| Audio, video | tags |
| Image | EXIF |
| Jupyter notebook | notebook metadata |

Other formats get `source` and `format` only. Values are what the file stores: a `pages` count saved by a word processor can be out of date.

## With other options

- `--to`: front matter is part of Markdown output, so the two cannot be combined.
- `-q`: the query runs over the document body, and the front matter is written before its result.
- `--max-tokens`, `--cursor`: every chunk starts with the front matter, which counts against the budget. Cursors are the same with or without it.
- Several files: each document starts with its own front matter in place of the `---` separator. Use `--output-dir` to get one well-formed file per input.
