//! Rich Text Format.
//!
//! Reads paragraphs, headings, bold, italic, deletions and footnotes. Each
//! table row is kept as one tab-separated line; list markers and images are
//! dropped.

use std::collections::HashMap;
use std::io::Write;

use encoding_rs::Encoding;

use crate::converter::Converter;
use crate::document::{Block, Document, Inline, trim_inlines};
use crate::error::{Error, Result};
use crate::metadata::Metadata;

pub struct RtfConverter;

impl Converter for RtfConverter {
    fn metadata(&self, input: &[u8]) -> Metadata {
        if !input.starts_with(b"{\\rtf") {
            return Metadata::default();
        }
        let mut parser = Parser::default();
        parser.run(input);
        parser.info
    }

    fn format_name(&self) -> &'static str {
        "rtf"
    }

    fn convert(&self, input: &[u8], writer: &mut dyn Write) -> Result<()> {
        if !input.starts_with(b"{\\rtf") {
            return Err(Error::Conversion {
                format: "rtf",
                message: "not an RTF document".to_string(),
            });
        }
        Parser::default().parse(input).write_markdown(writer)
    }
}

/// Where the text of the current group goes.
#[derive(Clone, Copy, Default, PartialEq)]
enum Destination {
    #[default]
    Body,
    FontTable,
    StyleSheet,
    /// `\info`, one of its text properties, or one of its times.
    Info,
    InfoText(InfoField),
    InfoTime(InfoField),
    Skip,
}

#[derive(Clone, Copy, PartialEq)]
enum InfoField {
    Title,
    Author,
    Subject,
    Keywords,
    Description,
    Created,
    Modified,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Marks {
    bold: bool,
    italic: bool,
    strike: bool,
}

/// Paragraph formatting, which `\pard` resets.
#[derive(Clone, Copy, Default)]
struct ParagraphProps {
    outline: Option<u8>,
    style_number: i32,
    /// `\intbl`: the paragraph is part of a table cell.
    in_table: bool,
}

/// The state a `{` saves and a `}` restores.
#[derive(Clone, Copy)]
struct State {
    destination: Destination,
    marks: Marks,
    paragraph: ParagraphProps,
    font: Option<i32>,
    hidden: bool,
    /// How many characters stand in for one `\u` (`\uc`).
    unicode_fallback: usize,
    /// Inside `\upr`, where the `\ud` group goes: it is the one to read.
    unicode_pair: Option<Destination>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            destination: Destination::Body,
            marks: Marks::default(),
            paragraph: ParagraphProps::default(),
            font: None,
            hidden: false,
            unicode_fallback: 1,
            unicode_pair: None,
        }
    }
}

enum Piece {
    Text(String, Marks),
    Break,
    FootnoteRef(String),
}

#[derive(Default)]
struct Style {
    name: Vec<u8>,
    number: i32,
    outline: Option<u8>,
}

/// The body text set aside while a footnote is read.
struct Footnote {
    depth: usize,
    pieces: Vec<Piece>,
    blocks: Vec<Block>,
    cells: Vec<Vec<Inline>>,
    paragraph: ParagraphProps,
}

#[derive(Default)]
struct Parser {
    state: State,
    stack: Vec<State>,
    /// The document code page (`\ansicpg`) and default font (`\deff`).
    code_page: Option<&'static Encoding>,
    default_font: Option<i32>,
    /// Encodings by font number: `\cpg`, which wins, and `\fcharset`.
    font_code_pages: HashMap<i32, &'static Encoding>,
    font_charsets: HashMap<i32, &'static Encoding>,
    font_id: i32,
    /// Heading levels by style number.
    headings: HashMap<i32, u8>,
    style: Style,

