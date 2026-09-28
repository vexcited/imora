//! html-to-text's `BlockTextBuilder`, `InlineTextBuilder` and `WhitespaceProcessor` with `wordwrap: false`.
//!
//! without a line length nothing ever wraps, so word break opportunities and no wrap flags change nothing.

use super::js::{len16, pad_end};

/// `whitespaceCharacters`, the default ` \t\r\n\f​`.
fn is_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n' | '\u{c}' | '\u{200b}')
}

fn contains_words(text: &str) -> bool {
    !text.chars().all(is_whitespace)
}

/// `trimCharacter`.
pub fn trim_character(text: &str, c: char) -> &str {
    text.trim_matches(c)
}

#[derive(Default)]
struct InlineTextBuilder {
    lines: Vec<Vec<String>>,
    next_line_words: Vec<String>,
    stashed_space: bool,
}

impl InlineTextBuilder {
    fn push_word(&mut self, word: String) {
        self.next_line_words.push(word);
    }

    fn concat_word(&mut self, word: String) {
        match self.next_line_words.pop() {
            Some(mut last) => {
                last.push_str(&word);
                self.next_line_words.push(last);
            }
            None => self.next_line_words.push(word),
        }
    }

    fn start_new_line(&mut self, n: usize) {
        self.lines.push(std::mem::take(&mut self.next_line_words));
        for _ in 1..n {
            self.lines.push(Vec::new());
        }
    }

    fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.next_line_words.is_empty()
    }

    fn clear(&mut self) {
        self.lines.clear();
        self.next_line_words.clear();
    }

    fn text(&self) -> String {
        let mut out = String::new();
        for (i, words) in self.lines.iter().chain(std::iter::once(&self.next_line_words)).enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(&words.join(" "));
        }
        out
    }
}

/// the state shared by blocks, lists, list items and table cells.
#[derive(Default)]
pub struct TextItem {
    inline: InlineTextBuilder,
    raw_text: String,
    stashed_line_breaks: usize,
    leading_line_breaks: usize,
    is_pre: bool,
}

impl TextItem {
    fn new(leading_line_breaks: usize, is_pre: bool) -> Self {
        Self { leading_line_breaks, is_pre, ..Default::default() }
    }

    /// `getText`.
    fn text(&self) -> String {
        if self.inline.is_empty() { self.raw_text.clone() } else { format!("{}{}", self.raw_text, self.inline.text()) }
    }

    /// `addText`.
    fn add_text(&mut self, text: &str, leading_line_breaks: usize, trailing_line_breaks: usize) {
        let parent_text = self.text();
        let line_breaks = self.stashed_line_breaks.max(leading_line_breaks);
        self.inline.clear();
        if parent_text.is_empty() {
            self.raw_text = text.to_string();
            self.leading_line_breaks = line_breaks;
        } else {
            self.raw_text = format!("{parent_text}{}{text}", "\n".repeat(line_breaks));
        }
        self.stashed_line_breaks = trailing_line_breaks;
    }
}

pub struct TableCell {
    pub colspan: f64,
    pub rowspan: f64,
    pub text: String,
}

enum StackItem {
    Block(TextItem),
    List { item: TextItem, max_prefix_length: usize },
    ListItem { item: TextItem, prefix: String },
    Table { rows: Vec<Vec<TableCell>>, is_pre: bool },
    TableRow { cells: Vec<TableCell>, is_pre: bool },
    TableCell(TextItem),
}

impl StackItem {
    fn text_item(&mut self) -> Option<&mut TextItem> {
        match self {
            Self::Block(item) | Self::List { item, .. } | Self::ListItem { item, .. } | Self::TableCell(item) => {
                Some(item)
            }
            Self::Table { .. } | Self::TableRow { .. } => None,
        }
    }

