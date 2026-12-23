//! Metadata of the ZIP-based formats: OOXML `docProps`, ODF `meta.xml` and
//! the EPUB package document.

use std::io::{Cursor, Read};

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::formats::xmlutil::entity_text;
use crate::metadata::Metadata;

/// The most of one metadata entry that is read.
const MAX_SIZE: u64 = 4 * 1024 * 1024;

type Archive<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

fn read(archive: &mut Archive, name: &str) -> Option<String> {
    let mut content = String::new();
    archive
        .by_name(name)
        .ok()?
        .take(MAX_SIZE)
        .read_to_string(&mut content)
        .ok()?;
    Some(content)
}

/// The text of every element that has some, by local name, in document order.
fn elements(xml: &str) -> Vec<(String, String)> {
    let local = |name: &str| name.rsplit(':').next().unwrap_or(name).to_string();
    let mut reader = Reader::from_str(xml);
    let mut open: Vec<(String, String)> = Vec::new();
    let mut found = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => open.push((local(e.name().as_ref()), String::new())),
            // ODF keeps its statistics in attributes.
            Ok(Event::Empty(e)) => {
                for attr in e.attributes().flatten() {
                    if local(attr.key.as_ref()) == "page-count" {
                        found.push(("page-count".to_string(), attr.value.to_string()));
                    }
                }
            }
            Ok(Event::Text(e)) => {
                if let Some((_, text)) = open.last_mut() {
                    text.push_str(&e);
                }
            }
            Ok(Event::CData(e)) => {
                if let Some((_, text)) = open.last_mut() {
                    text.push_str(&e);
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if let Some((_, text)) = open.last_mut() {
                    text.push_str(&entity_text(&e).unwrap_or_default());
                }
            }
            Ok(Event::End(_)) => {
                if let Some((name, text)) = open.pop()
                    && !text.trim().is_empty()
                {
                    found.push((name, text.trim().to_string()));
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    found
}

/// All values of `name`, comma separated.
fn all(fields: &[(String, String)], name: &str) -> Option<String> {
    let values: Vec<&str> = fields
        .iter()
        .filter(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
        .collect();
    (!values.is_empty()).then(|| values.join(", "))
}

/// The Dublin Core elements every one of these formats uses.
fn dublin_core(fields: &[(String, String)]) -> Metadata {
    Metadata {
        title: all(fields, "title"),
        author: all(fields, "creator"),
        subject: all(fields, "subject"),
        description: all(fields, "description"),
        language: all(fields, "language"),
        publisher: all(fields, "publisher"),
        ..Default::default()
    }
}

/// `docProps/core.xml` and `app.xml` of a Word, PowerPoint or Excel file.
#[cfg(any(feature = "word", feature = "powerpoint", feature = "excel"))]
pub fn ooxml(input: &[u8]) -> Metadata {
    let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(input)) else {
        return Metadata::default();
    };
    let core = read(&mut archive, "docProps/core.xml").map_or_else(Vec::new, |x| elements(&x));
    let app = read(&mut archive, "docProps/app.xml").map_or_else(Vec::new, |x| elements(&x));
    Metadata {
        keywords: all(&core, "keywords"),
        created: all(&core, "created"),
        modified: all(&core, "modified"),
        pages: all(&app, "Pages")
            .or_else(|| all(&app, "Slides"))
            .and_then(|n| n.parse().ok()),
        ..dublin_core(&core)
    }
}

/// `meta.xml` of an OpenDocument file.
#[cfg(any(feature = "opendocument", feature = "excel"))]
pub fn opendocument(input: &[u8]) -> Metadata {
    let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(input)) else {
        return Metadata::default();
    };
    let fields = read(&mut archive, "meta.xml").map_or_else(Vec::new, |x| elements(&x));
    Metadata {
        // `dc:creator` and `dc:date` describe the last change.
        author: all(&fields, "initial-creator").or_else(|| all(&fields, "creator")),
        keywords: all(&fields, "keyword"),
        created: all(&fields, "creation-date"),
        modified: all(&fields, "date"),
        pages: all(&fields, "page-count").and_then(|n| n.parse().ok()),
        ..dublin_core(&fields)
    }
}

/// The package document (OPF) of an EPUB book.
#[cfg(feature = "epub")]
pub fn epub(input: &[u8]) -> Metadata {
    let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(input)) else {
        return Metadata::default();
    };
    let Some(path) = read(&mut archive, "META-INF/container.xml").and_then(|x| rootfile(&x)) else {
        return Metadata::default();
    };
    let fields = read(&mut archive, &path).map_or_else(Vec::new, |x| elements(&x));
    Metadata {
        // In a book, `dc:subject` holds its keywords.
        subject: None,
        keywords: all(&fields, "subject"),
        date: all(&fields, "date"),
        ..dublin_core(&fields)
    }
}

#[cfg(feature = "epub")]
fn rootfile(container: &str) -> Option<String> {
    let mut reader = Reader::from_str(container);
    loop {
        match reader.read_event() {
            Ok(Event::Empty(e) | Event::Start(e)) if e.name().as_ref() == "rootfile" => {
                return e
                    .attributes()
                    .flatten()
                    .find(|a| a.key.as_ref() == "full-path")
                    .map(|a| a.value.to_string());
            }
            Ok(Event::Eof) | Err(_) => return None,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn element_text_keeps_entities_and_cdata() {
        let xml = "<a><dc:title>Tom &amp; <![CDATA[<Jerry>]]></dc:title><b/></a>";
        assert_eq!(elements(xml), [("title".into(), "Tom & <Jerry>".into())]);
    }
}
