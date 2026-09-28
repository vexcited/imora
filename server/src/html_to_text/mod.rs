//! html-to-text 9.0.5 as `@react-email/render` 2.1.0 calls it for plain text emails: `wordwrap: false`, the
//! default selectors, then `img` and `[data-skip-in-text=true]` skipped, links without brackets that hide an href
//! equal to their text, and `[data-text-format="dataTable"]` rendered as a data table.

mod builder;
mod entities;
mod js;
mod parser;
mod table;
mod tokenizer;

use builder::{BlockTextBuilder, Transform};
use js::{from_char_code, is_js_whitespace, len16, number_to_string, to_int32, to_number, to_uint16};
use parser::{Dom, NodeData};

/// the inputs html-to-text throws on, gallery fails to render the email then.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// `<constructor>` finds `Object` in selderee's tag name table.
    ConstructorTag,
    /// a roman list marker past the digits it knows reads `undefined.repeat`.
    RomanNumeral,
    /// a data table span whose offsets never reach 0.
    StackOverflow,
}

/// `limits.maxInputLength`, in utf-16 units.
const MAX_INPUT_LENGTH: usize = 1 << 24;

/// `toPlainText`, what gallery's `render` runs with `plainText: true`.
pub fn html_to_text(html: &str) -> Result<String, Error> {
    let html = truncate(html);
    let dom = parser::parse_document(html);
    let bases = find_bases(&dom);
    let mut converter = Converter { dom: &dom, builder: BlockTextBuilder::new() };
    converter.walk(&bases)?;
    Ok(converter.builder.text())
}

fn truncate(html: &str) -> &str {
    let mut units = 0;
    for (i, c) in html.char_indices() {
        units += c.len_utf16();
        if units > MAX_INPUT_LENGTH {
            tracing::warn!(
                "Input length {} is above allowed limit of {MAX_INPUT_LENGTH}. Truncating without ellipsis.",
                len16(html)
            );
            return &html[..i];
        }
    }
    html
}

/// `findBases` with `baseElements: { selectors: ['body'] }`: every `body` outside another one, else the whole
/// document.
fn find_bases(dom: &Dom) -> Vec<usize> {
    let mut results = Vec::new();
    let mut pending: Vec<usize> = dom.nodes[0].children.iter().rev().copied().collect();
    while let Some(id) = pending.pop() {
        let NodeData::Element { name, is_tag: true, .. } = &dom.nodes[id].data else { continue };
        if name == "body" {
            results.push(id);
        } else {
            pending.extend(dom.nodes[id].children.iter().rev());
        }
    }
    if results.is_empty() { dom.nodes[0].children.clone() } else { results }
}

/// the formats the selectors pick.
enum Format {
    Inline,
    Block { leading: usize, trailing: usize },
    Skip,
    Anchor,
    Blockquote,
    LineBreak,
    Heading { leading: usize },
    HorizontalLine,
    OrderedList,
    UnorderedList,
    Paragraph,
    Pre,
    DataTable,
    Wbr,
}

/// selderee's `pick1`: attribute selectors outrank tag names, the later of two attribute selectors wins.
fn pick(dom: &Dom, id: usize, name: &str) -> Result<Format, Error> {
    // the lookup `variants[name]` finds `Object` and comparing it throws, whatever else matches.
    if name == "constructor" {
        return Err(Error::ConstructorTag);
    }
    if dom.attr(id, "data-text-format") == Some("dataTable") {
        return Ok(Format::DataTable);
    }
    if dom.attr(id, "data-skip-in-text") == Some("true") {
        return Ok(Format::Skip);
    }
    Ok(match name {
        "a" => Format::Anchor,
        "article" | "aside" | "div" | "footer" | "form" | "header" | "main" | "nav" | "section" => {
            Format::Block { leading: 1, trailing: 1 }
        }
        "blockquote" => Format::Blockquote,
        "br" => Format::LineBreak,
        "h1" | "h2" | "h3" => Format::Heading { leading: 3 },
        "h4" | "h5" | "h6" => Format::Heading { leading: 2 },
        "hr" => Format::HorizontalLine,
        "img" => Format::Skip,
        "ol" => Format::OrderedList,
        "p" => Format::Paragraph,
        "pre" => Format::Pre,
        // the `table` format is a plain block, no table matches the deprecated `tables` option.
        "table" => Format::Block { leading: 2, trailing: 2 },
        "ul" => Format::UnorderedList,
        "wbr" => Format::Wbr,
        _ => Format::Inline,
    })
}

