//! htmlparser2 8.0.2's `Parser` in html mode, feeding domhandler 5's `DomHandler` like `parseDocument` does.

use super::tokenizer::{Callbacks, QuoteType, Tokenizer};

pub enum NodeData {
    Document,
    /// `is_tag` is false for `script` and `style`, whose domhandler type is not `tag`.
    Element {
        name: String,
        attribs: Vec<(String, String)>,
        is_tag: bool,
    },
    Text(String),
    Comment(String),
    /// declarations and processing instructions.
    Directive,
}

pub struct Node {
    pub data: NodeData,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
}

/// the parsed document, node 0 is the root.
pub struct Dom {
    pub nodes: Vec<Node>,
}

impl Dom {
    pub fn name(&self, id: usize) -> Option<&str> {
        match &self.nodes[id].data {
            NodeData::Element { name, .. } => Some(name),
            _ => None,
        }
    }

    pub fn attr(&self, id: usize, key: &str) -> Option<&str> {
        match &self.nodes[id].data {
            NodeData::Element { attribs, .. } => attribs.iter().find(|(name, _)| name == key).map(|(_, v)| v.as_str()),
            _ => None,
        }
    }
}

/// `parseDocument(html, { decodeEntities: true })`.
pub fn parse_document(html: &str) -> Dom {
    let mut parser = Parser {
        input: html,
        dom: Dom { nodes: vec![Node { data: NodeData::Document, parent: None, children: Vec::new() }] },
        tag_stack: vec![0],
        last_node: None,
        tagname: String::new(),
        attribname: String::new(),
        attribvalue: String::new(),
        attribs: None,
        stack: Vec::new(),
        foreign_context: Vec::new(),
    };
    Tokenizer::new(html).run(&mut parser);
    parser.dom
}

fn implies_close(name: &str) -> &'static [&'static str] {
    const P: &[&str] = &["p"];
    const FORM: &[&str] = &["input", "option", "optgroup", "select", "button", "datalist", "textarea"];
    match name {
        "tr" => &["tr", "th", "td"],
        "th" => &["th"],
        "td" => &["thead", "th", "td"],
        "body" => &["head", "link", "script"],
        "li" => &["li"],
        "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => P,
        "select" | "input" | "output" | "button" | "datalist" | "textarea" => FORM,
        "option" => &["option"],
        "optgroup" => &["optgroup", "option"],
        "dd" | "dt" => &["dd", "dt"],
        "address" | "article" | "aside" | "blockquote" | "details" | "div" | "dl" | "fieldset" | "figcaption"
        | "figure" | "footer" | "form" | "header" | "hr" | "main" | "nav" | "ol" | "pre" | "section" | "table"
        | "ul" => P,
        "rt" | "rp" => &["rt", "rp"],
        "tbody" | "tfoot" => &["thead", "tbody"],
        _ => &[],
    }
}

fn is_void(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "basefont"
            | "br"
            | "col"
            | "command"
            | "embed"
            | "frame"
            | "hr"
            | "img"
            | "input"
            | "isindex"
            | "keygen"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn is_foreign_context(name: &str) -> bool {
    matches!(name, "math" | "svg")
}

fn is_html_integration(name: &str) -> bool {
    matches!(name, "mi" | "mo" | "mn" | "ms" | "mtext" | "annotation-xml" | "foreignobject" | "desc" | "title")
}

struct Parser<'a> {
    input: &'a str,
    dom: Dom,
    // domhandler's state.
    tag_stack: Vec<usize>,
    last_node: Option<usize>,
    // htmlparser2's state.
    tagname: String,
    attribname: String,
    attribvalue: String,
    attribs: Option<Vec<(String, String)>>,
    stack: Vec<String>,
    foreign_context: Vec<bool>,
}