    /// Bytes not yet decoded: a character may span several `\'xx`.
    bytes: Vec<u8>,
    bytes_as: Option<(&'static Encoding, Marks)>,
    high_surrogate: Option<u16>,
    /// Characters still to be dropped after a `\u`.
    skip: usize,

    pieces: Vec<Piece>,
    /// The finished cells of the current table row.
    cells: Vec<Vec<Inline>>,

    blocks: Vec<Block>,
    footnote: Option<Footnote>,
    footnotes: Vec<Block>,
    footnote_count: usize,

    info: Metadata,
    /// Bytes of an `\info` property not yet decoded.
    info_bytes: Vec<u8>,
    /// Year, month, day, hour and minute of the time being read.
    time: [i32; 5],
}

impl Parser {
    fn parse(mut self, input: &[u8]) -> Document {
        self.run(input);
        Document {
            blocks: self.blocks,
        }
    }

    fn run(&mut self, input: &[u8]) {
        let mut i = 0;
        while let Some(&byte) = input.get(i) {
            i += 1;
            match byte {
                b'{' => {
                    self.skip = 0;
                    self.stack.push(self.state);
                }
                b'}' => {
                    self.skip = 0;
                    self.end_info();
                    self.close_group();
                    if self.stack.is_empty() {
                        break;
                    }
                }
                b'\\' => i = self.control(input, i),
                b'\r' | b'\n' => {}
                _ => self.byte(byte),
            }
        }
        // A truncated file can end inside a footnote.
        self.close_footnote();
        self.flush();
        self.blocks.append(&mut self.footnotes);
    }

    /// Reads the control word or symbol after a `\`; returns where it ends.
    fn control(&mut self, input: &[u8], mut i: usize) -> usize {
        let Some(&first) = input.get(i) else {
            return i;
        };
        if !first.is_ascii_alphabetic() {
            i += 1;
            match first {
                b'\'' => {
                    let hex = input
                        .get(i..i + 2)
                        .and_then(|h| std::str::from_utf8(h).ok())
                        .and_then(|h| u8::from_str_radix(h, 16).ok());
                    if let Some(byte) = hex {
                        self.byte(byte);
                        i += 2;
                    }
                }
                b'\\' | b'{' | b'}' => self.byte(first),
                b'~' => self.char('\u{a0}'),
                b'_' => self.char('\u{2011}'),
                b'\r' | b'\n' => self.word("par", None),
                // `\*` marks a destination that may be ignored if unknown.
                b'*' => {
                    let next = input[i..]
                        .strip_prefix(b"\\")
                        .map(|rest| {
                            let end = rest
                                .iter()
                                .position(|b| !b.is_ascii_alphabetic())
                                .unwrap_or(rest.len());
                            &rest[..end]
                        })
                        .unwrap_or_default();
                    if !matches!(next, b"shpinst" | b"ud" | b"footnote") {
                        self.state.destination = Destination::Skip;
                    }
                }
                _ => {}
            }
            return i;
        }

        let start = i;
        while input.get(i).is_some_and(u8::is_ascii_alphabetic) {
            i += 1;
        }
        let word = std::str::from_utf8(&input[start..i]).unwrap_or_default();
        let digits = i;
        if input.get(i) == Some(&b'-') {
            i += 1;
        }
        while input.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        let number = std::str::from_utf8(&input[digits..i])
            .ok()
            .and_then(|n| n.parse::<i32>().ok());
        if input.get(i) == Some(&b' ') {
            i += 1;
        }
        // `\binN` is followed by N raw bytes that must not be read as RTF.
        if word == "bin" {
            let length = number.and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
            return i.saturating_add(length).min(input.len());
        }
        if self.skip > 0 {
            self.skip -= 1;
        } else {
            self.word(word, number);
        }
        i
    }