/// what is left to do, the walk runs on an explicit stack so deep documents cannot overflow ours.
enum Task {
    Node(usize),
    CloseBlock { trailing: usize, quote: bool },
    PushUppercase,
    PopTransform,
    EndAnchor { href: String, collected: usize },
    OpenListItem(String),
    CloseListItem,
    CloseList { trailing: usize },
    TableChild(usize),
    CloseTableRow,
    OpenTableCell,
    CloseTableCell { colspan: f64, rowspan: f64 },
    CloseTable,
}

struct Converter<'a> {
    dom: &'a Dom,
    builder: BlockTextBuilder,
}

impl Converter<'_> {
    fn walk(&mut self, nodes: &[usize]) -> Result<(), Error> {
        let mut tasks: Vec<Task> = nodes.iter().rev().map(|id| Task::Node(*id)).collect();
        while let Some(task) = tasks.pop() {
            match task {
                Task::Node(id) => self.node(id, &mut tasks)?,
                Task::CloseBlock { trailing, quote } => self.builder.close_block(trailing, quote),
                Task::PushUppercase => self.builder.push_word_transform(Transform::Uppercase),
                Task::PopTransform => self.builder.pop_word_transform(),
                Task::EndAnchor { href, collected } => {
                    self.builder.pop_word_transform();
                    let text = std::mem::take(&mut self.builder.collected[collected]);
                    // `hideLinkHrefIfSameAsText`, and `linkBrackets: false` leaves the href bare.
                    if href != text {
                        let inline = if text.is_empty() { href } else { format!(" {href}") };
                        self.builder.add_inline(&inline, true);
                    }
                }
                Task::OpenListItem(prefix) => self.builder.open_list_item(prefix),
                Task::CloseListItem => self.builder.close_list_item(),
                Task::CloseList { trailing } => self.builder.close_list(trailing),
                Task::TableChild(id) => self.table_child(id, &mut tasks),
                Task::CloseTableRow => self.builder.close_table_row(),
                Task::OpenTableCell => self.builder.open_table_cell(),
                Task::CloseTableCell { colspan, rowspan } => self.builder.close_table_cell(colspan, rowspan),
                Task::CloseTable => {
                    let rows = self.builder.take_table();
                    let output = table::table_to_string(rows)?;
                    self.builder.add_table_text(&output);
                }
            }
        }
        Ok(())
    }

    /// pushes `walk(children)` in front of `after`.
    fn children(&self, id: usize, tasks: &mut Vec<Task>, after: Task) {
        tasks.push(after);
        tasks.extend(self.dom.nodes[id].children.iter().rev().map(|child| Task::Node(*child)));
    }

    fn node(&mut self, id: usize, tasks: &mut Vec<Task>) -> Result<(), Error> {
        let dom = self.dom;
        let name = match &dom.nodes[id].data {
            NodeData::Text(text) => {
                self.builder.add_inline(text, false);
                return Ok(());
            }
            NodeData::Element { name, is_tag: true, .. } => name.as_str(),
            _ => return Ok(()),
        };
        match pick(dom, id, name)? {
            Format::Inline => tasks.extend(dom.nodes[id].children.iter().rev().map(|child| Task::Node(*child))),
            Format::Skip | Format::Wbr => {}
            Format::Block { leading, trailing } => {
                self.builder.open_block(leading, false);
                self.children(id, tasks, Task::CloseBlock { trailing, quote: false });
            }
            Format::Paragraph => {
                self.builder.open_block(2, false);
                self.children(id, tasks, Task::CloseBlock { trailing: 2, quote: false });
            }
            Format::Pre => {
                self.builder.open_block(2, true);
                self.children(id, tasks, Task::CloseBlock { trailing: 2, quote: false });
            }
            Format::Blockquote => {
                self.builder.open_block(2, false);
                self.children(id, tasks, Task::CloseBlock { trailing: 2, quote: true });
            }
            Format::Heading { leading } => {
                self.builder.open_block(leading, false);
                self.builder.push_word_transform(Transform::Uppercase);
                tasks.push(Task::CloseBlock { trailing: 2, quote: false });
                self.children(id, tasks, Task::PopTransform);
            }
            Format::HorizontalLine => {
                self.builder.open_block(2, false);
                self.builder.add_inline(&"-".repeat(40), false);
                self.builder.close_block(2, false);
            }
            Format::LineBreak => self.builder.add_line_break(),
            Format::Anchor => self.anchor(id, tasks),
            Format::OrderedList => self.ordered_list(id, tasks)?,
            Format::UnorderedList => self.list(id, tasks, || Ok(" * ".to_string()))?,
            Format::DataTable => {
                self.builder.open_table();
                tasks.push(Task::CloseTable);
                tasks.extend(dom.nodes[id].children.iter().rev().map(|child| Task::TableChild(*child)));
            }
        }
        Ok(())
    }

    /// `formatAnchor`.
    fn anchor(&mut self, id: usize, tasks: &mut Vec<Task>) {
        let href = self.dom.attr(id, "href").unwrap_or_default();
        let href = href.strip_prefix("mailto:").unwrap_or(href);
        // `noAnchorUrl` drops in page links.
        if href.is_empty() || href.starts_with('#') {
            tasks.extend(self.dom.nodes[id].children.iter().rev().map(|child| Task::Node(*child)));
            return;
        }
        let collected = self.builder.collected.len();
        self.builder.collected.push(String::new());
        self.builder.push_word_transform(Transform::Collect(collected));
        self.children(id, tasks, Task::EndAnchor { href: href.to_string(), collected });
    }

    /// `formatOrderedList`.
    fn ordered_list(&mut self, id: usize, tasks: &mut Vec<Task>) -> Result<(), Error> {
        let dom = self.dom;
        let start = dom.attr(id, "start").filter(|start| !start.is_empty()).unwrap_or("1");
        let mut next_index = to_number(start);
        let kind = dom.attr(id, "type").unwrap_or("1");
        self.list(id, tasks, || {
            let index = next_index;
            next_index += 1.0;
            let marker = match kind {
                "a" => letter_sequence(index, b'a'),
                "A" => letter_sequence(index, b'A'),
                "i" => roman(index)?.to_lowercase(),
                "I" => roman(index)?,
                _ => number_to_string(index),
            };
            Ok(format!(" {marker}. "))
        })
    }

    /// `formatList`.
    fn list(
        &mut self,
        id: usize,
        tasks: &mut Vec<Task>,
        mut next_prefix: impl FnMut() -> Result<String, Error>,
    ) -> Result<(), Error> {
        let dom = self.dom;
        let is_nested = dom.nodes[id].parent.and_then(|parent| dom.name(parent)) == Some("li");
        let mut max_prefix_length = 0;
        let mut items = Vec::new();
        for &child in &dom.nodes[id].children {
            if let NodeData::Text(text) = &dom.nodes[child].data
                && text.chars().all(is_js_whitespace)
            {
                continue;
            }
            let prefix = if dom.name(child) == Some("li") {
                let prefix = next_prefix()?;
                let prefix = if is_nested { prefix.trim_start_matches(is_js_whitespace).to_string() } else { prefix };
                max_prefix_length = max_prefix_length.max(len16(&prefix));
                prefix
            } else {
                String::new()
            };
            items.push((child, prefix));
        }
        if items.is_empty() {
            return Ok(());
        }
        self.builder.open_list(max_prefix_length, if is_nested { 1 } else { 2 });
        tasks.push(Task::CloseList { trailing: if is_nested { 1 } else { 2 } });
        for (child, prefix) in items.into_iter().rev() {
            tasks.push(Task::CloseListItem);
            tasks.push(Task::Node(child));
            tasks.push(Task::OpenListItem(prefix));
        }
        Ok(())
    }

    /// `walkTable` inside `formatDataTable`.
    fn table_child(&mut self, id: usize, tasks: &mut Vec<Task>) {
        let dom = self.dom;
        let Some(name) = dom.name(id) else { return };
        if !matches!(dom.nodes[id].data, NodeData::Element { is_tag: true, .. }) {
            return;
        }
        match name {
            "thead" | "tbody" | "tfoot" | "center" => {
                tasks.extend(dom.nodes[id].children.iter().rev().map(|child| Task::TableChild(*child)));
            }
            "tr" => {
                self.builder.open_table_row();
                tasks.push(Task::CloseTableRow);
                for &cell in dom.nodes[id].children.iter().rev() {
                    let header = match dom.nodes[cell].data {
                        NodeData::Element { ref name, is_tag: true, .. } if name == "th" => true,
                        NodeData::Element { ref name, is_tag: true, .. } if name == "td" => false,
                        _ => continue,
                    };
                    // `+attribs.colspan || 1`.
                    let span = |key| {
                        let value = dom.attr(cell, key).map_or(f64::NAN, to_number);
                        if value.is_nan() || value == 0.0 { 1.0 } else { value }
                    };
                    if header {
                        tasks.push(Task::PopTransform);
                    }
                    tasks.push(Task::CloseTableCell { colspan: span("colspan"), rowspan: span("rowspan") });
                    tasks.extend(dom.nodes[cell].children.iter().rev().map(|child| Task::Node(*child)));
                    tasks.push(Task::OpenTableCell);
                    if header {
                        tasks.push(Task::PushUppercase);
                    }
                }
            }
            _ => {}
        }
    }
}