    fn is_pre(&self) -> bool {
        match self {
            Self::Block(item) | Self::List { item, .. } | Self::ListItem { item, .. } | Self::TableCell(item) => {
                item.is_pre
            }
            Self::Table { is_pre, .. } | Self::TableRow { is_pre, .. } => *is_pre,
        }
    }
}

/// a word transform, the top of the stack applies first.
pub enum Transform {
    Uppercase,
    /// an anchor recording the words of its text into `collected[index]`.
    Collect(usize),
}

pub struct BlockTextBuilder {
    stack: Vec<StackItem>,
    transforms: Vec<Transform>,
    pub collected: Vec<String>,
}

impl BlockTextBuilder {
    pub fn new() -> Self {
        Self { stack: vec![StackItem::Block(TextItem::new(1, false))], transforms: Vec::new(), collected: Vec::new() }
    }

    fn top(&mut self) -> &mut StackItem {
        self.stack.last_mut().expect("the root block stays on the stack")
    }

    fn parent_is_pre(&self) -> bool {
        self.stack.last().is_some_and(StackItem::is_pre)
    }

    pub fn push_word_transform(&mut self, transform: Transform) {
        self.transforms.push(transform);
    }

    pub fn pop_word_transform(&mut self) {
        self.transforms.pop();
    }

    fn transform(&mut self, word: &str) -> String {
        let mut word = word.to_string();
        for transform in self.transforms.iter().rev() {
            match transform {
                Transform::Uppercase => word = word.to_uppercase(),
                Transform::Collect(index) => self.collected[*index].push_str(&word),
            }
        }
        word
    }

    /// `addLineBreak`.
    pub fn add_line_break(&mut self) {
        let Some(item) = self.top().text_item() else { return };
        if item.is_pre {
            item.raw_text.push('\n');
        } else {
            item.inline.start_new_line(1);
        }
    }

    /// `addInline`, `no_word_transform` also skips anchors' text collection.
    pub fn add_inline(&mut self, text: &str, no_word_transform: bool) {
        let transform = !no_word_transform && !self.transforms.is_empty();
        let Some(item) = self.top().text_item() else { return };
        if item.is_pre {
            item.raw_text.push_str(text);
            return;
        }
        if text.is_empty() || (item.stashed_line_breaks != 0 && !contains_words(text)) {
            return;
        }
        if item.stashed_line_breaks != 0 {
            let breaks = item.stashed_line_breaks;
            item.inline.start_new_line(breaks);
        }
        // `shrinkWrapAdd`.
        let previously_stashed_space = item.inline.stashed_space;
        let mut words = text.split(is_whitespace).filter(|word| !word.is_empty()).peekable();
        let any_match = words.peek().is_some();
        let leading = text.starts_with(is_whitespace);
        let mut first = true;
        for word in words {
            let word = if transform { self.transform(word) } else { word.to_string() };
            let item = self.top().text_item().expect("checked above");
            if first && !(previously_stashed_space || leading) {
                item.inline.concat_word(word);
            } else {
                item.inline.push_word(word);
            }
            first = false;
        }
        let item = self.top().text_item().expect("checked above");
        item.inline.stashed_space = (previously_stashed_space && !any_match) || text.ends_with(is_whitespace);
        item.stashed_line_breaks = 0;
    }

    /// `openBlock`.
    pub fn open_block(&mut self, leading_line_breaks: usize, is_pre: bool) {
        let is_pre = is_pre || self.parent_is_pre();
        self.stack.push(StackItem::Block(TextItem::new(leading_line_breaks, is_pre)));
    }

    /// `closeBlock`, `quote` is the blockquote formatter's block transform.
    pub fn close_block(&mut self, trailing_line_breaks: usize, quote: bool) {
        let Some(StackItem::Block(block)) = self.stack.pop() else { unreachable!("blocks close in order") };
        let mut text = block.text();
        if quote {
            text =
                trim_character(&text, '\n').split('\n').map(|line| format!("> {line}")).collect::<Vec<_>>().join("\n");
        }
        let trailing = block.stashed_line_breaks.max(trailing_line_breaks);
        if let Some(parent) = self.top().text_item() {
            parent.add_text(&text, block.leading_line_breaks, trailing);
        }
    }