    fn word(&mut self, word: &str, number: Option<i32>) {
        let on = number != Some(0);
        match word {
            // Destinations.
            "fonttbl" => self.enter(Destination::FontTable),
            "stylesheet" => self.enter(Destination::StyleSheet),
            "info" => self.enter(Destination::Info),
            "title" => self.info_text(InfoField::Title),
            "author" => self.info_text(InfoField::Author),
            "subject" => self.info_text(InfoField::Subject),
            "keywords" => self.info_text(InfoField::Keywords),
            "doccomm" => self.info_text(InfoField::Description),
            "creatim" => self.info_time(InfoField::Created),
            "revtim" => self.info_time(InfoField::Modified),
            "yr" | "mo" | "dy" | "hr" | "min"
                if matches!(self.state.destination, Destination::InfoTime(_)) =>
            {
                let part = ["yr", "mo", "dy", "hr", "min"]
                    .iter()
                    .position(|&w| w == word);
                if let Some(part) = part {
                    self.time[part] = number.unwrap_or(0);
                }
            }
            "colortbl" | "pict" | "objdata" | "objclass" | "header" | "headerl" | "headerr"
            | "headerf" | "footer" | "footerl" | "footerr" | "footerf" | "listtable"
            | "listoverridetable" | "revtbl" | "filetbl" | "listtext" | "pntext" | "pn"
            | "nonshppict" | "sp" | "ftnsep" | "ftnsepc" | "aftnsep" | "aftnsepc" => {
                self.state.destination = Destination::Skip;
            }
            "upr"
                if matches!(
                    self.state.destination,
                    Destination::Body | Destination::Info | Destination::InfoText(_)
                ) =>
            {
                self.state.unicode_pair = Some(self.state.destination);
                self.state.destination = Destination::Skip;
            }
            "ud" => {
                if let Some(destination) = self.state.unicode_pair {
                    self.state.destination = destination;
                }
            }
            "footnote" => self.open_footnote(),

            // Character sets.
            "ansicpg" => self.code_page = number.and_then(code_page),
            "mac" => self.code_page = Some(encoding_rs::MACINTOSH),
            "deff" => self.default_font = number,
            "f" if self.state.destination == Destination::FontTable => {
                self.font_id = number.unwrap_or(0);
            }
            "f" => self.state.font = number,
            "fcharset" if self.state.destination == Destination::FontTable => {
                if let Some(encoding) = number.and_then(charset) {
                    self.font_charsets.insert(self.font_id, encoding);
                }
            }
            "cpg" if self.state.destination == Destination::FontTable => {
                if let Some(encoding) = number.and_then(code_page) {
                    self.font_code_pages.insert(self.font_id, encoding);
                }
            }
            "uc" => {
                self.state.unicode_fallback =
                    number.and_then(|n| usize::try_from(n).ok()).unwrap_or(1);
            }
            "u" => {
                if let Some(n) = number {
                    // Written as a signed 16-bit value.
                    self.unicode(n as u16);
                    self.skip = self.state.unicode_fallback;
                }
            }

            // Paragraphs.
            "s" if self.state.destination == Destination::StyleSheet => {
                self.style.number = number.unwrap_or(0);
            }
            "s" => self.state.paragraph.style_number = number.unwrap_or(0),
            "outlinelevel" => {
                // Levels 0 to 8 are headings; 9 is body text.
                let level = number
                    .and_then(|n| u8::try_from(n).ok())
                    .filter(|&n| n < 9)
                    .map(|n| (n + 1).min(6));
                if self.state.destination == Destination::StyleSheet {
                    self.style.outline = level;
                } else {
                    self.state.paragraph.outline = level;
                }
            }
            "pard" if self.state.destination == Destination::Body => {
                self.state.paragraph = ParagraphProps::default();
            }
            "intbl" => self.state.paragraph.in_table = true,
            "par" | "sect" | "page" if self.in_table() => self.char(' '),
            "par" | "sect" | "page" => self.end_paragraph(),
            // A nested table stays inside the outer cell.
            "nestcell" | "nestrow" => self.char(' '),
            "cell" => self.end_cell(),
            "row" => self.end_row(),
            // Within a row, a tab or a new line would split the field.
            "tab" | "line" if self.in_table() => self.char(' '),
            "tab" => self.char('\t'),
            "line" => self.piece(Piece::Break),

            // Character formatting.
            "b" => self.state.marks.bold = on,
            "i" => self.state.marks.italic = on,
            "strike" | "deleted" => self.state.marks.strike = on,
            "v" => self.state.hidden = on,
            "plain" => {
                self.state.marks = Marks::default();
                self.state.hidden = false;
                self.state.font = None;
            }

            // Special characters.
            "emdash" => self.char('—'),
            "endash" => self.char('–'),
            "lquote" => self.char('‘'),
            "rquote" => self.char('’'),
            "ldblquote" => self.char('“'),
            "rdblquote" => self.char('”'),
            "bullet" => self.char('•'),
            "emspace" => self.char('\u{2003}'),
            "enspace" => self.char('\u{2002}'),
            "qmspace" => self.char('\u{2005}'),
            _ => {}
        }
    }

