//! `--to blocks`: the document as a flat list of typed blocks in JSON, each
//! with the page it is on. The schema is `docs/books/src/reference/blocks.schema.json`.

use mq_markdown::{Markdown, Node};
use serde_json::{Map, Value, json};

use crate::converter::{ConvertOptions, Converter};
use crate::detect::Format;
use crate::document::{BBox, Block, Document, Inline, Page, plain_text};
use crate::error::{Error, Result};

/// Raised when a field is removed or changes its meaning. Adding one does not.
pub const SCHEMA_VERSION: u32 = 1;

/// Convert `input`, read by `converter`, into the JSON of its blocks.
pub fn convert(
    converter: &dyn Converter,
    format: Format,
    filename: Option<&str>,
    input: &[u8],
    options: &ConvertOptions,
) -> Result<Vec<u8>> {
    let document = if let Some(document) = converter.document(input, options) {
        document?
    } else {
        let mut markdown = Vec::new();
        converter.convert_with(input, &mut markdown, options)?;
        markdown_document(markdown)?
    };

    let unit = match format {
        Format::Pdf => Some("page"),
        Format::PowerPoint | Format::Odp => Some("slide"),
        Format::Excel => Some("sheet"),
        Format::Epub | Format::Mobi => Some("chapter"),
        _ => None,
    };
    to_json(&document, &format.to_string(), unit, filename)
}

/// Like [`convert`] for Markdown input, which is read directly and so needs no
/// converter.
pub fn convert_markdown(filename: Option<&str>, input: &[u8]) -> Result<Vec<u8>> {
    let document = markdown_document(input.to_vec())?;
    to_json(&document, "markdown", None, filename)
}