    /// `openList`, always left aligned with one line between rows.
    pub fn open_list(&mut self, max_prefix_length: usize, leading_line_breaks: usize) {
        let is_pre = self.parent_is_pre();
        self.stack.push(StackItem::List { item: TextItem::new(leading_line_breaks, is_pre), max_prefix_length });
    }

    /// `openListItem`.
    pub fn open_list_item(&mut self, prefix: String) {
        let is_pre = self.parent_is_pre();
        self.stack.push(StackItem::ListItem { item: TextItem::new(1, is_pre), prefix });
    }

    /// `closeListItem`.
    pub fn close_list_item(&mut self) {
        let Some(StackItem::ListItem { item, prefix }) = self.stack.pop() else {
            unreachable!("list items close in order")
        };
        let Some(StackItem::List { item: list, max_prefix_length }) = self.stack.last_mut() else {
            unreachable!("a list item lives in a list")
        };
        let prefix_length = len16(&prefix).max(*max_prefix_length);
        let spacing = format!("\n{}", " ".repeat(prefix_length));
        let text = format!("{}{}", pad_end(&prefix, prefix_length as f64), item.text().replace('\n', &spacing));
        list.add_text(&text, item.leading_line_breaks, item.stashed_line_breaks.max(1));
    }

    /// `closeList`.
    pub fn close_list(&mut self, trailing_line_breaks: usize) {
        let Some(StackItem::List { item: list, .. }) = self.stack.pop() else { unreachable!("lists close in order") };
        let text = list.text();
        if !text.is_empty()
            && let Some(parent) = self.top().text_item()
        {
            parent.add_text(&text, list.leading_line_breaks, trailing_line_breaks);
        }
    }

    pub fn open_table(&mut self) {
        let is_pre = self.parent_is_pre();
        self.stack.push(StackItem::Table { rows: Vec::new(), is_pre });
    }

    pub fn open_table_row(&mut self) {
        let is_pre = self.parent_is_pre();
        self.stack.push(StackItem::TableRow { cells: Vec::new(), is_pre });
    }

    pub fn open_table_cell(&mut self) {
        let is_pre = self.parent_is_pre();
        self.stack.push(StackItem::TableCell(TextItem::new(1, is_pre)));
    }

    pub fn close_table_cell(&mut self, colspan: f64, rowspan: f64) {
        let Some(StackItem::TableCell(cell)) = self.stack.pop() else { unreachable!("cells close in order") };
        let text = trim_character(&cell.text(), '\n').to_string();
        if let Some(StackItem::TableRow { cells, .. }) = self.stack.last_mut() {
            cells.push(TableCell { colspan, rowspan, text });
        }
    }

    pub fn close_table_row(&mut self) {
        let Some(StackItem::TableRow { cells, .. }) = self.stack.pop() else { unreachable!("rows close in order") };
        if let Some(StackItem::Table { rows, .. }) = self.stack.last_mut() {
            rows.push(cells);
        }
    }

    /// pops the table for `closeTable`, which renders it with `table::table_to_string`.
    pub fn take_table(&mut self) -> Vec<Vec<TableCell>> {
        let Some(StackItem::Table { rows, .. }) = self.stack.pop() else { unreachable!("tables close in order") };
        rows
    }

    /// the rest of `closeTable` with its default two line breaks around the table.
    pub fn add_table_text(&mut self, output: &str) {
        if !output.is_empty()
            && let Some(parent) = self.top().text_item()
        {
            parent.add_text(output, 2, 2);
        }
    }

    pub fn text(&self) -> String {
        match &self.stack[0] {
            StackItem::Block(item) => item.text(),
            _ => String::new(),
        }
    }
}
