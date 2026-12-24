# Structured Blocks (JSON)

`--to blocks` writes the document as a flat list of typed blocks, each with the page it is on. It is meant for ingestion pipelines such as RAG that cite pages and treat tables, code and headings differently.

```sh
mq-conv report.pdf --to blocks
mq-conv deck.pptx --to blocks --pages 2-4
mq-conv reports/*.pdf --to blocks --output-dir ./out   # one .json each
```

```json
{
  "schema_version": 1,
  "source": { "file": "report.pdf", "format": "pdf" },
  "page_unit": "page",
  "pages": [{ "number": 1, "width": 595.0, "height": 842.0 }],
  "blocks": [
    { "type": "heading", "text": "Summary", "level": 2, "page": 1, "bbox": [72.0, 80.4, 190.2, 96.0] }
  ]
}
```

The [JSON Schema](../reference/blocks.schema.json) describes every field.

## Block types

| `type` | `text` holds | Other fields |
| --- | --- | --- |
| `heading` | the heading | `level` |
| `paragraph` | the paragraph | |
| `list` | the items, one per line | `ordered`, `items` (`depth`, `text`) |
| `table` | the rows, cells joined by `\|` | `rows`, the first being the header |
| `code` | the code | `lang`, if known |
| `quote` | the quoted text | |
| `footnote` | the note or comment | `label` |
| `image` | the alternative text | `url` |
| `html` | the raw HTML | |
| `rule` | nothing | |

`text` is plain text: emphasis and link targets are dropped.

## Pages

`page_unit` says what `page` counts:

| Input | `page_unit` |
| --- | --- |
| PDF | `page` |
| PowerPoint, ODP | `slide` |
| Excel | `sheet` (the name is in `pages`) |
| EPUB, MOBI | `chapter` |
| everything else | `null`, and blocks have no `page` |

Numbers are those of the source, also with `--pages`. Blocks that belong to no page, such as the title and metadata of a PDF, have no `page`.

## Positions

Only PDF input has `bbox`: `[x0, y0, x1, y1]` in PDF points from the top-left corner of the page as displayed (after rotation and cropping). A list has one rectangle around its items. Images and text recognised by OCR may lack one. Rectangles are estimated from glyph positions, so use them to highlight a region rather than as exact outlines.

## Versioning

`schema_version` goes up when a field is removed or changes its meaning. New fields and new block types can appear without a new version, so ignore those you do not know.

## `blocks` and `json`

`--to json` writes the syntax tree of the converted Markdown, with line and column positions in that Markdown. `--to blocks` describes the source document.

`--max-tokens` and `--cursor` do not apply to `blocks`, since they would cut the JSON apart. With several inputs and no `--output-dir`, the JSON documents follow one another, which tools such as `jq` read as a stream.
