use std::io::{Cursor, Read, Write};

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::converter::{ConvertOptions, Converter};
use crate::document::destination;
use crate::document::{Block, Document};
use crate::error::{Error, Result};
use crate::formats::media::{MediaWriter, is_image_name, resolve_archive_path};
use crate::formats::zipguard;
use crate::metadata::Metadata;

pub struct EpubConverter;

impl Converter for EpubConverter {
    fn metadata(&self, input: &[u8]) -> Metadata {
        crate::formats::docprops::epub(input)
    }

    fn format_name(&self) -> &'static str {
        "epub"
    }

    fn convert(&self, input: &[u8], writer: &mut dyn Write) -> Result<()> {
        self.convert_with(input, writer, &ConvertOptions::default())
    }

    fn convert_with(
        &self,
        input: &[u8],
        writer: &mut dyn Write,
        options: &ConvertOptions,
    ) -> Result<()> {
        build_document(input, options)?.write_markdown(writer)
    }

    fn document(&self, input: &[u8], options: &ConvertOptions) -> Option<Result<Document>> {
        Some(build_document(input, options))
    }
}

fn build_document(input: &[u8], options: &ConvertOptions) -> Result<Document> {
    let mut media = MediaWriter::from_options(options);
    zipguard::check(input, "epub")?;
    let cursor = Cursor::new(input);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| Error::Conversion {
        format: "epub",
        message: e.to_string(),
    })?;

    // Find the OPF file path from container.xml
    let opf_path = find_opf_path(&mut archive)?;

    // Parse the OPF for metadata and spine order
    let opf_content = read_entry(&mut archive, &opf_path)?;
    let (metadata, spine_items) = parse_opf(&opf_content)?;

    // Resolve the base directory of the OPF file
    let opf_dir = if let Some(pos) = opf_path.rfind('/') {
        &opf_path[..=pos]
    } else {
        ""
    };

    // Chapters are the spine items that yield text, numbered in reading
    // order. Numbering comes from the text alone (never from image
    // extraction), so a chapter keeps its number under any option.
    let mut chapters: Vec<(String, String)> = Vec::new();
    for item_path in &spine_items {
        let full_path = if let Some(stripped) = item_path.strip_prefix('/') {
            stripped.to_string()
        } else {
            format!("{opf_dir}{item_path}")
        };
        if let Ok(html_content) = read_entry(&mut archive, &full_path) {
            let text = html_to_markdown(&html_content);
            if !text.trim().is_empty() {
                chapters.push((full_path, text));
            }
        }
    }
    options.check_pages("epub", "chapter", chapters.len())?;

    let mut doc = Document::new();
    doc.push(Block::heading(
        1,
        metadata.title.as_deref().unwrap_or("EPUB"),
    ));
    for (label, value) in [
        ("Author", &metadata.author),
        ("Language", &metadata.language),
        ("Publisher", &metadata.publisher),
        ("Date", &metadata.date),
    ] {
        if let Some(value) = value {
            doc.push(Block::field(label, value));
        }
    }
    if let Some(description) = &metadata.description {
        doc.push(Block::Quote(vec![Block::paragraph(description.as_str())]));
    }

    for (idx, (full_path, text)) in chapters.iter().enumerate() {
        // Unselected chapters are skipped before any image is extracted.
        if !options.is_selected(idx as u32 + 1) {
            continue;
        }
        let text = match media.as_mut() {
            Some(m) => {
                let chapter_dir = full_path.rsplit_once('/').map_or("", |(d, _)| d);
                extract_markdown_images(text, chapter_dir, &mut archive, m)
            }
            None => text.clone(),
        };
        doc.push(Block::Rule);
        doc.push(Block::Page(Some(crate::document::Page {
            number: idx as u32 + 1,
            name: None,
            size: None,
        })));
        doc.push(Block::Markdown(text));
    }

    Ok(doc)
}