    /// Starts a header destination, unless the group is already being skipped.
    fn enter(&mut self, destination: Destination) {
        if self.state.destination != Destination::Skip {
            self.state.destination = destination;
        }
    }

    fn byte(&mut self, byte: u8) {
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        match self.state.destination {
            Destination::Body if !self.state.hidden => {
                let font = self.state.font.or(self.default_font);
                let encoding = font
                    .and_then(|f| {
                        let page = self.font_code_pages.get(&f);
                        page.or_else(|| self.font_charsets.get(&f)).copied()
                    })
                    .or(self.code_page)
                    .unwrap_or(encoding_rs::WINDOWS_1252);
                let decode_as = (encoding, self.state.marks);
                if self.bytes_as != Some(decode_as) {
                    self.decode();
                    self.bytes_as = Some(decode_as);
                }
                self.bytes.push(byte);
            }
            Destination::StyleSheet if byte == b';' => self.end_style(),
            Destination::StyleSheet => self.style.name.push(byte),
            Destination::InfoText(_) => self.info_bytes.push(byte),
            _ => {}
        }
    }

    /// Turns the buffered bytes into text.
    fn decode(&mut self) {
        if let Some((encoding, marks)) = self.bytes_as
            && !self.bytes.is_empty()
        {
            let (text, _) = encoding.decode_without_bom_handling(&self.bytes);
            self.pieces.push(Piece::Text(text.into_owned(), marks));
            self.bytes.clear();
        }
    }

    fn char(&mut self, c: char) {
        if self.skip > 0 {
            self.skip -= 1;
        } else if self.state.destination == Destination::Body && !self.state.hidden {
            self.piece(Piece::Text(c.to_string(), self.state.marks));
        } else if let Destination::InfoText(field) = self.state.destination {
            self.end_info();
            self.info_value(field).push(c);
        }
    }

    fn info_text(&mut self, field: InfoField) {
        if self.state.destination == Destination::Info {
            self.state.destination = Destination::InfoText(field);
        }
    }

    fn info_time(&mut self, field: InfoField) {
        if self.state.destination == Destination::Info {
            self.state.destination = Destination::InfoTime(field);
            self.time = [0; 5];
        }
    }

    fn info_value(&mut self, field: InfoField) -> &mut String {
        let info = &mut self.info;
        let value = match field {
            InfoField::Title => &mut info.title,
            InfoField::Author => &mut info.author,
            InfoField::Subject => &mut info.subject,
            InfoField::Keywords => &mut info.keywords,
            InfoField::Description => &mut info.description,
            InfoField::Created => &mut info.created,
            InfoField::Modified => &mut info.modified,
        };
        value.get_or_insert_default()
    }