impl Parser<'_> {
    /// `String.prototype.slice`, the tokenizer only passes -1 as a negative start.
    fn slice(&self, start: isize, end: usize) -> String {
        if start < 0 {
            // `slice(-1)` is the last utf-16 unit, half of an astral character is not representable.
            return match self.input[..end].chars().next_back() {
                Some(c) if c.len_utf16() == 1 => c.to_string(),
                Some(_) => "\u{fffd}".to_string(),
                None => String::new(),
            };
        }
        let start = start as usize;
        if end <= start {
            String::new()
        } else {
            // tokens end on ascii delimiters, so a slice nearly always lands on character boundaries.
            match self.input.get(start..end) {
                Some(slice) => slice.to_owned(),
                None => String::from_utf8_lossy(&self.input.as_bytes()[start..end]).into_owned(),
            }
        }
    }

    fn add_node(&mut self, data: NodeData) -> usize {
        let parent = *self.tag_stack.last().expect("the root stays on the stack");
        let id = self.dom.nodes.len();
        self.dom.nodes.push(Node { data, parent: Some(parent), children: Vec::new() });
        self.dom.nodes[parent].children.push(id);
        self.last_node = None;
        id
    }

    fn handler_text(&mut self, data: &str) {
        if let Some(last) = self.last_node
            && let NodeData::Text(text) = &mut self.dom.nodes[last].data
        {
            text.push_str(data);
            return;
        }
        let id = self.add_node(NodeData::Text(data.to_string()));
        self.last_node = Some(id);
    }

    fn handler_comment(&mut self, data: &str) {
        if let Some(last) = self.last_node
            && let NodeData::Comment(text) = &mut self.dom.nodes[last].data
        {
            text.push_str(data);
            return;
        }
        let id = self.add_node(NodeData::Comment(data.to_string()));
        self.last_node = Some(id);
    }

    fn handler_open_tag(&mut self, name: &str, attribs: Vec<(String, String)>) {
        let is_tag = name != "script" && name != "style";
        let id = self.add_node(NodeData::Element { name: name.to_string(), attribs, is_tag });
        self.tag_stack.push(id);
    }

    fn handler_close_tag(&mut self) {
        self.last_node = None;
        self.tag_stack.pop();
    }

    fn emit_open_tag(&mut self, name: String) {
        let closes = implies_close(&name);
        while let Some(top) = self.stack.last()
            && closes.contains(&top.as_str())
        {
            self.stack.pop();
            self.handler_close_tag();
        }
        if !is_void(&name) {
            self.stack.push(name.clone());
            if is_foreign_context(&name) {
                self.foreign_context.push(true);
            } else if is_html_integration(&name) {
                self.foreign_context.push(false);
            }
        }
        self.tagname = name;
        self.attribs = Some(Vec::new());
    }

    fn end_open_tag(&mut self) {
        let name = std::mem::take(&mut self.tagname);
        if let Some(attribs) = self.attribs.take() {
            self.handler_open_tag(&name, attribs);
        }
        if is_void(&name) {
            self.handler_close_tag();
        }
    }

    fn close_current_tag(&mut self) {
        let name = self.tagname.clone();
        self.end_open_tag();
        if self.stack.last() == Some(&name) {
            self.handler_close_tag();
            self.stack.pop();
        }
    }
}

impl Callbacks for Parser<'_> {
    fn on_text(&mut self, start: isize, end: usize) {
        let data = self.slice(start, end);
        self.handler_text(&data);
    }

    fn on_text_entity(&mut self, value: &str) {
        self.handler_text(value);
    }

    fn on_attrib_data(&mut self, start: isize, end: usize) {
        let data = self.slice(start, end);
        self.attribvalue.push_str(&data);
    }

    fn on_attrib_entity(&mut self, value: &str) {
        self.attribvalue.push_str(value);
    }

    fn on_attrib_end(&mut self, _quote: QuoteType) {
        let value = std::mem::take(&mut self.attribvalue);
        // `attribs.__proto__ = value` sets nothing on a plain object, and the first value of a name wins.
        if let Some(attribs) = &mut self.attribs
            && self.attribname != "__proto__"
            && !attribs.iter().any(|(name, _)| *name == self.attribname)
        {
            attribs.push((self.attribname.clone(), value));
        }
    }

    fn on_attrib_name(&mut self, start: isize, end: usize) {
        self.attribname = lowercase(self.slice(start, end));
    }

    fn on_open_tag_name(&mut self, start: isize, end: usize) {
        let name = lowercase(self.slice(start, end));
        self.emit_open_tag(name);
    }

    fn on_open_tag_end(&mut self) {
        self.end_open_tag();
    }

    fn on_self_closing_tag(&mut self) {
        // only foreign content like svg honours `/>`.
        if self.foreign_context.last() == Some(&true) {
            self.close_current_tag();
        } else {
            self.end_open_tag();
        }
    }

    fn on_close_tag(&mut self, start: isize, end: usize) {
        let name = lowercase(self.slice(start, end));
        if is_foreign_context(&name) || is_html_integration(&name) {
            self.foreign_context.pop();
        }
        if !is_void(&name) {
            if let Some(pos) = self.stack.iter().rposition(|open| *open == name) {
                for _ in pos..self.stack.len() {
                    self.stack.pop();
                    self.handler_close_tag();
                }
            } else if name == "p" {
                // a stray `</p>` is an empty paragraph.
                self.emit_open_tag(name);
                self.close_current_tag();
            }
        } else if name == "br" {
            self.handler_open_tag("br", Vec::new());
            self.handler_close_tag();
        }
    }

    fn on_declaration(&mut self, _start: isize, _end: usize) {
        self.add_node(NodeData::Directive);
    }

    fn on_processing_instruction(&mut self, _start: isize, _end: usize) {
        self.add_node(NodeData::Directive);
    }

    fn on_comment(&mut self, start: isize, end: usize, offset: usize) {
        let data = self.slice(start, end.saturating_sub(offset));
        self.handler_comment(&data);
        self.last_node = None;
    }

    fn on_cdata(&mut self, start: isize, end: usize, offset: usize) {
        // without `recognizeCDATA` a cdata section is a comment.
        let data = format!("[CDATA[{}]]", self.slice(start, end.saturating_sub(offset)));
        self.handler_comment(&data);
        self.last_node = None;
    }

    fn on_end(&mut self) {
        for _ in 0..self.stack.len() {
            self.handler_close_tag();
        }
    }
}

/// `toLowerCase`, without the unicode tables for the ascii names nearly every tag has.
fn lowercase(mut name: String) -> String {
    if name.is_ascii() {
        name.make_ascii_lowercase();
        name
    } else {
        name.to_lowercase()
    }
}
