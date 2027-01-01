# CLI

```text
Usage: mq-conv [OPTIONS] [FILES]...

Arguments:
  [FILES]...  Input file paths (reads from stdin if omitted)

Options:
  -f, --format <FORMAT>          Force a specific format instead of auto-detecting
  -o, --output-dir <OUTPUT_DIR>  Output directory for individual output files (one per input file)
      --keep-going               Keep converting other files after a failure and report failed files at the end
      --quiet                    Hide batch progress without suppressing errors
      --verbose                  Log each file conversion to stderr
      --to <TO>                  Write this format instead of Markdown (any input is converted through Markdown)
      --ocr-lang <OCR_LANG>      Tesseract language for OCR, e.g. "jpn" or "eng+jpn" [default: eng]
  -q, --query <QUERY>            Run an mq query over the converted Markdown and print its result
      --pages <PAGES>            Convert only these PDF pages, slides, sheets or EPUB/MOBI chapters, e.g. "3", "2-5", "7-" or "1,4-6"
      --front-matter             Start the Markdown with YAML front matter built from the input's metadata
      --formulas                 List spreadsheet formulas (Excel, ODS) after each sheet, besides the values
      --extract-images <DIR>     Extract embedded images (PDF, DOCX, PPTX, ODT, ODP, IPYNB, EPUB, MOBI) into DIR and link them
      --max-tokens <N>           Emit at most ~N tokens, cut at block boundaries (single input)
      --cursor <OFFSET>          Resume from the cursor printed by a previous --max-tokens run [default: 0]
      --max-input-size <SIZE>    Refuse a larger input file or stdin, e.g. "500M" or "4GiB"; 0 for unlimited [default: 1GiB]
  -h, --help                     Print help
  -V, --version                  Print version
```

## Batch progress

With multiple inputs and stderr connected to a terminal, mq-conv shows the
number of finished conversions, the total and the file name. Conversions can
finish in any order; stdout still follows the order of the input files.
The counter tracks conversions, not writes to the output directory.

Use `--quiet` to hide progress. Errors, including the `--keep-going` summary,
are still reported. Use `--verbose` instead to see the outcome of each file
conversion, even with a single file. Redirecting stderr disables the progress
counter, but not explicitly requested verbose logs.

```bash
mq-conv --verbose first.org second.org > combined.md 2> conversion.log
```

## Input size limit

Inputs are read into memory, so each file, and stdin, is limited to 1 GiB by
default. With several files the limit applies to each one, not to their total.

```bash
mq-conv recording.mp4 --max-input-size 4GiB
mq-conv dump.sqlite --max-input-size 0        # unlimited
```

`SIZE` is a whole number of bytes with an optional `K`, `M` or `G` suffix
(`KB` and `KiB` mean the same); all units are powers of 1024.
