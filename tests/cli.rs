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

#[test]
fn cursor_rejects_output_dir() {
    let dir = scratch("cursor-output-dir");
    std::fs::write(dir.join("guide.org"), "* Title\nSome text.\n").unwrap();

    let out = run(&dir, &["guide.org", "--cursor", "1", "--output-dir", "out"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("--cursor"), "{stderr}");
    assert!(!dir.join("out").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn image_links_with_spaces_are_quoted_once() {
    let dir = scratch("image-spaces");
    std::fs::write(dir.join("report.docx"), docx_with_image()).unwrap();

    let out = run(&dir, &["report.docx", "--extract-images", "report images"]);
    let markdown = String::from_utf8_lossy(&out.stdout);
    assert!(
        markdown.contains("](<report images/image1.png>)"),
        "{markdown}"
    );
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
fn quiet_and_verbose_conflict_but_quiet_is_not_query() {
    let dir = org_dir("verbosity-flags");
    for flags in [["--quiet", "--verbose"], ["--verbose", "--quiet"]] {
        let out = run(&dir, &[&["guide.org"][..], &flags].concat());
        assert!(!out.status.success());
        let err = stderr(&out);
        assert!(
            err.contains("--quiet") && err.contains("--verbose"),
            "{err}"
        );
        assert!(out.stdout.is_empty());
    }

    // The existing short form -q continues to take a query value.
    #[cfg(feature = "query")]
    {
        let queried = run(&dir, &["guide.org", "--quiet", "-q", ".h2"]);
        assert!(queried.status.success(), "{}", stderr(&queried));
        assert_eq!(stdout(&queried), "## Usage\n\n## Install\n");
        assert!(queried.stderr.is_empty());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn piped_stderr_has_no_progress_and_verbose_preserves_output() {
    let dir = scratch("verbosity-pipe");
    std::fs::write(dir.join("first.org"), "* First\n").unwrap();
    std::fs::write(dir.join("second.org"), "* Second\n").unwrap();

    // Command::output() captures stderr through a pipe, not a terminal.
    let files = ["first.org", "second.org"];
    let plain = run(&dir, &files);
    assert!(plain.status.success(), "{}", stderr(&plain));
    assert!(plain.stderr.is_empty(), "{}", stderr(&plain));
    assert!(stdout(&plain).contains("# First") && stdout(&plain).contains("# Second"));

    let quiet = run(&dir, &[&files[..], &["--quiet"]].concat());
    assert!(quiet.status.success(), "{}", stderr(&quiet));
    assert!(quiet.stderr.is_empty(), "{}", stderr(&quiet));
    assert_eq!(quiet.stdout, plain.stdout);

    let verbose = run(&dir, &[&files[..], &["--verbose"]].concat());
    assert!(verbose.status.success(), "{}", stderr(&verbose));
    assert_eq!(verbose.stdout, plain.stdout);
    // Workers may finish in either order. Require exactly one status per file.
    let statuses = |out: &Output| {
        let mut lines: Vec<_> = stderr(out).lines().map(str::to_owned).collect();
        lines.sort();
        lines
    };
    let expected = ["first.org converted", "second.org converted"];
    assert_eq!(statuses(&verbose), expected);

    // Output-directory conversions use the same reporting policy.
    let args = ["first.org", "second.org", "--output-dir", "out"];
    let plain = run(&dir, &args);
    assert!(plain.status.success(), "{}", stderr(&plain));
    assert!(plain.stderr.is_empty(), "{}", stderr(&plain));
    let first = std::fs::read(dir.join("out/first.md")).unwrap();
    let second = std::fs::read(dir.join("out/second.md")).unwrap();
    let verbose = run(&dir, &[&args[..], &["--verbose"]].concat());
    assert!(verbose.status.success(), "{}", stderr(&verbose));
    assert_eq!(verbose.stdout, plain.stdout);
    assert_eq!(std::fs::read(dir.join("out/first.md")).unwrap(), first);
    assert_eq!(std::fs::read(dir.join("out/second.md")).unwrap(), second);
    assert_eq!(statuses(&verbose), expected);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn quiet_preserves_failures_and_verbose_reports_failed_files() {
    let dir = scratch("verbosity-errors");
    std::fs::write(dir.join("first.org"), "* First\n").unwrap();
    let args = ["first.org", "missing.org", "--keep-going"];
    let plain = run(&dir, &args);
    assert!(!plain.status.success());
    assert!(stderr(&plain).contains("missing.org"));

    let quiet = run(&dir, &[&args[..], &["--quiet"]].concat());
    assert_eq!(quiet.status, plain.status);
    assert_eq!(quiet.stdout, plain.stdout);
    assert_eq!(quiet.stderr, plain.stderr);

    let verbose = run(&dir, &[&args[..], &["--verbose"]].concat());
    assert_eq!(verbose.status, plain.status);
    assert_eq!(verbose.stdout, plain.stdout);
    let err = stderr(&verbose);
    assert!(
        err.lines()
            .any(|line| line.contains("first.org") && line.contains("converted")),
        "{err}"
    );
    assert!(
        err.lines()
            .any(|line| line.contains("missing.org") && line.contains("failed")),
        "{err}"
    );
    assert!(!err.contains("[1/2]") && !err.contains("[2/2]"), "{err}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn keep_going_stdout_emits_only_successes_in_input_order() {
    let dir = scratch("keep-going-stdout");
    std::fs::write(dir.join("first.org"), "* First\n").unwrap();
    std::fs::write(dir.join("second.org"), "* Second\n").unwrap();
    std::fs::write(dir.join("bad.unknown"), "Unrecognized input\n").unwrap();

    // Compare bytes against a run containing only the successful inputs. This
    // also covers the different separator rules for front matter and blocks.
    for extra in [&[][..], &["--front-matter"][..], &["--to", "blocks"][..]] {
        let good = run(&dir, &[&["first.org", "second.org"][..], extra].concat());
        assert!(good.status.success(), "{}", stderr(&good));
        let mixed = run(
            &dir,
            &[
                &[
                    "missing-first.org",
                    "first.org",
                    "bad.unknown",
                    "second.org",
                    "missing-last.org",
                    "--keep-going",
                ][..],
                extra,
            ]
            .concat(),
        );
        assert!(!mixed.status.success());
        assert_eq!(mixed.stdout, good.stdout, "{}", stderr(&mixed));
        let err = stderr(&mixed);
        let first = err.find("missing-first.org").unwrap();
        let middle = err.find("bad.unknown").unwrap();
        let last = err.find("missing-last.org").unwrap();
        assert!(first < middle && middle < last, "{err}");
        assert!(err.contains("Could not detect file format"), "{err}");
        let read_error = std::fs::File::open(dir.join("missing-first.org"))
            .unwrap_err()
            .to_string();
        assert!(err.contains(&read_error), "{err}");

        let all_good = run(
            &dir,
            &[&["first.org", "second.org", "--keep-going"][..], extra].concat(),
        );
        assert!(all_good.status.success(), "{}", stderr(&all_good));
        assert_eq!(all_good.stdout, good.stdout);
        assert!(all_good.stderr.is_empty());
    }

    let all_bad = run(&dir, &["missing-first.org", "bad.unknown", "--keep-going"]);
    assert!(!all_bad.status.success());
    assert!(all_bad.stdout.is_empty());
    assert!(stderr(&all_bad).contains("missing-first.org"));
    assert!(stderr(&all_bad).contains("bad.unknown"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn keep_going_output_dir_continues_after_conversion_and_write_errors() {
    let dir = scratch("keep-going-output-dir");
    for (name, title) in [
        ("first.org", "First"),
        ("blocked.org", "Blocked"),
        ("last.org", "Last"),
    ] {
        std::fs::write(dir.join(name), format!("* {title}\n")).unwrap();
    }
    std::fs::write(dir.join("bad.unknown"), "Unrecognized input\n").unwrap();
    // A directory at the output file's path is a deterministic write error,
    // including when this test runs as root.
    std::fs::create_dir_all(dir.join("out/blocked.md")).unwrap();

    let out = run(
        &dir,
        &[
            "first.org",
            "bad.unknown",
            "blocked.org",
            "missing.org",
            "last.org",
            "--output-dir",
            "out",
            "--keep-going",
        ],
    );
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    let err = stderr(&out);
    let convert = err.find("bad.unknown").unwrap();
    let write = err.find("blocked.org").unwrap();
    let read = err.find("missing.org").unwrap();
    assert!(convert < write && write < read, "{err}");
    assert!(err.contains("Could not detect file format"), "{err}");
    assert!(err.contains("blocked.md"), "{err}");
    let write_error = std::fs::write(dir.join("out/blocked.md"), b"")
        .unwrap_err()
        .to_string();
    assert!(err.contains(&write_error), "{err}");
    for name in ["first", "last"] {
        let good = run(&dir, &[&format!("{name}.org")]);
        assert!(good.status.success(), "{}", stderr(&good));
        assert_eq!(
            std::fs::read(dir.join(format!("out/{name}.md"))).unwrap(),
            good.stdout
        );
    }
    assert!(!dir.join("out/bad.md").exists());
    assert!(!dir.join("out/missing.md").exists());
    assert!(dir.join("out/blocked.md").is_dir());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn default_still_fails_fast_and_keep_going_does_not_swallow_global_errors() {
    let dir = scratch("keep-going-controls");
    std::fs::write(dir.join("first.org"), "* First\n").unwrap();
    std::fs::write(dir.join("last.org"), "* Last\n").unwrap();
    let files = ["first.org", "missing.org", "last.org", "missing-last.org"];
    let out = run(&dir, &files);
    assert!(!out.status.success());
    assert!(stdout(&out).contains("# First"));
    assert!(!stdout(&out).contains("# Last"));
    assert!(stderr(&out).contains("missing.org"));
    assert!(!stderr(&out).contains("missing-last.org"));

    let out = run(&dir, &[&files[..], &["--output-dir", "out"]].concat());
    assert!(!out.status.success());
    assert!(dir.join("out/first.md").is_file());
    assert!(!dir.join("out/last.md").exists());
    assert!(!stderr(&out).contains("missing-last.org"));

    // A bad output directory or invalid global argument combination is not a
    // recoverable per-file failure.
    std::fs::write(dir.join("not-a-dir"), "file").unwrap();
    for args in [
        &["first.org", "last.org", "--output-dir", "not-a-dir"][..],
        &["first.org", "last.org", "--cursor", "1"][..],
    ] {
        let default = run(&dir, args);
        let kept = run(&dir, &[args, &["--keep-going"]].concat());
        assert!(!default.status.success());
        assert_eq!(kept.status, default.status);
        assert_eq!(kept.stdout, default.stdout);
        assert_eq!(kept.stderr, default.stderr);
    }

    let piped = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_mq-conv"))
            .current_dir(&dir)
            .args(extra)
            .stdin(std::fs::File::open(dir.join("first.org")).unwrap())
            .output()
            .unwrap()
    };
    for args in [
        &["--format", "org"][..],
        &["--format", "org", "--max-input-size", "1"][..],
    ] {
        let default = piped(args);
        let kept = piped(&[args, &["--keep-going"]].concat());
        assert_eq!(kept.status, default.status);
        assert_eq!(kept.stdout, default.stdout);
        assert_eq!(kept.stderr, default.stderr);
    }
    std::fs::remove_dir_all(&dir).unwrap();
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

#[test]
fn blocks_keep_the_paragraphs_of_nested_markdown_apart() {
    let dir = scratch("blocks-nested");
    let markdown = "> First *one*.\n>\n> Second.\n\nx[^1]\n\n[^1]: One.\n\n    Two.\n\n\
                    - p1\n\n  p2\n- q\n\n+ other\n\n> # H\n> t\n> - a\n> - b\n";
    std::fs::write(dir.join("in.md"), markdown).unwrap();

    let json = blocks_of(&dir, &["in.md", "--to", "blocks"]);
    let texts: Vec<_> = json["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        texts,
        [
            "First one.\nSecond.",
            "x",
            "One.\nTwo.",
            "p1\np2\nq",
            "other",
            "H\nt\na\nb"
        ]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn blocks_follow_the_slide_order_of_the_presentation() {
    let dir = scratch("blocks-reordered");
    let slide = |text: &str| {
        format!(
            r#"<p:sld xmlns:p="p" xmlns:a="a"><p:cSld><p:spTree><p:sp><p:txBody>
<a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#
        )
    };
    let presentation = r#"<p:presentation xmlns:p="p" xmlns:r="r"><p:sldIdLst>
<p:sldId id="258" r:id="rId3"/><p:sldId id="256" r:id="rId1"/></p:sldIdLst></p:presentation>"#;
    let rels = r#"<Relationships><Relationship Id="rId1" Target="slides/slide1.xml"/>
<Relationship Id="rId3" Target="/ppt/slides/slide3.xml"/></Relationships>"#;
    let deck = zip_of(&[
        ("ppt/presentation.xml", presentation.to_string()),
        ("ppt/_rels/presentation.xml.rels", rels.to_string()),
        ("ppt/slides/slide1.xml", slide("one")),
        ("ppt/slides/slide3.xml", slide("three")),
    ]);
    std::fs::write(dir.join("deck.pptx"), deck).unwrap();

    let json = blocks_of(&dir, &["deck.pptx", "--to", "blocks", "--pages", "1"]);
    assert_eq!(json["pages"], serde_json::json!([{ "number": 1 }]));
    assert_eq!(json["blocks"][1]["text"], "three", "{json}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Pages that each show one image and hold no text.
fn scanned_pdf(pages: usize) -> Vec<u8> {
    use lopdf::{Document, Object, Stream, dictionary};

    let mut doc = Document::with_version("1.5");
    let tree = doc.new_object_id();
    let image = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 16, "Height" => 16,
            "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
        },
        vec![0; 16 * 16],
    ));
    let content = doc.add_object(Stream::new(
        dictionary! {},
        b"q 200 0 0 200 0 0 cm /Im0 Do Q".to_vec(),
    ));
    let kids: Vec<Object> = (0..pages)
        .map(|_| {
            doc.add_object(dictionary! {
                "Type" => "Page", "Parent" => tree, "Contents" => content,
                "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
                "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => image } },
            })
            .into()
        })
        .collect();
    let count = kids.len() as i64;
    doc.objects.insert(
        tree,
        dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into(),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    doc.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    bytes
}

#[test]
fn blocks_of_a_scan_list_every_page_and_link_its_images() {
    let dir = scratch("blocks-scan");
    std::fs::write(dir.join("scan.pdf"), scanned_pdf(3)).unwrap();

    let json = blocks_of(&dir, &["scan.pdf", "--to", "blocks"]);
    assert_eq!(json["pages"].as_array().unwrap().len(), 3, "{json}");

    let args = ["scan.pdf", "--extract-images", "report images"];
    let json = blocks_of(&dir, &[&args[..], &["--to", "blocks"]].concat());
    let urls: Vec<_> = json["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|b| b["type"] == "image")
        .map(|b| b["url"].as_str().unwrap())
        .collect();
    assert_eq!(urls.len(), 3, "{json}");
    assert_eq!(urls[0], "report images/page1-img1.png");
    assert!(dir.join(urls[0]).is_file());
    std::fs::remove_dir_all(&dir).unwrap();
}
