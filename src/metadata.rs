//! What a source document says about itself, and its YAML front matter.

/// Document properties. A field the source does not give stays `None` and is
/// left out of the front matter.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub description: Option<String>,
    pub keywords: Option<String>,
    pub publisher: Option<String>,
    pub language: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    /// When the document was made and last changed, as ISO 8601 where the
    /// source allows it.
    pub created: Option<String>,
    pub modified: Option<String>,
    /// A date the source does not further describe, such as a publication date.
    pub date: Option<String>,
    /// Pages of a PDF or word-processing document, or slides of a deck.
    pub pages: Option<usize>,
    /// The input file name.
    pub source: Option<String>,
    /// The input format, e.g. `pdf`.
    pub format: Option<String>,
}

impl Metadata {
    /// The front matter block, `---` to `---`, or an empty string when no field
    /// has a value.
    pub fn to_front_matter(&self) -> String {
        let pages = self.pages.filter(|&n| n > 0).map(|n| n.to_string());
        let fields = [
            ("title", text(&self.title)),
            ("author", text(&self.author)),
            ("subject", text(&self.subject)),
            ("description", text(&self.description)),
            ("keywords", text(&self.keywords)),
            ("publisher", text(&self.publisher)),
            ("language", text(&self.language)),
            ("album", text(&self.album)),
            ("genre", text(&self.genre)),
            ("created", text(&self.created)),
            ("modified", text(&self.modified)),
            ("date", text(&self.date)),
            ("pages", pages),
            ("source", text(&self.source)),
            ("format", text(&self.format)),
        ];
        let body: String = fields
            .into_iter()
            .filter_map(|(key, value)| Some(format!("{key}: {}\n", value?)))
            .collect();
        if body.is_empty() {
            return body;
        }
        format!("---\n{body}---\n")
    }
}

/// `value` as a YAML scalar, unless it is blank.
fn text(value: &Option<String>) -> Option<String> {
    // Some sources pad their strings with NULs.
    let value = value
        .as_deref()?
        .trim_matches(|c: char| c.is_whitespace() || c == '\0');
    (!value.is_empty()).then(|| quote(value))
}

/// A double-quoted YAML string, which no content can break out of. Quoting
/// every string also keeps `true`, `null`, `1.0` or a date from changing type.
fn quote(value: &str) -> String {
    let mut out = String::from('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // Characters YAML does not allow, or reads as line breaks.
            c if c.is_control()
                || matches!(
                    c,
                    '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}'
                ) =>
            {
                out.push_str(&format!("\\u{:04X}", u32::from(c)));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_fields_are_left_out() {
        assert_eq!(Metadata::default().to_front_matter(), "");
        let meta = Metadata {
            title: Some("  ".into()),
            author: Some("A\0".into()),
            pages: Some(0),
            format: Some("pdf".into()),
            ..Default::default()
        };
        assert_eq!(
            meta.to_front_matter(),
            "---\nauthor: \"A\"\nformat: \"pdf\"\n---\n"
        );
    }

    #[test]
    fn special_characters_stay_inside_the_string() {
        let meta = Metadata {
            title: Some("a: \"b\" \\ # c\n---\nd\u{1b}\u{2028}日本".into()),
            pages: Some(3),
            ..Default::default()
        };
        assert_eq!(
            meta.to_front_matter(),
            "---\ntitle: \"a: \\\"b\\\" \\\\ # c\\n---\\nd\\u001B\\u2028日本\"\npages: 3\n---\n"
        );
    }
}