    /// Stores what was read of the current `\info` property.
    fn end_info(&mut self) {
        match self.state.destination {
            Destination::InfoText(field) if !self.info_bytes.is_empty() => {
                let encoding = self.code_page.unwrap_or(encoding_rs::WINDOWS_1252);
                let bytes = std::mem::take(&mut self.info_bytes);
                let (text, _) = encoding.decode_without_bom_handling(&bytes);
                self.info_value(field).push_str(&text);
            }
            Destination::InfoTime(field) => {
                let [year, month, day, hour, minute] = self.time;
                if year > 0 {
                    *self.info_value(field) =
                        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:00");
                }
            }
            _ => {}
        }
    }

    fn piece(&mut self, piece: Piece) {
        if self.state.destination == Destination::Body {
            self.decode();
            self.pieces.push(piece);
        }
    }

    /// One UTF-16 code unit of a `\u`.
    fn unicode(&mut self, unit: u16) {
        self.skip = 0;
        if (0xD800..0xDC00).contains(&unit) {
            self.high_surrogate = Some(unit);
            return;
        }
        let units = self.high_surrogate.take().into_iter().chain([unit]);
        for c in char::decode_utf16(units) {
            self.char(c.unwrap_or(char::REPLACEMENT_CHARACTER));
        }
    }

    fn end_style(&mut self) {
        let style = std::mem::take(&mut self.style);
        let encoding = self.code_page.unwrap_or(encoding_rs::WINDOWS_1252);
        let (name, _) = encoding.decode_without_bom_handling(&style.name);
        if let Some(level) = style.outline.or_else(|| heading_level(&name)) {
            self.headings.insert(style.number, level);
        }
    }

    fn in_table(&self) -> bool {
        self.state.paragraph.in_table || !self.cells.is_empty()
    }

    /// Takes the text read so far as trimmed inline elements.
    fn take_inlines(&mut self, heading: bool) -> Vec<Inline> {
        self.decode();
        let mut content = inlines(&std::mem::take(&mut self.pieces), heading);
        trim_inlines(&mut content);
        content
    }

    fn end_paragraph(&mut self) {
        if self.state.destination != Destination::Body {
            return;
        }
        let paragraph = self.state.paragraph;
        let level = paragraph
            .outline
            .or_else(|| self.headings.get(&paragraph.style_number).copied());
        let content = self.take_inlines(level.is_some());
        if content.is_empty() {
            return;
        }
        self.blocks.push(match level {
            Some(level) => Block::Heading { level, content },
            None => Block::Paragraph(content),
        });
    }

    fn end_cell(&mut self) {
        if self.state.destination != Destination::Body {
            return;
        }
        let content = self.take_inlines(false);
        self.cells.push(content);
    }

    /// Writes the cells as one line, with a tab between fields.
    fn end_row(&mut self) {
        if self.state.destination != Destination::Body {
            return;
        }
        // Text that no `\cell` closed is one more field.
        let rest = self.take_inlines(false);
        if !rest.is_empty() {
            self.cells.push(rest);
        }
        let cells = std::mem::take(&mut self.cells);
        if cells.iter().all(Vec::is_empty) {
            return;
        }
        let mut content = Vec::new();
        for (i, cell) in cells.into_iter().enumerate() {
            if i > 0 {
                content.push(Inline::Text("\t".to_string()));
            }
            content.extend(cell);
        }
        self.blocks.push(Block::Paragraph(content));
    }

    /// Ends whatever is still open when the text runs out.
    fn flush(&mut self) {
        if self.in_table() {
            self.end_row();
        } else {
            self.end_paragraph();
        }
    }

    fn open_footnote(&mut self) {
        if self.footnote.is_some() || self.state.destination != Destination::Body {
            return;
        }
        self.footnote_count += 1;
        self.piece(Piece::FootnoteRef(self.footnote_count.to_string()));
        self.footnote = Some(Footnote {
            depth: self.stack.len(),
            pieces: std::mem::take(&mut self.pieces),
            blocks: std::mem::take(&mut self.blocks),
            cells: std::mem::take(&mut self.cells),
            paragraph: std::mem::take(&mut self.state.paragraph),
        });
    }

