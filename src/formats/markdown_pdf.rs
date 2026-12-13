use std::collections::BTreeMap;
use std::io::Write;

use mq_markdown::Markdown;
use printpdf::{GeneratePdfOptions, PdfDocument, PdfSaveOptions};

use crate::converter::{ConvertOptions, Converter};
use crate::error::{Error, Result};

// A Japanese face is named explicitly: without one the system fallback for
// kanji can be a Chinese font, which draws some characters in a different
// shape. Only fonts expected on the platform are listed, because every missing
// one is reported on stderr.
#[cfg(target_os = "macos")]
const FONT_FAMILY: &str = r#"Helvetica, "BIZ UDGothic", sans-serif"#;
#[cfg(not(target_os = "macos"))]
const FONT_FAMILY: &str = r#"Helvetica, "Noto Sans CJK JP", sans-serif"#;

const PAGE_STYLE: &str = r#"
body { font-size: 10pt; line-height: 1.6; color: #222; }
h1, h2, h3, h4, h5, h6 { font-weight: bold; color: #111; line-height: 1.35; }
h1 { font-size: 20pt; margin: 0 0 8px 0; padding-bottom: 6px; border-bottom: 2px solid #1f3a5f; }
h2 { font-size: 13.5pt; margin: 18px 0 8px 0; padding-bottom: 3px; border-bottom: 1px solid #1f3a5f; color: #1f3a5f; }
h3 { font-size: 11.5pt; margin: 14px 0 4px 0; }
h4 { font-size: 10.5pt; margin: 10px 0 2px 0; color: #1f3a5f; }
p { margin: 4px 0; }
ul, ol { margin: 2px 0; padding-left: 18px; }
li { margin: 1px 0; }
pre { background-color: #f0f0f0; padding: 8px; }
code { font-family: monospace; }
table { border-collapse: collapse; width: 100%; }
th, td { border: 1px solid #999; padding: 4px; text-align: left; }
blockquote { border-left: 3px solid #ccc; padding-left: 8px; color: #555; }
"#;

/// Keeps every heading on the same page as what follows it. The layout engine
/// ignores `break-after: avoid`, so the heading is boxed together with the next
/// block (only the first item when that is a list) in an unbreakable `div`.
fn keep_headings_with_next(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = find_heading(rest) {
        out.push_str(&rest[..start]);
        rest = &rest[start..];

        let mut end = 0;
        while find_heading(&rest[end..]) == Some(0) {
            let Some(len) = element_len(&rest[end..]) else {
                break;
            };
            end += len;
            end += rest[end..].len() - rest[end..].trim_start().len();
        }
        if end == 0 {
            break;
        }

        let (headings, after) = rest.split_at(end);
        out.push_str(r#"<div style="break-inside: avoid">"#);
        out.push_str(headings);
        let list = ["ul", "ol"]
            .into_iter()
            .find(|tag| after.starts_with(&format!("<{tag}>")));
        rest = match (list, element_len(after)) {
            (Some(tag), Some(len)) => {
                let inner = &after[tag.len() + 2..len - tag.len() - 3];
                let item_start = inner.len() - inner.trim_start().len();
                match element_len(&inner[item_start..]) {
                    Some(item_len) => {
                        let (first, others) = inner.split_at(item_start + item_len);
                        out.push_str(&format!("<{tag}>{first}</{tag}></div>"));
                        if !others.trim().is_empty() {
                            out.push_str(&format!("<{tag}>{others}</{tag}>"));
                        }
                        &after[len..]
                    }
                    None => {
                        out.push_str("</div>");
                        after
                    }
                }
            }
            (None, Some(len)) => {
                out.push_str(&after[..len]);
                out.push_str("</div>");
                &after[len..]
            }
            _ => {
                out.push_str("</div>");
                after
            }
        };
    }
    out.push_str(rest);
    out
}

fn find_heading(html: &str) -> Option<usize> {
    html.match_indices("<h")
        .find(|(i, _)| matches!(html.as_bytes().get(i + 2..i + 4), Some([b'1'..=b'6', b'>'])))
        .map(|(i, _)| i)
}

/// Byte length of the element `html` starts with, or `None` when it does not
/// start with a `<tag ...>` that is closed again.
fn element_len(html: &str) -> Option<usize> {
    let name_len = html
        .strip_prefix('<')?
        .find(|c: char| !c.is_ascii_alphanumeric())?;
    if name_len == 0 {
        return None;
    }
    let name = &html[1..1 + name_len];
    let close = format!("/{name}>");
    let mut depth = 0usize;
    for (i, _) in html.match_indices('<') {
        let tag = &html[i + 1..];
        if tag.starts_with(&close) {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1 + close.len());
            }
        } else if tag
            .strip_prefix(name)
            .is_some_and(|t| t.starts_with(['>', ' ']))
        {
            depth += 1;
        }
    }
    None
}

pub struct MarkdownPdfConverter;

impl Converter for MarkdownPdfConverter {
    fn format_name(&self) -> &'static str {
        "markdown-pdf"
    }

    fn output_extension(&self) -> &'static str {
        "pdf"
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
        let css = options.css.as_deref().unwrap_or_default();
        let markdown = std::str::from_utf8(input).map_err(|e| Error::Conversion {
            format: "markdown-pdf",
            message: format!("Input is not valid UTF-8: {e}"),
        })?;

        let parsed = markdown
            .parse::<Markdown>()
            .map_err(|e| Error::Conversion {
                format: "markdown-pdf",
                message: e.to_string(),
            })?;

        let body = keep_headings_with_next(&parsed.to_html());
        let html = format!(
            "<html><head><style>body {{ font-family: {FONT_FAMILY}; }}{PAGE_STYLE}{css}</style></head><body>{body}</body></html>"
        );

        let options = GeneratePdfOptions {
            margin_top: Some(20.0),
            margin_bottom: Some(20.0),
            margin_left: Some(20.0),
            margin_right: Some(20.0),
            show_page_numbers: Some(true),
            ..Default::default()
        };

        let mut warnings = Vec::new();
        let doc = PdfDocument::from_html(
            &html,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &options,
            &mut warnings,
        )
        .map_err(|e| Error::Conversion {
            format: "markdown-pdf",
            message: e,
        })?;

        let bytes = doc.save(&PdfSaveOptions::default(), &mut Vec::new());
        writer.write_all(&bytes)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert(input: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        MarkdownPdfConverter.convert(input, &mut out).unwrap();
        out
    }

    #[test]
    fn test_produces_valid_pdf_header() {
        let out = convert(b"# Hello\n\nSome text.");
        assert!(out.starts_with(b"%PDF"));
    }

    #[test]
    fn test_heading_is_boxed_with_first_list_item() {
        let html = "<h2>A</h2>\n<h3>B</h3>\n<ul>\n<li>1\n<ul>\n<li>x</li>\n</ul>\n</li>\n<li>2</li>\n</ul>";
        assert_eq!(
            keep_headings_with_next(html),
            "<div style=\"break-inside: avoid\"><h2>A</h2>\n<h3>B</h3>\n<ul>\n<li>1\n<ul>\n<li>x</li>\n</ul>\n</li></ul></div><ul>\n<li>2</li>\n</ul>"
        );
    }

    #[test]
    fn test_heading_is_boxed_with_next_block() {
        assert_eq!(
            keep_headings_with_next("<h1>A</h1>\n<p>b</p>\n<p>c</p>"),
            "<div style=\"break-inside: avoid\"><h1>A</h1>\n<p>b</p></div>\n<p>c</p>"
        );
        assert_eq!(
            keep_headings_with_next("<h1>A</h1>"),
            "<div style=\"break-inside: avoid\"><h1>A</h1></div>"
        );
    }

    #[test]
    fn test_rejects_invalid_utf8() {
        let mut out = Vec::new();
        let err = MarkdownPdfConverter
            .convert(&[0xFF, 0xFE], &mut out)
            .unwrap_err();
        assert!(err.to_string().contains("not valid UTF-8"));
    }

    #[test]
    fn test_renders_headings_lists_and_tables() {
        let md = "# Title\n\n- item 1\n- item 2\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n";
        let out = convert(md.as_bytes());
        assert!(out.starts_with(b"%PDF"));
        assert!(out.len() > 500);
    }

    // Guards against scoping font lookup to a fixed family list (e.g.
    // "sans-serif", "monospace" only): that skips the system-wide scan
    // needed to find a CJK-capable fallback font, and glyphs silently
    // render as the wrong character instead of erroring.
    #[cfg(feature = "pdf")]
    #[test]
    fn test_cjk_text_round_trips() {
        let out = convert("# 日本語のタイトル\n\nこれはテストです。\n".as_bytes());
        let mut md = Vec::new();
        crate::formats::pdf::PdfConverter
            .convert(&out, &mut md)
            .unwrap();
        let text = String::from_utf8(md).unwrap();
        assert!(
            text.contains("日本語"),
            "CJK text missing from PDF:\n{text}"
        );
    }
}