/// `numberToLetterSequence`, javascript arithmetic included for starts that are not positive integers.
fn letter_sequence(mut num: f64, base_char: u8) -> String {
    let mut digits = Vec::new();
    loop {
        num -= 1.0;
        digits.push(num % 26.0);
        num = f64::from(to_int32(num / 26.0));
        if num <= 0.0 {
            break;
        }
    }
    digits.iter().rev().map(|n| from_char_code(to_uint16(f64::from(base_char) + n))).collect()
}

/// `numberToRoman` over the characters of `String(num)`, `undefined` and `NaN` concatenations included.
fn roman(num: f64) -> Result<String, Error> {
    const I: [&str; 4] = ["I", "X", "C", "M"];
    const V: [&str; 3] = ["V", "L", "D"];
    let concat = |a: Option<&str>, b: Option<&str>| match (a, b) {
        (None, None) => "NaN".to_string(),
        (a, b) => format!("{}{}", a.unwrap_or("undefined"), b.unwrap_or("undefined")),
    };
    let digits: Vec<Option<u32>> = number_to_string(num).chars().map(|c| c.to_digit(10)).collect();
    let mut parts = Vec::new();
    for (i, v) in digits.into_iter().rev().enumerate() {
        let part = match v {
            Some(v) if v % 5 < 4 => {
                let repeated = I.get(i).ok_or(Error::RomanNumeral)?.repeat((v % 5) as usize);
                let left = if v < 5 { Some("") } else { V.get(i).copied() };
                concat(left, Some(&repeated))
            }
            Some(v) if v < 5 => concat(I.get(i).copied(), V.get(i).copied()),
            _ => concat(I.get(i).copied(), I.get(i + 1).copied()),
        };
        parts.push(part);
    }
    parts.reverse();
    Ok(parts.concat())
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    /// `tests/html_to_text.json` holds what gallery's own `toPlainText` returns for each html, or the error it throws.
    #[test]
    fn matches_gallery() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("../../tests/html_to_text.json")).expect("fixture");
        let mut failures = Vec::new();
        for case in &cases {
            let html = case["html"].as_str().expect("html");
            let got = html_to_text(html);
            let ok = match (&got, case["text"].as_str()) {
                (Ok(text), Some(expected)) => text == expected,
                (Err(_), None) => true,
                _ => false,
            };
            if !ok {
                failures
                    .push(format!("html: {html:?}\nwant: {:?}\ngot:  {got:?}", case.get("text").or(case.get("error"))));
            }
        }
        assert!(failures.is_empty(), "{} of {} differ\n\n{}", failures.len(), cases.len(), failures.join("\n\n"));
    }
}
