use std::fs;
use std::io::{self, BufWriter, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use clap::{Parser, ValueEnum};
use miette::IntoDiagnostic;

use mq_conv::budget;
use mq_conv::converter::{ConvertOptions, Converter, PageRanges};
use mq_conv::detect::Format;
use mq_conv::formats::media::relative_path;
use mq_conv::input::{self, SizeLimit};
use mq_conv::parallel::par_map;

#[derive(Parser, Debug)]
#[command(name = "mq-conv")]
#[command(version, about = "Convert various file formats to Markdown")]
struct Args {
    /// Input file paths (reads from stdin if not provided)
    files: Vec<PathBuf>,

    /// Force a specific format instead of auto-detecting
    #[arg(short, long)]
    format: Option<FormatArg>,

    /// Output directory for individual output files (one per input file)
    #[arg(short, long)]
    output_dir: Option<PathBuf>,

    /// Keep converting other files after a failure and report failed files at the end
    #[arg(long)]
    keep_going: bool,

    /// Do not show batch progress (errors are still reported)
    #[arg(long, conflicts_with = "verbose")]
    quiet: bool,

    /// Report the conversion status of each input file on stderr
    #[arg(long)]
    verbose: bool,

    /// Write this format instead of Markdown (any input is converted through Markdown)
    #[arg(long)]
    to: Option<ToArg>,

    /// Run an mq query over the converted Markdown and print its result
    /// instead of the whole document. `tokens(x)`, `format()` and
    /// `filename()` are available besides the standard mq functions.
    #[cfg(feature = "query")]
    #[arg(short = 'q', long, value_name = "QUERY")]
    query: Option<String>,

    /// Convert only these pages (PDF pages, PowerPoint/ODP slides, Excel sheets,
    /// EPUB/MOBI chapters), e.g. "3", "2-5", "7-" or "1,4-6". Numbers in the output stay those of
    /// the source document.
    #[arg(long, value_name = "PAGES")]
    pages: Option<PageRanges>,

    /// Tesseract language for OCR, e.g. "jpn" or "eng+jpn" (requires the
    /// matching tesseract-ocr language pack to be installed)
    #[arg(long, default_value = "eng")]
    ocr_lang: String,

    /// List spreadsheet formulas (Excel, ODS) after each sheet, besides the
    /// values the cells show.
    #[arg(long)]
    formulas: bool,

    /// Start the Markdown with YAML front matter: the title, author, dates,
    /// page count and other metadata the input has, its file name and format.
    #[arg(long)]
    front_matter: bool,

    /// Stylesheet applied on top of the built-in one (with --to pdf)
    #[arg(long, value_name = "FILE")]
    css: Option<PathBuf>,

    /// Extract embedded images (PDF, DOCX, PPTX, ODT, ODP, IPYNB, EPUB, MOBI) into this directory and
    /// reference them from the Markdown. With several inputs each file gets
    /// its own sub-directory.
    #[arg(long, value_name = "DIR")]
    extract_images: Option<PathBuf>,

    /// Emit at most roughly this many tokens of Markdown (cut at block
    /// boundaries). A trailing comment gives the cursor for the next chunk.
    /// Single input only.
    #[arg(long, value_name = "N")]
    max_tokens: Option<usize>,

    /// Resume output from this cursor (byte offset printed by a previous
    /// --max-tokens run). Single input only.
    #[arg(long, value_name = "OFFSET", default_value_t = 0)]
    cursor: usize,

    /// Refuse an input file or stdin larger than this, e.g. "500M" or "4GiB"
    /// (units are powers of 1024; 0 for unlimited)
    #[arg(long, value_name = "SIZE", default_value = input::DEFAULT_MAX_INPUT_SIZE)]
    max_input_size: SizeLimit,
}

#[derive(ValueEnum, Clone, Debug)]
enum FormatArg {
    Excel,
    Pdf,
    Powerpoint,
    Word,
    Image,
    Ipynb,
    Eml,
    Rtf,
    Odt,
    Odp,
    Zip,
    Epub,
    Mobi,
    Audio,
    Sqlite,
    Tar,
    Video,
    Ocr,
    MarkdownDocx,
    Rst,
    Org,
    Mediawiki,
    Asciidoc,
}

#[derive(ValueEnum, Clone, Debug)]
enum ToArg {
    Html,
    Text,
    Latex,
    Rst,
    Asciidoc,
    Org,
    Epub,
    Json,
    /// Typed blocks with page numbers, as versioned JSON
    #[cfg(feature = "blocks")]
    Blocks,
    Docx,
    Pdf,
}

impl From<ToArg> for Format {
    fn from(arg: ToArg) -> Self {
        match arg {
            ToArg::Html => Format::MarkdownHtml,
            ToArg::Text => Format::MarkdownText,
            ToArg::Latex => Format::MarkdownLatex,
            ToArg::Rst => Format::MarkdownRst,
            ToArg::Asciidoc => Format::MarkdownAsciidoc,
            ToArg::Org => Format::MarkdownOrg,
            ToArg::Epub => Format::MarkdownEpub,
            ToArg::Json => Format::MarkdownJsonAst,
            #[cfg(feature = "blocks")]
            ToArg::Blocks => unreachable!("blocks are not written from Markdown"),
            ToArg::Docx => Format::MarkdownDocx,
            ToArg::Pdf => Format::MarkdownPdf,
        }
    }
}

impl From<FormatArg> for Format {
    fn from(arg: FormatArg) -> Self {
        match arg {
            FormatArg::Excel => Format::Excel,
            FormatArg::Pdf => Format::Pdf,
            FormatArg::Powerpoint => Format::PowerPoint,
            FormatArg::Word => Format::Word,
            FormatArg::Image => Format::Image,
            FormatArg::Ipynb => Format::Ipynb,
            FormatArg::Eml => Format::Eml,
            FormatArg::Rtf => Format::Rtf,
            FormatArg::Odt => Format::Odt,
            FormatArg::Odp => Format::Odp,
            FormatArg::Zip => Format::Zip,
            FormatArg::Epub => Format::Epub,
            FormatArg::Mobi => Format::Mobi,
            FormatArg::Audio => Format::Audio,
            FormatArg::Sqlite => Format::Sqlite,
            FormatArg::Tar => Format::Tar,
            FormatArg::Video => Format::Video,
            FormatArg::Ocr => Format::Ocr,
            FormatArg::MarkdownDocx => Format::MarkdownDocx,
            FormatArg::Rst => Format::Rst,
            FormatArg::Org => Format::Org,
            FormatArg::Mediawiki => Format::MediaWiki,
            FormatArg::Asciidoc => Format::Asciidoc,
        }
    }
}

#[cfg_attr(not(feature = "ocr"), allow(unused_variables))]
fn resolve_converter(
    format: Format,
    ocr_lang: &str,
) -> mq_conv::error::Result<Box<dyn mq_conv::converter::Converter>> {
    match format {
        #[cfg(feature = "ocr")]
        Format::Ocr => Ok(mq_conv::formats::get_ocr_converter(ocr_lang)),
        _ => mq_conv::formats::get_converter(format),
    }
}

/// Converted Markdown (or other target format) plus the output file extension.
struct Converted {
    /// Written before the output, and before every chunk of it.
    front_matter: String,
    bytes: Vec<u8>,
    extension: &'static str,
    /// False for binary targets (DOCX, EPUB), which must be written verbatim.
    is_text: bool,
}

fn convert_bytes(
    input: &[u8],
    filename: Option<&str>,
    args: &Args,
    image_dir: Option<PathBuf>,
    image_link_dir: Option<PathBuf>,
) -> miette::Result<Converted> {
    let detected = if let Some(f) = args.format.as_ref() {
        f.clone().into()
    } else {
        Format::detect(filename, input).ok_or_else(|| {
            miette::miette!("Could not detect file format. Use --format to specify.")
        })?
    };
    if args.pages.is_some()
        && !matches!(
            detected,
            Format::Pdf
                | Format::PowerPoint
                | Format::Odp
                | Format::Excel
                | Format::Epub
                | Format::Mobi
        )
    {
        return Err(miette::miette!(
            "--pages is only valid for PDF, PowerPoint, ODP, Excel, EPUB and MOBI input"
        ));
    }
    let css = args
        .css
        .as_ref()
        .map(|path| {
            fs::read_to_string(path).map_err(|e| miette::miette!("{}: {e}", path.display()))
        })
        .transpose()?;
    let options = ConvertOptions {
        css,
        image_dir,
        image_link_dir,
        ocr_lang: Some(args.ocr_lang.clone()),
        pages: args.pages.clone(),
        formulas: args.formulas,
    };
    let convert = |format: Format, input: &[u8]| -> miette::Result<(Vec<u8>, Box<dyn Converter>)> {
        let converter =
            resolve_converter(format, &args.ocr_lang).map_err(|e| miette::miette!("{e}"))?;
        let mut bytes = Vec::new();
        converter
            .convert_with(input, &mut bytes, &options)
            .map_err(|e| miette::miette!("{e}"))?;
        Ok((bytes, converter))
    };
    #[cfg(feature = "blocks")]
    if matches!(args.to, Some(ToArg::Blocks)) {
        // Markdown input has the format of the DOCX writer, which the blocks
        // do not need: the build may not even have it.
        let bytes = if detected == Format::MarkdownDocx {
            mq_conv::blocks::convert_markdown(filename, input)
        } else {
            let converter =
                resolve_converter(detected, &args.ocr_lang).map_err(|e| miette::miette!("{e}"))?;
            mq_conv::blocks::convert(converter.as_ref(), detected, filename, input, &options)
        };
        return Ok(Converted {
            front_matter: String::new(),
            bytes: bytes.map_err(|e| miette::miette!("{e}"))?,
            extension: "json",
            is_text: true,
        });
    }
    // With `--to`, any input is converted to Markdown first (Markdown input is
    // already that) and then written in the target format.
    let (mut bytes, converter) = match args.to.as_ref() {
        None => convert(detected, input)?,
        Some(to) if detected == Format::MarkdownDocx => convert(to.clone().into(), input)?,
        Some(to) => convert(to.clone().into(), &convert(detected, input)?.0)?,
    };
    #[cfg(feature = "query")]
    if let Some(query) = args.query.as_deref() {
        if converter.output_extension() != "md" {
            return Err(miette::miette!(
                "--query needs Markdown output, but this input is converted to .{}",
                converter.output_extension()
            ));
        }
        bytes = apply_query(query, bytes, detected, filename)?;
    }
    let mut front_matter = String::new();
    if args.front_matter {
        if converter.output_extension() != "md" {
            return Err(miette::miette!(
                "--front-matter needs Markdown output, but this input is converted to .{}",
                converter.output_extension()
            ));
        }
        let mut meta = resolve_converter(detected, &args.ocr_lang)
            .map_err(|e| miette::miette!("{e}"))?
            .metadata(input);
        meta.source = filename.map(str::to_string);
        meta.format = Some(detected.to_string());
        front_matter = format!("{}\n", meta.to_front_matter());
    }
    Ok(Converted {
        front_matter,
        bytes,
        extension: converter.output_extension(),
        is_text: converter.is_text_output(),
    })
}

/// Replace converted Markdown by the result of an mq query over it.
#[cfg(feature = "query")]
fn apply_query(
    query: &str,
    markdown: Vec<u8>,
    detected: Format,
    filename: Option<&str>,
) -> miette::Result<Vec<u8>> {
    let markdown = String::from_utf8(markdown).into_diagnostic()?;
    let ctx = mq_conv::query::QueryContext {
        format: Some(detected.to_string()),
        filename: filename.map(str::to_string),
    };
    Ok(mq_conv::query::run(query, &markdown, &ctx)?.into_bytes())
}

/// Apply `--cursor` / `--max-tokens` to a finished conversion.
fn write_budgeted(
    converted: &Converted,
    args: &Args,
    writer: &mut dyn Write,
) -> miette::Result<()> {
    writer
        .write_all(converted.front_matter.as_bytes())
        .into_diagnostic()?;
    if args.max_tokens.is_none() && args.cursor == 0 {
        writer.write_all(&converted.bytes).into_diagnostic()?;
        return Ok(());
    }
    if !converted.is_text {
        return Err(miette::miette!(
            "--max-tokens and --cursor only apply to text output; .{} output is binary",
            converted.extension
        ));
    }
    let text = String::from_utf8_lossy(&converted.bytes);
    // The front matter counts against the budget; the cursor is an offset into
    // the Markdown alone, so it does not depend on --front-matter.
    let reserved = if converted.front_matter.is_empty() {
        0
    } else {
        budget::estimate_tokens(&converted.front_matter)
    };
    let max_tokens = args.max_tokens.map(|max| max.saturating_sub(reserved));
    let chunk =
        budget::take_chunk(&text, args.cursor, max_tokens).map_err(|e| miette::miette!("{e}"))?;
    writer.write_all(chunk.text.as_bytes()).into_diagnostic()?;
    if let Some(next) = chunk.next_cursor {
        if !chunk.text.ends_with('\n') {
            writeln!(writer).into_diagnostic()?;
        }
        writeln!(
            writer,
            "\n<!-- mq-conv: next-cursor={next} chunk-tokens={} total-tokens={} -->",
            chunk.tokens, chunk.total_tokens
        )
        .into_diagnostic()?;
    }
    Ok(())
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "output".to_string())
}