    fn close_footnote(&mut self) {
        if self.footnote.is_none() {
            return;
        }
        self.state.destination = Destination::Body;
        self.flush();
        if let Some(saved) = self.footnote.take() {
            let content = std::mem::replace(&mut self.blocks, saved.blocks);
            self.footnotes.push(Block::Footnote {
                label: self.footnote_count.to_string(),
                content,
            });
            self.pieces = saved.pieces;
            self.cells = saved.cells;
            self.state.paragraph = saved.paragraph;
        }
    }

    fn close_group(&mut self) {
        // The last entry of a style sheet may lack its `;`.
        if self.state.destination == Destination::StyleSheet && !self.style.name.is_empty() {
            self.end_style();
        }
        if self
            .footnote
            .as_ref()
            .is_some_and(|f| f.depth == self.stack.len())
        {
            self.close_footnote();
        }
        // The outermost `}` restores nothing: the last paragraph, which may
        // lack its `\par`, still needs its formatting.
        if let Some(state) = self.stack.pop()
            && !self.stack.is_empty()
        {
            self.state = state;
        }
    }
}

/// The level of a built-in heading style.
fn heading_level(name: &str) -> Option<u8> {
    let name = name.trim().to_ascii_lowercase();
    let level = name
        .strip_prefix("heading")
        .or_else(|| name.strip_prefix("見出し"))?;
    level.trim().parse().ok().filter(|n| (1..=6).contains(n))
}

fn code_page(number: i32) -> Option<&'static Encoding> {
    use encoding_rs::*;
    Some(match number {
        874 => WINDOWS_874,
        932 => SHIFT_JIS,
        936 => GBK,
        949 => EUC_KR,
        950 => BIG5,
        1250 => WINDOWS_1250,
        1251 => WINDOWS_1251,
        1252 => WINDOWS_1252,
        1253 => WINDOWS_1253,
        1254 => WINDOWS_1254,
        1255 => WINDOWS_1255,
        1256 => WINDOWS_1256,
        1257 => WINDOWS_1257,
        1258 => WINDOWS_1258,
        10000 => MACINTOSH,
        65001 => UTF_8,
        _ => return None,
    })
}

/// The code page of a font's `\fcharset`. The default charset (1) and unknown
/// ones leave the document code page in charge.
fn charset(number: i32) -> Option<&'static Encoding> {
    code_page(match number {
        0 => 1252,
        77 => 10000,
        128 => 932,
        129 => 949,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        _ => return None,
    })
}

/// The inline elements of a paragraph. Bold is dropped from headings, where
/// RTF writers repeat the formatting of the style.
fn inlines(pieces: &[Piece], heading: bool) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut runs: Vec<(String, Marks)> = Vec::new();
    for piece in pieces {
        match piece {
            Piece::Text(text, marks) => {
                let mut marks = *marks;
                marks.bold &= !heading;
                match runs.last_mut() {
                    Some((last, m)) if *m == marks => last.push_str(text),
                    _ => runs.push((text.clone(), marks)),
                }
            }
            Piece::Break => {
                out.extend(styled(std::mem::take(&mut runs), 0));
                out.push(Inline::Break);
            }
            Piece::FootnoteRef(label) => {
                out.extend(styled(std::mem::take(&mut runs), 0));
                out.push(Inline::FootnoteRef(label.clone()));
            }
        }
    }
    out.extend(styled(runs, 0));
    out
}