fn to_json(
    document: &Document,
    format: &str,
    unit: Option<&str>,
    filename: Option<&str>,
) -> Result<Vec<u8>> {
    let mut output = Output::default();
    output.blocks(&document.blocks)?;
    let json = json!({
        "schema_version": SCHEMA_VERSION,
        "source": { "file": filename, "format": format },
        "page_unit": unit,
        "pages": output.pages,
        "blocks": output.blocks,
    });
    let mut bytes = serde_json::to_vec_pretty(&json).map_err(error)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn error(e: impl ToString) -> Error {
    Error::Conversion {
        format: "blocks",
        message: e.to_string(),
    }
}

fn markdown_document(markdown: Vec<u8>) -> Result<Document> {
    let text = String::from_utf8(markdown).map_err(error)?;
    Ok(Document {
        blocks: vec![Block::Markdown(text)],
    })
}

#[derive(Default)]
struct Output {
    pages: Vec<Value>,
    blocks: Vec<Value>,
    page: Option<u32>,
    bbox: Option<BBox>,
}

impl Output {
    fn blocks(&mut self, blocks: &[Block]) -> Result<()> {
        for (i, block) in blocks.iter().enumerate() {
            match block {
                Block::Page(page) => self.enter(page.as_ref()),
                Block::Position(bbox) => self.bbox = Some(*bbox),
                // A rule in front of a page only separates it in Markdown.
                Block::Rule if matches!(blocks.get(i + 1), Some(Block::Page(_))) => {}
                Block::Rule => self.push("rule", String::new(), []),
                Block::Heading { level, content } => {
                    self.push("heading", plain_text(content), [("level", json!(level))])
                }
                Block::Paragraph(content) => match content.as_slice() {
                    [Inline::Image { url, alt }] => {
                        self.push("image", alt.clone(), [("url", json!(url))]);
                    }
                    _ => self.push("paragraph", plain_text(content), []),
                },
                Block::List { ordered, .. } => {
                    let mut items = Vec::new();
                    list_items(block, 0, &mut items);
                    self.list(*ordered, items);
                }
                Block::Code { lang, text } => self.code(lang.as_deref(), text),
                Block::Quote(inner) => self.push("quote", text_of(inner)?, []),
                Block::Table(rows) => {
                    let rows = rows
                        .iter()
                        .map(|row| row.iter().map(|cell| plain_text(cell)).collect())
                        .collect();
                    self.table(rows);
                }
                Block::Footnote { label, content } => {
                    let text = text_of(content)?;
                    self.push("footnote", text, [("label", json!(label))]);
                }
                Block::Markdown(text) => self.markdown(text)?,
            }
        }
        Ok(())
    }

    fn enter(&mut self, page: Option<&Page>) {
        self.page = page.map(|p| p.number);
        let Some(page) = page else {
            return;
        };
        let mut entry = Map::new();
        entry.insert("number".into(), json!(page.number));
        if let Some(name) = &page.name {
            entry.insert("name".into(), json!(name));
        }
        if let Some([width, height]) = page.size {
            entry.insert("width".into(), rounded(width));
            entry.insert("height".into(), rounded(height));
        }
        self.pages.push(Value::Object(entry));
    }

    fn push<const N: usize>(&mut self, kind: &str, text: String, fields: [(&str, Value); N]) {
        let mut block = Map::new();
        block.insert("type".into(), json!(kind));
        block.insert("text".into(), json!(text));
        for (key, value) in fields {
            block.insert(key.into(), value);
        }
        if let Some(page) = self.page {
            block.insert("page".into(), json!(page));
        }
        if let Some(bbox) = self.bbox.take() {
            block.insert("bbox".into(), Value::Array(bbox.map(rounded).to_vec()));
        }
        self.blocks.push(Value::Object(block));
    }

    fn list(&mut self, ordered: bool, items: Vec<(usize, String)>) {
        let text = items
            .iter()
            .map(|(_, text)| text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let items: Vec<Value> = items
            .into_iter()
            .map(|(depth, text)| json!({ "depth": depth, "text": text }))
            .collect();
        self.push(
            "list",
            text,
            [("ordered", json!(ordered)), ("items", json!(items))],
        );
    }

    fn code(&mut self, lang: Option<&str>, text: &str) {
        match lang {
            Some(lang) => self.push("code", text.to_string(), [("lang", json!(lang))]),
            None => self.push("code", text.to_string(), []),
        }
    }

    fn table(&mut self, rows: Vec<Vec<String>>) {
        if rows.is_empty() {
            return;
        }
        let text = rows
            .iter()
            .map(|row| row.join(" | "))
            .collect::<Vec<_>>()
            .join("\n");
        self.push("table", text, [("rows", json!(rows))]);
    }

    /// Blocks of Markdown that did not come as a document model. The parsed
    /// nodes are flat: inline nodes, list items and table cells are siblings.
    fn markdown(&mut self, markdown: &str) -> Result<()> {
        let nodes = markdown.parse::<Markdown>().map_err(error)?.nodes;
        let mut nodes = nodes.into_iter().peekable();
        while let Some(node) = nodes.next() {
            match node {
                Node::Heading(h) => {
                    self.push("heading", node_text(&h.values), [("level", json!(h.depth))]);
                }
                Node::List(first) => {
                    let ordered = first.ordered;
                    let mut items = vec![(usize::from(first.level), node_text(&first.values))];
                    while let Some(Node::List(next)) = nodes.peek()
                        // The item index restarts where another list begins.
                        && (next.level > 0 || (next.index > 0 && next.ordered == ordered))
                    {
                        items.push((usize::from(next.level), node_text(&next.values)));
                        nodes.next();
                    }
                    self.list(ordered, items);
                }
                Node::TableCell(first) => {
                    let mut rows = vec![vec![node_text(&first.values)]];
                    loop {
                        match nodes.peek() {
                            // A header cell after body rows starts another table.
                            Some(Node::TableCell(c)) if c.row > 0 || rows.len() == 1 => {
                                if c.row as usize >= rows.len() {
                                    if c.column > 0 {
                                        break;
                                    }
                                    rows.push(Vec::new());
                                } else if c.row == 0 && c.column == 0 {
                                    break;
                                }
                                if let Some(row) = rows.last_mut() {
                                    row.push(node_text(&c.values));
                                }
                            }
                            Some(Node::TableAlign(_)) if rows.len() == 1 => {}
                            _ => break,
                        }
                        nodes.next();
                    }
                    self.table(rows);
                }
                Node::Code(c) => self.code(c.lang.as_deref(), &c.value),
                Node::Math(m) => self.push("code", m.value, [("lang", json!("math"))]),
                Node::Blockquote(q) => self.push("quote", node_text(&q.values), []),
                Node::Footnote(f) => {
                    let text = node_text(&f.values);
                    self.push("footnote", text, [("label", json!(f.ident))]);
                }
                Node::HorizontalRule(_) => self.push("rule", String::new(), []),
                // The page markers of PDF output are not content.
                Node::Html(h) if is_page_marker(&h.value) => {}
                Node::Html(h) => self.push("html", h.value, []),
                Node::Yaml(_) | Node::Toml(_) | Node::Definition(_) | Node::TableAlign(_) => {}
                first => {
                    // Inline nodes on adjoining lines are one paragraph.
                    let mut end = first.position().map(|p| p.end.line);
                    let mut run = vec![first];
                    while let Some(next) = nodes.peek()
                        && is_inline(next)
                        && let (Some(last), Some(position)) = (end, next.position())
                        && position.start.line <= last + 1
                    {
                        end = Some(position.end.line);
                        run.extend(nodes.next());
                    }
                    match run.as_slice() {
                        [Node::Image(i)] => {
                            self.push("image", i.alt.clone(), [("url", json!(i.url))]);
                        }
                        _ => self.push("paragraph", node_text(&run), []),
                    }
                }
            }
        }
        Ok(())
    }
}

/// `<!-- page 3 -->`, but not the note that a page could not be extracted.
fn is_page_marker(html: &str) -> bool {
    html.strip_prefix("<!-- page ")
        .and_then(|rest| rest.strip_suffix(" -->"))
        .is_some_and(|number| number.parse::<u32>().is_ok())
}

fn is_inline(node: &Node) -> bool {
    matches!(
        node,
        Node::Text(_)
            | Node::Emphasis(_)
            | Node::Strong(_)
            | Node::Delete(_)
            | Node::Link(_)
            | Node::LinkRef(_)
            | Node::Image(_)
            | Node::ImageRef(_)
            | Node::CodeInline(_)
            | Node::MathInline(_)
            | Node::FootnoteRef(_)
            | Node::Break(_)
    )
}

/// The text of parsed nodes without any marks. The nodes of a quote, footnote
/// or list item are flat, so the blocks among them are told apart here.
fn node_text(nodes: &[Node]) -> String {
    let mut out = String::new();
    let mut previous: Option<&Node> = None;
    for node in nodes {
        let text = match node {
            Node::Emphasis(n) => node_text(&n.values),
            Node::Strong(n) => node_text(&n.values),
            Node::Delete(n) => node_text(&n.values),
            Node::Link(n) => node_text(&n.values),
            Node::LinkRef(n) => node_text(&n.values),
            Node::Fragment(n) => node_text(&n.values),
            Node::Heading(n) => node_text(&n.values),
            Node::List(n) => node_text(&n.values),
            Node::Blockquote(n) => node_text(&n.values),
            Node::TableCell(n) => node_text(&n.values),
            Node::Text(n) => n.value.clone(),
            Node::Image(n) => n.alt.clone(),
            Node::Break(_) => " ".to_string(),
            Node::Html(n) if n.value.starts_with("<br") => " ".to_string(),
            Node::Html(_) | Node::FootnoteRef(_) | Node::TableAlign(_) => continue,
            other => other.value(),
        };
        if let Some(previous) = previous
            && !out.is_empty()
            && !text.is_empty()
        {
            out.push_str(separator(previous, node));
        }
        out.push_str(&text);
        previous = Some(node);
    }
    out
}

/// What belongs between the text of two sibling nodes.
fn separator(previous: &Node, next: &Node) -> &'static str {
    if let (Node::TableCell(a), Node::TableCell(b)) = (previous, next)
        && a.row == b.row
    {
        return " | ";
    }
    // Paragraphs leave no node of their own, only a blank line between them.
    let apart = matches!(
        (previous.position(), next.position()),
        (Some(a), Some(b)) if b.start.line > a.end.line + 1
    );
    if apart || is_block(previous) || is_block(next) {
        "\n"
    } else {
        ""
    }
}

fn is_block(node: &Node) -> bool {
    matches!(
        node,
        Node::Heading(_)
            | Node::List(_)
            | Node::Blockquote(_)
            | Node::TableCell(_)
            | Node::Code(_)
            | Node::Math(_)
    )
}

/// The items of a list and of the lists nested in it, in reading order.
fn list_items(list: &Block, depth: usize, out: &mut Vec<(usize, String)>) {
    let Block::List { items, .. } = list else {
        return;
    };
    for item in items {
        for block in item {
            match block {
                Block::List { .. } => list_items(block, depth + 1, out),
                Block::Paragraph(content) => out.push((depth, plain_text(content))),
                _ => {}
            }
        }
    }
}

/// The text of the blocks inside a quote or a footnote, one per line.
fn text_of(blocks: &[Block]) -> Result<String> {
    let mut inner = Output::default();
    inner.blocks(blocks)?;
    Ok(inner
        .blocks
        .iter()
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n"))
}

fn rounded(value: f32) -> Value {
    json!((f64::from(value) * 100.0).round() / 100.0)
}