/// Where extracted images for `path` go: the given directory, or a
/// per-file sub-directory when several inputs share it.
fn image_dir_for(args: &Args, path: &Path) -> Option<PathBuf> {
    let base = args.extract_images.as_ref()?;
    Some(if args.files.len() > 1 {
        base.join(file_stem(path))
    } else {
        base.clone()
    })
}

/// Directory prefix for image links in Markdown that is saved to
/// `--output-dir`: links must resolve from the output file, not the cwd.
fn image_link_dir_for(args: &Args, image_dir: &Path) -> Option<PathBuf> {
    let output_dir = args.output_dir.as_ref()?;
    Some(relative_path(output_dir, image_dir))
}

fn convert_file(path: &Path, args: &Args) -> miette::Result<Converted> {
    let input = input::read_file_limited(path, args.max_input_size)
        .map_err(|e| miette::miette!("{}: {e}", path.display()))?;
    let filename = path.file_name().map(|n| n.to_string_lossy().into_owned());
    let image_dir = image_dir_for(args, path);
    let image_link_dir = image_dir
        .as_deref()
        .and_then(|dir| image_link_dir_for(args, dir));
    convert_bytes(&input, filename.as_deref(), args, image_dir, image_link_dir)
        .map_err(|e| miette::miette!("{}: {e}", path.display()))
}

