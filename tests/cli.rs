//! End-to-end checks of the `mq-conv` binary.

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mq-conv-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mq-conv"))
        .current_dir(cwd)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn token_budget_rejects_binary_docx_output() {
    let dir = scratch("docx-budget");
    std::fs::write(dir.join("report.md"), "# Title\n\nSome text.\n").unwrap();

    // Without a budget the DOCX bytes are written verbatim.
    let ok = run(&dir, &["report.md", "--to", "docx"]);
    assert!(ok.status.success());
    assert!(
        ok.stdout.starts_with(b"PK"),
        "not a zip: {:?}",
        &ok.stdout[..8]
    );

    // With one, the CLI refuses instead of emitting lossy UTF-8.
    let budgeted = run(&dir, &["report.md", "--to", "docx", "--max-tokens", "4000"]);
    assert!(!budgeted.status.success());
    let stderr = String::from_utf8_lossy(&budgeted.stderr);
    assert!(stderr.contains("binary"), "{stderr}");

    let cursor = run(&dir, &["report.md", "--to", "docx", "--cursor", "1"]);
    assert!(!cursor.status.success());
    std::fs::remove_dir_all(&dir).unwrap();
}

fn docx_with_image() -> Vec<u8> {
    let document = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
  xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>
<w:p><w:r><w:t>Hello</w:t></w:r></w:p>
<w:p><w:r><w:drawing><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:blipFill><a:blip r:embed="rId5"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></w:drawing></w:r></w:p>
</w:body></w:document>"#;
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId5" Type="image" Target="media/image1.png"/></Relationships>"#;

    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in [
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", rels.as_bytes()),
        ("word/media/image1.png", b"PNGDATA"),
    ] {
        zip.start_file(name, opts).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn output_dir_markdown_links_images_relative_to_itself() {
    let dir = scratch("image-links");
    std::fs::write(dir.join("report.docx"), docx_with_image()).unwrap();

    let out = run(
        &dir,
        &[
            "report.docx",
            "--output-dir",
            "out",
            "--extract-images",
            "img",
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Images are saved next to `out`, so the Markdown in `out` must climb up.
    let md = std::fs::read_to_string(dir.join("out/report.md")).unwrap();
    assert!(md.contains("![image](../img/image1.png)"), "{md}");
    assert_eq!(
        std::fs::read(dir.join("img/image1.png")).unwrap(),
        b"PNGDATA"
    );
    assert!(dir.join("out").join("../img/image1.png").exists());

    // Printed to stdout the links stay relative to the working directory.
    let stdout = run(&dir, &["report.docx", "--extract-images", "img"]);
    let md = String::from_utf8_lossy(&stdout.stdout);
    assert!(md.contains("![image](img/image1.png)"), "{md}");
    std::fs::remove_dir_all(&dir).unwrap();
}

const ORG: &str = "* Guide\nIntro text.\n** Usage\nRun it.\n** Install\nCargo.\n";

fn org_dir(name: &str) -> PathBuf {
    let dir = scratch(name);
    std::fs::write(dir.join("guide.org"), ORG).unwrap();
    dir
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn query_prints_only_the_matching_nodes() {
    let dir = org_dir("query");
    let all = run(&dir, &["guide.org"]);
    assert!(stdout(&all).contains("Intro text."));

    let out = run(&dir, &["guide.org", "-q", ".h2"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "## Usage\n\n## Install\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn query_functions_know_the_input() {
    let dir = org_dir("query-fns");
    // The query runs once per top-level node, so the line repeats.
    let out = run(&dir, &["guide.org", "-q", r#"format() + " " + filename()"#]);
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(!text.is_empty());
    assert!(text.lines().all(|l| l == "org guide.org"), "{text}");

    let out = run(&dir, &["guide.org", "-q", ".h2 | select(tokens(.) > 100)"]);
    assert_eq!(stdout(&out), "");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn query_runs_per_file_and_before_the_token_budget() {
    let dir = org_dir("query-multi");
    std::fs::write(dir.join("other.org"), "* Other\n").unwrap();
    let out = run(&dir, &["guide.org", "other.org", "-q", ".h1"]);
    assert_eq!(stdout(&out), "# Guide\n\n---\n\n# Other\n");

    let out = run(&dir, &["guide.org", "-q", ".h2", "--max-tokens", "3"]);
    let text = stdout(&out);
    assert!(text.starts_with("## Usage"), "{text}");
    assert!(text.contains("next-cursor="), "{text}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn query_errors_are_reported() {
    let dir = org_dir("query-err");
    let bad = run(&dir, &["guide.org", "-q", "select("]);
    assert!(!bad.status.success());

    std::fs::write(dir.join("notes.md"), "# Notes\n").unwrap();
    let with_to = run(&dir, &["notes.md", "--to", "html", "-q", ".h1"]);
    assert!(stderr(&with_to).contains("--to"), "{}", stderr(&with_to));
    let md_input = run(&dir, &["notes.md", "-q", ".h1"]);
    assert!(!md_input.status.success());
    assert!(
        stderr(&md_input).contains("Markdown output"),
        "{}",
        stderr(&md_input)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn to_writes_any_input_in_another_format() {
    let dir = org_dir("to");
    let out = run(&dir, &["guide.org", "--to", "html"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("<h1>Guide</h1>"), "{}", stdout(&out));

    std::fs::write(dir.join("notes.md"), "# Notes\n").unwrap();
    let md = run(&dir, &["notes.md", "--to", "html"]);
    assert!(stdout(&md).contains("<h1>Notes</h1>"), "{}", stdout(&md));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn pages_is_rejected_for_non_pdf_input() {
    let dir = org_dir("pages");
    let out = run(&dir, &["guide.org", "--pages", "1"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("PDF"), "{}", stderr(&out));

    let bad = run(&dir, &["guide.org", "--pages", "3-1"]);
    assert!(!bad.status.success());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn pages_selects_pdf_pages_through_the_cli() {
    let dir = scratch("pdf-pages");
    let pdf = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/pdf/sample_ja.pdf"
    ))
    .unwrap();
    std::fs::write(dir.join("a.pdf"), pdf).unwrap();

    let first = run(&dir, &["a.pdf", "--pages", "1"]);
    assert!(first.status.success(), "{}", stderr(&first));
    assert!(stdout(&first).contains("<!-- page 1 -->"));

    let none = run(&dir, &["a.pdf", "--pages", "50"]);
    assert!(!none.status.success());
    assert!(
        stderr(&none).contains("no page matches"),
        "{}",
        stderr(&none)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn oversized_input_is_rejected() {
    let dir = scratch("input-size");
    std::fs::write(dir.join("a.org"), "* Title\n").unwrap();

    let out = run(&dir, &["a.org", "--max-input-size", "4"]);
    assert!(!out.status.success());
    // The report is wrapped to the terminal width, also after hyphens.
    let err: String = stderr(&out)
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '│')
        .collect();
    assert!(err.contains("8bytes"), "{err}");
    assert!(err.contains("--max-input-size"), "{err}");

    for limit in ["8", "0"] {
        let out = run(&dir, &["a.org", "--max-input-size", limit]);
        assert!(out.status.success(), "{limit}: {}", stderr(&out));
    }

    let out = Command::new(env!("CARGO_BIN_EXE_mq-conv"))
        .args(["--format", "org", "--max-input-size", "4"])
        .stdin(std::fs::File::open(dir.join("a.org")).unwrap())
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("stdin"), "{}", stderr(&out));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn front_matter_carries_metadata_into_every_output() {
    let dir = scratch("front-matter");
    let rtf = r#"{\rtf1\ansi{\info{\title Say "hi": now}{\author Jane}{\creatim\yr2026\mo1\dy5\hr9\min30}}First paragraph.\par Second paragraph.\par}"#;
    std::fs::write(dir.join("a.rtf"), rtf).unwrap();
    let front = "---\ntitle: \"Say \\\"hi\\\": now\"\nauthor: \"Jane\"\ncreated: \"2026-01-05T09:30:00\"\nsource: \"a.rtf\"\nformat: \"rtf\"\n---\n\n";
    let stdout = |args: &[&str]| {
        let out = run(&dir, args);
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };

    let plain = stdout(&["a.rtf"]);
    let full = stdout(&["a.rtf", "--front-matter"]);
    assert_eq!(full, format!("{front}{plain}"));
    assert_eq!(
        stdout(&["a.rtf", "a.rtf", "--front-matter"]),
        format!("{full}\n{full}")
    );

    stdout(&["a.rtf", "--front-matter", "--output-dir", "out"]);
    assert_eq!(std::fs::read_to_string(dir.join("out/a.md")).unwrap(), full);

    // Every chunk has it.
    let chunk = stdout(&["a.rtf", "--front-matter", "--cursor", "18"]);
    assert!(chunk.starts_with(front), "{chunk}");

    let other = run(&dir, &["a.rtf", "--front-matter", "--to", "html"]);
    assert!(!other.status.success());
    std::fs::write(dir.join("b.md"), "# B\n").unwrap();
    assert!(!run(&dir, &["b.md", "--front-matter"]).status.success());
    std::fs::remove_dir_all(&dir).unwrap();
}

fn blocks_of(dir: &Path, args: &[&str]) -> serde_json::Value {
    let out = run(dir, args);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn zip_of(entries: &[(&str, String)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for (name, data) in entries {
        zip.start_file(*name, opts).unwrap();
        zip.write_all(data.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn blocks_of_markdown_are_typed_and_have_no_page() {
    let dir = scratch("blocks-markdown");
    let markdown = "# Title\n\nSome *styled* text\nover two lines.\n\n- a\n  - b\n\n\
                    | h | i |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn x() {}\n```\n";
    std::fs::write(dir.join("in.md"), markdown).unwrap();

    let json = blocks_of(&dir, &["in.md", "--to", "blocks"]);
    assert_eq!(json["schema_version"], 1);
    assert_eq!(json["source"]["format"], "markdown");
    assert!(json["page_unit"].is_null());
    assert_eq!(
        json["blocks"],
        serde_json::json!([
            { "type": "heading", "text": "Title", "level": 1 },
            { "type": "paragraph", "text": "Some styled text\nover two lines." },
            { "type": "list", "text": "a\nb", "ordered": false,
              "items": [{ "depth": 0, "text": "a" }, { "depth": 1, "text": "b" }] },
            { "type": "table", "text": "h | i\n1 | 2", "rows": [["h", "i"], ["1", "2"]] },
            { "type": "code", "text": "fn x() {}", "lang": "rust" },
        ])
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn blocks_keep_slide_numbers_of_the_deck() {
    let dir = scratch("blocks-pptx");
    let slide = |text: &str| {
        format!(
            r#"<p:sld xmlns:p="p" xmlns:a="a"><p:cSld><p:spTree><p:sp><p:txBody>
<a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#
        )
    };
    let deck = zip_of(&[
        ("ppt/slides/slide1.xml", slide("one")),
        ("ppt/slides/slide2.xml", slide("two")),
        ("ppt/slides/slide3.xml", slide("three")),
    ]);
    std::fs::write(dir.join("deck.pptx"), deck).unwrap();

    let json = blocks_of(&dir, &["deck.pptx", "--to", "blocks", "--pages", "2-"]);
    assert_eq!(json["page_unit"], "slide");
    assert_eq!(
        json["pages"],
        serde_json::json!([{ "number": 2 }, { "number": 3 }])
    );
    let blocks = json["blocks"].as_array().unwrap();
    // The rule that separates slides in Markdown is not a block.
    assert!(blocks.iter().all(|b| b["type"] != "rule"), "{json}");
    let pages: Vec<_> = blocks
        .iter()
        .map(|b| (b["text"].as_str().unwrap(), b["page"].as_u64().unwrap()))
        .collect();
    assert_eq!(
        pages,
        [("Slide 2", 2), ("two", 2), ("Slide 3", 3), ("three", 3)]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn blocks_of_a_pdf_are_placed_on_their_page() {
    let dir = scratch("blocks-pdf");
    let pdf = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pdf/sample_ja.pdf");

    let json = blocks_of(&dir, &[pdf.to_str().unwrap(), "--to", "blocks"]);
    assert_eq!(json["page_unit"], "page");
    assert_eq!(
        json["pages"],
        serde_json::json!([{ "number": 1, "width": 400.0, "height": 300.0 }])
    );
    let body = json["blocks"].as_array().unwrap().last().unwrap();
    assert_eq!(body["page"], 1);
    let bbox: Vec<f64> = body["bbox"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert!(bbox[0] < bbox[2] && bbox[1] < bbox[3], "{bbox:?}");
    // The title and metadata come from the file, not from a page.
    assert!(json["blocks"][0].get("page").is_none(), "{json}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn blocks_reject_a_token_budget() {
    let dir = scratch("blocks-budget");
    std::fs::write(dir.join("in.md"), "# T\n").unwrap();
    let out = run(&dir, &["in.md", "--to", "blocks", "--max-tokens", "10"]);
    assert!(!out.status.success());
    std::fs::remove_dir_all(&dir).unwrap();
}
