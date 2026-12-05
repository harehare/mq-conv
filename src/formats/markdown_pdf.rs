use std::collections::BTreeMap;
use std::io::Write;

use mq_markdown::Markdown;
use printpdf::{GeneratePdfOptions, PdfDocument, PdfSaveOptions};

use crate::converter::Converter;
use crate::error::{Error, Result};

const PAGE_STYLE: &str = r#"
body { font-family: sans-serif; font-size: 11px; line-height: 1.5; }
h1, h2, h3, h4, h5, h6 { font-weight: bold; }
h1 { font-size: 22px; }
h2 { font-size: 18px; }
h3 { font-size: 15px; }
pre { background-color: #f0f0f0; padding: 8px; }
code { font-family: monospace; }
table { border-collapse: collapse; width: 100%; }
th, td { border: 1px solid #999; padding: 4px; text-align: left; }
blockquote { border-left: 3px solid #ccc; padding-left: 8px; color: #555; }
"#;

pub struct MarkdownPdfConverter;

impl Converter for MarkdownPdfConverter {
    fn format_name(&self) -> &'static str {
        "markdown-pdf"
    }

    fn output_extension(&self) -> &'static str {
        "pdf"
    }

    fn convert(&self, input: &[u8], writer: &mut dyn Write) -> Result<()> {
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

        let html = format!(
            "<html><head><style>{PAGE_STYLE}</style></head><body>{}</body></html>",
            parsed.to_html()
        );

        let options = GeneratePdfOptions {
            margin_top: Some(20.0),
            margin_bottom: Some(20.0),
            margin_left: Some(20.0),
            margin_right: Some(20.0),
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