/// Preserve the default fail-fast behavior unless the caller requests a batch
/// of all file-level errors, in input order.
fn converted_or_failure(
    path: &Path,
    result: Option<miette::Result<Converted>>,
    keep_going: bool,
    failures: &mut Vec<miette::Report>,
) -> miette::Result<Option<Converted>> {
    match result.unwrap_or_else(|| Err(miette::miette!("{}: conversion panicked", path.display())))
    {
        Ok(converted) => Ok(Some(converted)),
        Err(error) if keep_going => {
            failures.push(error);
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn main() -> miette::Result<()> {
    let args = Args::parse();

    if (args.max_tokens.is_some() || args.cursor > 0) && args.files.len() > 1 {
        return Err(miette::miette!(
            "--max-tokens and --cursor work on a single input; got {} files",
            args.files.len()
        ));
    }
    if args.front_matter && args.to.is_some() {
        return Err(miette::miette!(
            "--front-matter is part of Markdown output and cannot be combined with --to"
        ));
    }
    #[cfg(feature = "blocks")]
    if matches!(args.to, Some(ToArg::Blocks)) && (args.max_tokens.is_some() || args.cursor > 0) {
        return Err(miette::miette!(
            "--max-tokens and --cursor would cut the JSON of --to blocks apart"
        ));
    }
    if args.css.is_some() && !matches!(args.to, Some(ToArg::Pdf)) {
        return Err(miette::miette!("--css is only valid with --to pdf"));
    }
    #[cfg(feature = "query")]
    if args.query.is_some() && args.to.is_some() {
        return Err(miette::miette!(
            "--query works on Markdown output and cannot be combined with --to"
        ));
    }
    if args.cursor > 0 && args.output_dir.is_some() {
        return Err(miette::miette!(
            "--cursor cannot be combined with --output-dir"
        ));
    }
    if args.max_tokens.is_some() && args.output_dir.is_some() {
        return Err(miette::miette!(
            "--max-tokens cannot be combined with --output-dir"
        ));
    }

    if args.files.is_empty() {
        // stdin mode
        if io::stdin().is_terminal() {
            return Err(miette::miette!(
                "No input file specified and stdin is a terminal.\nUsage: mq-conv <FILE>... or pipe data to stdin with --format"
            ));
        }
        let buf = input::read_limited(io::stdin().lock(), args.max_input_size)
            .map_err(|e| miette::miette!("stdin: {e}"))?;

        let converted = convert_bytes(&buf, None, &args, args.extract_images.clone(), None)?;
        let stdout = io::stdout();
        let mut writer = BufWriter::new(stdout.lock());
        write_budgeted(&converted, &args, &mut writer)?;
        writer.flush().into_diagnostic()?;
        return Ok(());
    }

    // Files are converted in parallel; results are emitted in input order.
    let total = args.files.len();
    let show_progress = total > 1 && !args.quiet && io::stderr().is_terminal();
    let completed = Mutex::new(0usize);
    let report = |path: &Path, success: bool| {
        if (show_progress || args.verbose)
            && let Ok(mut done) = completed.lock()
        {
            // Count and report under the same lock so parallel completions
            // cannot produce decreasing counters. Escape control characters
            // in file names and keep diagnostic I/O separate from conversion.
            *done += 1;
            let filename = path.to_string_lossy();
            let name = filename.escape_debug();
            let status = if success { "converted" } else { "failed" };
            let mut stderr = io::stderr().lock();
            let _ = match (show_progress, args.verbose) {
                (true, true) => writeln!(stderr, "[{done}/{total}] {name} {status}"),
                (true, false) => writeln!(stderr, "[{done}/{total}] {name}"),
                _ => writeln!(stderr, "{name} {status}"),
            };
        }
    };
    let results: Vec<Option<miette::Result<Converted>>> = par_map(&args.files, |path| {
        let result = convert_file(path, &args);
        report(path, result.is_ok());
        result
    });
    // par_map catches panics before the worker can report its completion.
    if show_progress || args.verbose {
        for (path, result) in args.files.iter().zip(&results) {
            if result.is_none() {
                report(path, false);
            }
        }
    }
    let mut failures = Vec::new();

    if let Some(ref output_dir) = args.output_dir {
        fs::create_dir_all(output_dir).into_diagnostic()?;
        for (path, result) in args.files.iter().zip(results) {
            let Some(converted) =
                converted_or_failure(path, result, args.keep_going, &mut failures)?
            else {
                continue;
            };
            let out_path = output_dir.join(format!("{}.{}", file_stem(path), converted.extension));
            let bytes = [converted.front_matter.as_bytes(), &converted.bytes].concat();
            if let Err(error) = fs::write(&out_path, bytes) {
                if !args.keep_going {
                    return Err(error).into_diagnostic();
                }
                failures.push(miette::miette!(
                    "{}: could not write {}: {error}",
                    path.display(),
                    out_path.display()
                ));
            }
        }
    } else {
        let stdout = io::stdout();
        let mut writer = BufWriter::new(stdout.lock());
        let mut wrote_file = false;
        for (i, (path, result)) in args.files.iter().zip(results).enumerate() {
            // Front matter already opens each document with `---`.
            // JSON documents in a row are a stream that needs no separator.
            #[cfg(feature = "blocks")]
            let separated = !matches!(args.to, Some(ToArg::Blocks));
            #[cfg(not(feature = "blocks"))]
            let separated = true;
            // In keep-going mode, separate only files that will be emitted.
            // Keep the original fail-fast output behavior otherwise.
            let needs_separator = if args.keep_going {
                wrote_file && matches!(&result, Some(Ok(_)))
            } else {
                i > 0
            };
            if needs_separator && separated {
                let separator = if args.front_matter { "" } else { "\n---\n" };
                writeln!(writer, "{separator}").into_diagnostic()?;
            }
            let Some(converted) =
                converted_or_failure(path, result, args.keep_going, &mut failures)?
            else {
                continue;
            };
            write_budgeted(&converted, &args, &mut writer)?;
            wrote_file = true;
        }
        writer.flush().into_diagnostic()?;
    }

    if !failures.is_empty() {
        eprintln!("Failed files:");
        for failure in &failures {
            eprintln!("  {failure}");
        }
        return Err(miette::miette!("{} input file(s) failed", failures.len()));
    }

    Ok(())
}