/// Wraps neighbouring runs that share a mark in one element, so that marks
/// nest instead of touching (`**a*b***`, not `**a*****b***`).
fn styled(runs: Vec<(String, Marks)>, mark: usize) -> Vec<Inline> {
    let has = |m: &Marks| [m.strike, m.bold, m.italic][mark];
    if mark == 3 {
        return runs.into_iter().map(|(t, _)| Inline::Text(t)).collect();
    }
    let mut out = Vec::new();
    let mut runs = runs.into_iter().peekable();
    while let Some(first) = runs.next() {
        let marked = has(&first.1);
        let mut group = vec![first];
        while let Some(next) = runs.next_if(|(_, m)| has(m) == marked) {
            group.push(next);
        }
        if !marked {
            out.extend(styled(group, mark + 1));
            continue;
        }
        // Markdown marks must touch the text, so outer spaces go outside.
        let (mut before, mut after) = (String::new(), String::new());
        if let Some((text, _)) = group.first_mut() {
            let rest = text.trim_start().to_string();
            before = text[..text.len() - rest.len()].to_string();
            *text = rest;
        }
        if let Some((text, _)) = group.last_mut() {
            let kept = text.trim_end().len();
            after = text.split_off(kept);
        }
        let inner = styled(group, mark + 1);
        out.push(Inline::Text(before));
        out.push(match mark {
            0 => Inline::Strike(inner),
            1 => Inline::Strong(inner),
            _ => Inline::Emphasis(inner),
        });
        out.push(Inline::Text(after));
    }
    out.retain(|i| !matches!(i, Inline::Text(t) if t.is_empty()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn convert(rtf: &str) -> String {
        let mut out = Vec::new();
        RtfConverter.convert(rtf.as_bytes(), &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[rstest]
    #[case::paragraphs(r"{\rtf1\ansi one\par two}", "one\n\ntwo\n")]
    #[case::marks(r"{\rtf1 a {\b bold} \i it\i0  z}", "a **bold** *it* z\n")]
    #[case::nested_marks(r"{\rtf1\b a\i b}", "**a*b***\n")]
    #[case::spaces_stay_outside_marks(r"{\rtf1 x\b  y \b0 z}", "x **y** z\n")]
    #[case::cp1252(r"{\rtf1\ansi\ansicpg1252 caf\'e9}", "café\n")]
    #[case::cp932(r"{\rtf1\ansi\ansicpg932 \'93\'fa\'96\'7b}", "日本\n")]
    #[case::ascii_trail_byte(r"{\rtf1\ansi\ansicpg932 \'83A}", "ア\n")]
    #[case::font_charset(
        r"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0\fcharset0 Arial;}{\f1\fcharset128 MS Mincho;}}caf\'e9 \f1\'93\'fa}",
        "café 日\n"
    )]
    #[case::font_code_page(
        r"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0\cpg1251 A;}}\'cf\'f0\'e8\'e2\'e5\'f2}",
        "Привет\n"
    )]
    #[case::font_code_page_before_charset(
        r"{\rtf1\ansi\ansicpg1252{\fonttbl{\f1\cpg1251\fcharset0 A;}}\f1\'cf}",
        "П\n"
    )]
    #[case::font_code_page_after_charset(
        r"{\rtf1\ansi\ansicpg1252{\fonttbl{\f1\fcharset0\cpg1251 A;}}\f1\'cf}",
        "П\n"
    )]
    #[case::unicode(r"{\rtf1\uc1 \u26085?\u26412\'3f.}", "日本.\n")]
    #[case::unicode_without_fallback(r"{\rtf1\uc0\u26085 \u26412}", "日本\n")]
    #[case::surrogate_pair(r"{\rtf1 \u-10179?\u-8704?}", "😀\n")]
    #[case::unicode_pair(r"{\rtf1{\upr{old}{\*\ud{new}}}}", "new\n")]
    #[case::outline_level(
        r"{\rtf1\outlinelevel1\b Title\par\pard\b0 body}",
        "## Title\n\nbody\n"
    )]
    #[case::heading_style(
        r"{\rtf1{\stylesheet{Normal;}{\s1\sbasedon0 heading 1;}}\pard\s1 Title\par\pard body}",
        "# Title\n\nbody\n"
    )]
    #[case::localized_heading_style(
        r"{\rtf1\ansi\ansicpg932{\stylesheet{\s2 \'8c\'a9\'8f\'6f\'82\'b5 2;}}\s2 T}",
        "## T\n"
    )]
    #[case::ignored_groups(
        r"{\rtf1{\fonttbl{\f0 Arial;}}{\colortbl;\red0;}{\info{\title t}}{\*\generator g;}{\pict 0102}{\header h}text}",
        "text\n"
    )]
    #[case::binary_data(r"{\rtf1{\pict\bin3 }}{}a}", "a\n")]
    #[case::field_result(
        r#"{\rtf1{\field{\*\fldinst HYPERLINK "u"}{\fldrslt link}}}"#,
        "link\n"
    )]
    #[case::hidden_and_deleted(r"{\rtf1 a{\v hidden} {\deleted old}}", "a ~~old~~\n")]
    #[case::symbols(r"{\rtf1 \{a\}\emdash b\line c}", "{a}—b  \nc\n")]
    #[case::table_text(r"{\rtf1\trowd a\cell b\cell\row c}", "a\tb\n\nc\n")]
    #[case::paragraphs_in_a_cell(
        r"{\rtf1\trowd\intbl First\par Second\cell Total\cell\row}",
        "First Second\tTotal\n"
    )]
    #[case::breaks_and_tabs_in_a_cell(
        r"{\rtf1\trowd\intbl a\line b\tab c\cell d\cell\row\pard e\par f}",
        "a b c\td\n\ne\n\nf\n"
    )]
    #[case::empty_edge_cells(r"{\rtf1\trowd\intbl\cell Total\cell\cell\row}", "\tTotal\t\n")]
    #[case::empty_row(r"{\rtf1\trowd\intbl\cell\cell\row}", "")]
    #[case::row_properties_after_cells(
        r"{\rtf1\pard\intbl a\cell b\cell\pard\intbl{\trowd\row}\pard c}",
        "a\tb\n\nc\n"
    )]
    #[case::unfinished_row(r"{\rtf1\trowd\intbl a\cell b}", "a\tb\n")]
    #[case::footnote_in_a_cell(
        r"{\rtf1\trowd\intbl a{\footnote one\par two}\cell b\cell\row}",
        "a[^1]\tb\n\n[^1]: one\n\n    two\n"
    )]
    #[case::heading_in_a_group(r"{\rtf1{\outlinelevel0 Title\par}Body\par}", "# Title\n\nBody\n")]
    #[case::heading_in_a_group_without_final_par(
        r"{\rtf1{\outlinelevel0 Title\par}Body}",
        "# Title\n\nBody\n"
    )]
    #[case::heading_ended_by_the_document(r"{\rtf1\outlinelevel0 Title}", "# Title\n")]
    #[case::footnote(
        r"{\rtf1 a{\super\chftn{\footnote\pard\chftn  note}} b}",
        "a[^1] b\n\n[^1]: note\n"
    )]
    #[case::unbalanced(r"{\rtf1{\b open", "**open**\n")]
    fn converts(#[case] rtf: &str, #[case] markdown: &str) {
        assert_eq!(convert(rtf), markdown);
    }

    #[test]
    fn rejects_input_that_is_not_rtf() {
        let mut out = Vec::new();
        assert!(RtfConverter.convert(b"plain", &mut out).is_err());
    }

    #[test]
    fn info_is_read_as_metadata() {
        let meta = RtfConverter.metadata(
            br"{\rtf1\ansi\ansicpg932{\info{\upr{\title ??}{\*\ud{\title \u26085?\u26412?}}}{\author \'93\'fa}{\doccomm a\{b}{\revtim\yr2026\mo12\dy3}}body}",
        );
        assert_eq!(meta.title.as_deref(), Some("日本"));
        assert_eq!(meta.author.as_deref(), Some("日"));
        assert_eq!(meta.description.as_deref(), Some("a{b"));
        assert_eq!(meta.modified.as_deref(), Some("2026-12-03T00:00:00"));
    }
}