/// Copy images referenced by `![alt](relative/path)` out of the archive and
/// point the links at the extracted files.
fn extract_markdown_images(
    markdown: &str,
    chapter_dir: &str,
    archive: &mut zip::ZipArchive<Cursor<&[u8]>>,
    media: &mut MediaWriter,
) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut rest = markdown;
    while let Some(start) = rest.find("![") {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let Some(close) = tail.find("](") else {
            out.push_str(tail);
            rest = "";
            break;
        };
        let after = &tail[close + 2..];
        let Some(end) = after.find(')') else {
            out.push_str(tail);
            rest = "";
            break;
        };
        let target = after[..end].trim();
        let target_path = target.split(['#', '?']).next().unwrap_or(target);
        let mut replaced = None;
        if is_image_name(target_path)
            && !target_path.contains("://")
            && !target_path.starts_with("data:")
        {
            let full = resolve_archive_path(chapter_dir, target_path);
            if let Ok(mut file) = archive.by_name(&full) {
                let mut data = Vec::new();
                if file.read_to_end(&mut data).is_ok() {
                    replaced = media.save(&full, &data).map(|path| destination(&path));
                }
            }
        }
        out.push_str(&tail[..close + 2]);
        out.push_str(replaced.as_deref().unwrap_or(target));
        out.push(')');
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

#[derive(Default)]
struct EpubMetadata {
    title: Option<String>,
    author: Option<String>,
    language: Option<String>,
    publisher: Option<String>,
    description: Option<String>,
    date: Option<String>,
}

fn find_opf_path(archive: &mut zip::ZipArchive<Cursor<&[u8]>>) -> Result<String> {
    let container = read_entry(archive, "META-INF/container.xml")?;
    let mut reader = Reader::from_str(&container);

    loop {
        match reader.read_event() {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) if e.name().as_ref() == "rootfile" => {
                for attr in e.attributes().flatten() {
                    if attr.key.as_ref() == "full-path" {
                        return Ok(attr.value.to_string());
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(Error::Conversion {
                    format: "epub",
                    message: format!("Failed to parse container.xml: {e}"),
                });
            }
            _ => {}
        }
    }

    Err(Error::Conversion {
        format: "epub",
        message: "Could not find rootfile in container.xml".into(),
    })
}

fn parse_opf(content: &str) -> Result<(EpubMetadata, Vec<String>)> {
    let mut metadata = EpubMetadata::default();
    let mut manifest: Vec<(String, String)> = Vec::new(); // (id, href)
    let mut spine_ids: Vec<String> = Vec::new();

    let mut reader = Reader::from_str(content);
    let mut current_tag = String::new();
    let mut in_metadata = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let local = local_name(e.name().as_ref());
                match local.as_str() {
                    "metadata" => in_metadata = true,
                    "title" | "creator" | "language" | "publisher" | "description" | "date"
                        if in_metadata =>
                    {
                        current_tag = local.clone();
                    }
                    "item" => {
                        let mut id = String::new();
                        let mut href = String::new();
                        for attr in e.attributes().flatten() {
                            match attr.key.as_ref() {
                                "id" => id = attr.value.to_string(),
                                "href" => href = attr.value.to_string(),
                                _ => {}
                            }
                        }
                        if !id.is_empty() && !href.is_empty() {
                            manifest.push((id, href));
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let local = local_name(e.name().as_ref());
                match local.as_str() {
                    "item" => {
                        let mut id = String::new();
                        let mut href = String::new();
                        for attr in e.attributes().flatten() {
                            match attr.key.as_ref() {
                                "id" => id = attr.value.to_string(),
                                "href" => href = attr.value.to_string(),
                                _ => {}
                            }
                        }
                        if !id.is_empty() && !href.is_empty() {
                            manifest.push((id, href));
                        }
                    }
                    "itemref" => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == "idref" {
                                spine_ids.push(attr.value.to_string());
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(e)) if !current_tag.is_empty() => {
                let text = e.to_string();
                match current_tag.as_str() {
                    "title" => metadata.title = Some(text),
                    "creator" => metadata.author = Some(text),
                    "language" => metadata.language = Some(text),
                    "publisher" => metadata.publisher = Some(text),
                    "description" => metadata.description = Some(text),
                    "date" => metadata.date = Some(text),
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let local = local_name(e.name().as_ref());
                if local == "metadata" {
                    in_metadata = false;
                }
                current_tag.clear();

                if local == "itemref" {
                    // Handle <itemref idref="..."></itemref> form
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(Error::Conversion {
                    format: "epub",
                    message: format!("Failed to parse OPF: {e}"),
                });
            }
            _ => {}
        }
    }

    // Resolve spine IDs to file paths
    let spine_items: Vec<String> = spine_ids
        .iter()
        .filter_map(|id| {
            manifest
                .iter()
                .find(|(mid, _)| mid == id)
                .map(|(_, href)| href.clone())
        })
        .collect();

    Ok((metadata, spine_items))
}

fn read_entry(archive: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<String> {
    let mut file = archive.by_name(name).map_err(|e| Error::Conversion {
        format: "epub",
        message: format!("Entry not found: {name}: {e}"),
    })?;
    let mut content = String::new();
    file.read_to_string(&mut content)?;
    Ok(content)
}

fn html_to_markdown(html: &str) -> String {
    mq_markdown::convert_html_to_markdown(
        html,
        mq_markdown::ConversionOptions {
            extract_scripts_as_code_blocks: true,
            generate_front_matter: false,
            use_title_as_h1: false,
            base_url: None,
        },
    )
    .unwrap_or_default()
}

fn local_name(name: &str) -> String {
    if let Some(pos) = name.rfind(':') {
        name[pos + 1..].to_string()
    } else {
        name.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_epub(chapter_title: &str, chapter_body: &str) -> Vec<u8> {
        let container = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"#;

        let opf = r#"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="2.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>My Book</dc:title>
    <dc:creator>Jane Doe</dc:creator>
  </metadata>
  <manifest>
    <item id="ch1" href="chapter1.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine>
    <itemref idref="ch1"/>
  </spine>
</package>"#;

        let chapter = format!(
            r#"<?xml version="1.0"?>
<html xmlns="http://www.w3.org/1999/xhtml">
<head><title>{chapter_title}</title></head>
<body>{chapter_body}</body>
</html>"#
        );

        let buf = Vec::new();
        let cursor = Cursor::new(buf);
        let mut zip = zip::ZipWriter::new(cursor);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);

        for (name, content) in [
            ("META-INF/container.xml", container.to_string()),
            ("OEBPS/content.opf", opf.to_string()),
            ("OEBPS/chapter1.xhtml", chapter),
        ] {
            zip.start_file(name, opts).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }

        zip.finish().unwrap().into_inner()
    }

    fn convert(epub_bytes: &[u8]) -> String {
        let mut out = Vec::new();
        EpubConverter.convert(epub_bytes, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn test_chapter_title_not_duplicated_with_body_heading() {
        let epub = make_epub("Chapter 1", "<h1>Chapter 1</h1><p>Once upon a time.</p>");
        let out = convert(&epub);
        assert_eq!(
            out.matches("Chapter 1").count(),
            1,
            "chapter <title> and body <h1> should not both render:\n{out}"
        );
    }

    #[test]
    fn test_book_metadata_rendered_once() {
        let epub = make_epub("Intro", "<p>Hello.</p>");
        let out = convert(&epub);
        assert!(out.starts_with("# My Book"));
        assert!(out.contains("**Author**: Jane Doe"));
    }

    /// A book whose spine holds one chapter per body, plus extra archive files.
    fn make_book(bodies: &[&str], extra: &[(&str, &[u8])]) -> Vec<u8> {
        let container = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;
        let items: String = (1..=bodies.len())
            .map(|i| format!(r#"<item id="ch{i}" href="chapter{i}.xhtml" media-type="application/xhtml+xml"/>"#))
            .collect();
        let refs: String = (1..=bodies.len())
            .map(|i| format!(r#"<itemref idref="ch{i}"/>"#))
            .collect();
        let opf = format!(
            r#"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="2.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>My Book</dc:title></metadata>
  <manifest>{items}</manifest>
  <spine>{refs}</spine>
</package>"#
        );

        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        let mut files: Vec<(String, Vec<u8>)> = vec![
            (
                "META-INF/container.xml".into(),
                container.as_bytes().to_vec(),
            ),
            ("OEBPS/content.opf".into(), opf.into_bytes()),
        ];
        for (i, body) in bodies.iter().enumerate() {
            let chapter = format!(
                r#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>t</title></head><body>{body}</body></html>"#
            );
            files.push((
                format!("OEBPS/chapter{}.xhtml", i + 1),
                chapter.into_bytes(),
            ));
        }
        files.extend(extra.iter().map(|(n, d)| (n.to_string(), d.to_vec())));
        for (name, data) in files {
            zip.start_file(name, opts).unwrap();
            zip.write_all(&data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn convert_with(book: &[u8], options: &ConvertOptions) -> Result<String> {
        let mut out = Vec::new();
        EpubConverter.convert_with(book, &mut out, options)?;
        Ok(String::from_utf8(out).unwrap())
    }

    fn pages(spec: &str) -> ConvertOptions {
        ConvertOptions {
            pages: Some(spec.parse().unwrap()),
            ..Default::default()
        }
    }

    #[test]
    fn pages_select_chapters_in_reading_order() {
        let book = make_book(
            &[
                "<p>Alpha text.</p>",
                "<p>Bravo text.</p>",
                "<p>Charlie text.</p>",
            ],
            &[],
        );
        let out = convert_with(&book, &pages("2")).unwrap();
        assert!(out.starts_with("# My Book"), "{out}");
        assert!(
            out.contains("Bravo") && !out.contains("Alpha") && !out.contains("Charlie"),
            "{out}"
        );
        // Only the separator after the book header: none before the first chapter.
        assert_eq!(out.matches("\n---\n").count(), 1, "{out}");

        let out = convert_with(&book, &pages("1,3")).unwrap();
        assert!(
            out.contains("Alpha") && out.contains("Charlie") && !out.contains("Bravo"),
            "{out}"
        );
        assert_eq!(out.matches("\n---\n").count(), 2, "{out}");
    }

    #[test]
    fn empty_chapters_are_not_numbered() {
        // A cover page without text is not a chapter in the output, so it
        // must not shift the numbers either.
        let book = make_book(
            &["<div></div>", "<p>First real.</p>", "<p>Second real.</p>"],
            &[],
        );
        let out = convert_with(&book, &pages("2")).unwrap();
        assert!(
            out.contains("Second real.") && !out.contains("First real."),
            "{out}"
        );
    }

    #[test]
    fn pages_outside_the_book_are_an_error() {
        let book = make_book(&["<p>Only.</p>"], &[]);
        let err = convert_with(&book, &pages("2-")).unwrap_err().to_string();
        assert!(err.contains("no chapter matches"), "{err}");

        // An empty book is fine when nothing was asked for.
        let empty = make_book(&[], &[]);
        assert!(convert_with(&empty, &ConvertOptions::default()).is_ok());
    }

    #[test]
    fn unselected_chapters_do_not_extract_images() {
        let book = make_book(
            &[
                r#"<p>One</p><img src="img/a.png" alt="a"/>"#,
                r#"<p>Two</p><img src="img/b.png" alt="b"/>"#,
            ],
            &[("OEBPS/img/a.png", b"AAA"), ("OEBPS/img/b.png", b"BBB")],
        );
        let dir = std::env::temp_dir().join(format!("mq-conv-epub-pages-{}", std::process::id()));
        let options = ConvertOptions {
            image_dir: Some(dir.clone()),
            ..pages("2")
        };
        let out = convert_with(&book, &options).unwrap();
        assert!(out.contains("b.png") && !out.contains("a.png"), "{out}");
        let files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(files, vec!["b.png"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
