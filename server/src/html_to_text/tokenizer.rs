//! htmlparser2 8.0.2's `Tokenizer`, html mode with entity decoding, over the bytes of the input.
//!
//! the tokenizer only ever compares ascii, so walking utf-8 bytes takes the same decisions as walking utf-16 units.

use super::entities::{HTML_DECODE_TREE, VALUE_LENGTH, determine_branch, from_code_point, replace_code_point};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Text,
    BeforeTagName,
    InTagName,
    InSelfClosingTag,
    BeforeClosingTagName,
    InClosingTagName,
    AfterClosingTagName,
    BeforeAttributeName,
    InAttributeName,
    AfterAttributeName,
    BeforeAttributeValue,
    InAttributeValueDq,
    InAttributeValueSq,
    InAttributeValueNq,
    BeforeDeclaration,
    InDeclaration,
    InProcessingInstruction,
    BeforeComment,
    CdataSequence,
    InSpecialComment,
    InCommentLike,
    BeforeSpecialS,
    SpecialStartSequence,
    InSpecialTag,
    BeforeEntity,
    BeforeNumericEntity,
    InNamedEntity,
    InNumericEntity,
    InHexEntity,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum QuoteType {
    NoValue,
    Unquoted,
    Single,
    Double,
}

const CDATA: &[u8] = b"CDATA[";
const CDATA_END: &[u8] = b"]]>";
const COMMENT_END: &[u8] = b"-->";
const SCRIPT_END: &[u8] = b"</script";
const STYLE_END: &[u8] = b"</style";
const TITLE_END: &[u8] = b"</title";

/// the events the parser receives, `start` may be -1 like in htmlparser2.
pub trait Callbacks {
    fn on_text(&mut self, start: isize, end: usize);
    fn on_text_entity(&mut self, value: &str);
    fn on_attrib_data(&mut self, start: isize, end: usize);
    fn on_attrib_entity(&mut self, value: &str);
    fn on_attrib_end(&mut self, quote: QuoteType);
    fn on_attrib_name(&mut self, start: isize, end: usize);
    fn on_open_tag_name(&mut self, start: isize, end: usize);
    fn on_open_tag_end(&mut self);
    fn on_self_closing_tag(&mut self);
    fn on_close_tag(&mut self, start: isize, end: usize);
    fn on_declaration(&mut self, start: isize, end: usize);
    fn on_processing_instruction(&mut self, start: isize, end: usize);
    fn on_comment(&mut self, start: isize, end: usize, offset: usize);
    fn on_cdata(&mut self, start: isize, end: usize, offset: usize);
    fn on_end(&mut self);
}

fn is_whitespace(c: u8) -> bool {
    matches!(c, b' ' | b'\n' | b'\t' | 0x0c | b'\r')
}

fn is_end_of_tag_section(c: u8) -> bool {
    c == b'/' || c == b'>' || is_whitespace(c)
}

fn is_hex_digit(c: u8) -> bool {
    matches!(c, b'A'..=b'F' | b'a'..=b'f')
}

pub struct Tokenizer<'a> {
    buffer: &'a [u8],
    state: State,
    section_start: isize,
    index: usize,
    base_state: State,
    is_special: bool,
    current_sequence: &'static [u8],
    sequence_index: usize,
    trie_index: i64,
    trie_current: u16,
    entity_result: i64,
    entity_excess: usize,
    // numeric entities saturate, anything past the unicode range decodes to U+FFFD anyway.
    numeric_result: u64,
}

impl<'a> Tokenizer<'a> {
    pub fn new(buffer: &'a str) -> Self {
        Self {
            buffer: buffer.as_bytes(),
            state: State::Text,
            section_start: 0,
            index: 0,
            base_state: State::Text,
            is_special: false,
            current_sequence: &[],
            sequence_index: 0,
            trie_index: 0,
            trie_current: 0,
            entity_result: 0,
            entity_excess: 0,
            numeric_result: 0,
        }
    }

    /// `write` then `end` of a whole document.
    pub fn run(&mut self, cbs: &mut impl Callbacks) {
        if !self.buffer.is_empty() {
            self.parse(cbs);
        }
        self.finish(cbs);
    }

    fn state_text(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if c == b'<' {
            if self.index as isize > self.section_start {
                cbs.on_text(self.section_start, self.index);
            }
            self.state = State::BeforeTagName;
            self.section_start = self.index as isize;
        } else if c == b'&' {
            self.state = State::BeforeEntity;
        }
    }

    fn state_special_start_sequence(&mut self, c: u8, cbs: &mut impl Callbacks) {
        let is_end = self.sequence_index == self.current_sequence.len();
        let is_match =
            if is_end { is_end_of_tag_section(c) } else { (c | 0x20) == self.current_sequence[self.sequence_index] };
        if !is_match {
            self.is_special = false;
        } else if !is_end {
            self.sequence_index += 1;
            return;
        }
        self.sequence_index = 0;
        self.state = State::InTagName;
        self.state_in_tag_name(c, cbs);
    }

    fn state_in_special_tag(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if self.sequence_index == self.current_sequence.len() {
            if c == b'>' || is_whitespace(c) {
                let end_of_text = self.index - self.current_sequence.len();
                if self.section_start < end_of_text as isize {
                    cbs.on_text(self.section_start, end_of_text);
                }
                self.is_special = false;
                self.section_start = end_of_text as isize + 2;
                self.state_in_closing_tag_name(c, cbs);
                return;
            }
            self.sequence_index = 0;
        }
        if (c | 0x20) == self.current_sequence[self.sequence_index] {
            self.sequence_index += 1;
        } else if self.sequence_index == 0 {
            if self.current_sequence == TITLE_END {
                if c == b'&' {
                    self.state = State::BeforeEntity;
                }
            } else if self.fast_forward_to(b'<') {
                self.sequence_index = 1;
            }
        } else {
            self.sequence_index = usize::from(c == b'<');
        }
    }

    fn state_cdata_sequence(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if c == CDATA[self.sequence_index] {
            self.sequence_index += 1;
            if self.sequence_index == CDATA.len() {
                self.state = State::InCommentLike;
                self.current_sequence = CDATA_END;
                self.sequence_index = 0;
                self.section_start = self.index as isize + 1;
            }
        } else {
            self.sequence_index = 0;
            self.state = State::InDeclaration;
            self.state_in_declaration(c, cbs);
        }
    }

    fn fast_forward_to(&mut self, c: u8) -> bool {
        loop {
            self.index += 1;
            if self.index >= self.buffer.len() {
                break;
            }
            if self.buffer[self.index] == c {
                return true;
            }
        }
        self.index = self.buffer.len() - 1;
        false
    }

    fn state_in_comment_like(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if c == self.current_sequence[self.sequence_index] {
            self.sequence_index += 1;
            if self.sequence_index == self.current_sequence.len() {
                if self.current_sequence == CDATA_END {
                    cbs.on_cdata(self.section_start, self.index, 2);
                } else {
                    cbs.on_comment(self.section_start, self.index, 2);
                }
                self.sequence_index = 0;
                self.section_start = self.index as isize + 1;
                self.state = State::Text;
            }
        } else if self.sequence_index == 0 {
            if self.fast_forward_to(self.current_sequence[0]) {
                self.sequence_index = 1;
            }
        } else if c != self.current_sequence[self.sequence_index - 1] {
            self.sequence_index = 0;
        }
    }

    fn start_special(&mut self, sequence: &'static [u8], offset: usize) {
        self.is_special = true;
        self.current_sequence = sequence;
        self.sequence_index = offset;
        self.state = State::SpecialStartSequence;
    }

    fn state_before_tag_name(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if c == b'!' {
            self.state = State::BeforeDeclaration;
            self.section_start = self.index as isize + 1;
        } else if c == b'?' {
            self.state = State::InProcessingInstruction;
            self.section_start = self.index as isize + 1;
        } else if c.is_ascii_alphabetic() {
            let lower = c | 0x20;
            self.section_start = self.index as isize;
            if lower == TITLE_END[2] {
                self.start_special(TITLE_END, 3);
            } else {
                self.state = if lower == SCRIPT_END[2] { State::BeforeSpecialS } else { State::InTagName };
            }
        } else if c == b'/' {
            self.state = State::BeforeClosingTagName;
        } else {
            self.state = State::Text;
            self.state_text(c, cbs);
        }
    }

    fn state_in_tag_name(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if is_end_of_tag_section(c) {
            cbs.on_open_tag_name(self.section_start, self.index);
            self.section_start = -1;
            self.state = State::BeforeAttributeName;
            self.state_before_attribute_name(c, cbs);
        }
    }

    fn state_before_closing_tag_name(&mut self, c: u8) {
        if c == b'>' {
            self.state = State::Text;
        } else if !is_whitespace(c) {
            self.state = if c.is_ascii_alphabetic() { State::InClosingTagName } else { State::InSpecialComment };
            self.section_start = self.index as isize;
        }
    }

    fn state_in_closing_tag_name(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if c == b'>' || is_whitespace(c) {
            cbs.on_close_tag(self.section_start, self.index);
            self.section_start = -1;
            self.state = State::AfterClosingTagName;
            self.state_after_closing_tag_name(c);
        }
    }

    fn state_after_closing_tag_name(&mut self, c: u8) {
        if c == b'>' || self.fast_forward_to(b'>') {
            self.state = State::Text;
            self.base_state = State::Text;
            self.section_start = self.index as isize + 1;
        }
    }

    fn state_before_attribute_name(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if c == b'>' {
            cbs.on_open_tag_end();
            if self.is_special {
                self.state = State::InSpecialTag;
                self.sequence_index = 0;
            } else {
                self.state = State::Text;
            }
            self.base_state = self.state;
            self.section_start = self.index as isize + 1;
        } else if c == b'/' {
            self.state = State::InSelfClosingTag;
        } else if !is_whitespace(c) {
            self.state = State::InAttributeName;
            self.section_start = self.index as isize;
        }
    }

    fn state_in_self_closing_tag(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if c == b'>' {
            cbs.on_self_closing_tag();
            self.state = State::Text;
            self.base_state = State::Text;
            self.section_start = self.index as isize + 1;
            self.is_special = false;
        } else if !is_whitespace(c) {
            self.state = State::BeforeAttributeName;
            self.state_before_attribute_name(c, cbs);
        }
    }

    fn state_in_attribute_name(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if c == b'=' || is_end_of_tag_section(c) {
            cbs.on_attrib_name(self.section_start, self.index);
            self.section_start = -1;
            self.state = State::AfterAttributeName;
            self.state_after_attribute_name(c, cbs);
        }
    }

    fn state_after_attribute_name(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if c == b'=' {
            self.state = State::BeforeAttributeValue;
        } else if c == b'/' || c == b'>' {
            cbs.on_attrib_end(QuoteType::NoValue);
            self.state = State::BeforeAttributeName;
            self.state_before_attribute_name(c, cbs);
        } else if !is_whitespace(c) {
            cbs.on_attrib_end(QuoteType::NoValue);
            self.state = State::InAttributeName;
            self.section_start = self.index as isize;
        }
    }

    fn state_before_attribute_value(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if c == b'"' {
            self.state = State::InAttributeValueDq;
            self.section_start = self.index as isize + 1;
        } else if c == b'\'' {
            self.state = State::InAttributeValueSq;
            self.section_start = self.index as isize + 1;
        } else if !is_whitespace(c) {
            self.section_start = self.index as isize;
            self.state = State::InAttributeValueNq;
            self.state_in_attribute_value_no_quotes(c, cbs);
        }
    }

    fn handle_in_attribute_value(&mut self, c: u8, quote: u8, cbs: &mut impl Callbacks) {
        if c == quote {
            cbs.on_attrib_data(self.section_start, self.index);
            self.section_start = -1;
            cbs.on_attrib_end(if quote == b'"' { QuoteType::Double } else { QuoteType::Single });
            self.state = State::BeforeAttributeName;
        } else if c == b'&' {
            self.base_state = self.state;
            self.state = State::BeforeEntity;
        }
    }

    fn state_in_attribute_value_no_quotes(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if is_whitespace(c) || c == b'>' {
            cbs.on_attrib_data(self.section_start, self.index);
            self.section_start = -1;
            cbs.on_attrib_end(QuoteType::Unquoted);
            self.state = State::BeforeAttributeName;
            self.state_before_attribute_name(c, cbs);
        } else if c == b'&' {
            self.base_state = self.state;
            self.state = State::BeforeEntity;
        }
    }

    fn state_before_declaration(&mut self, c: u8) {
        if c == b'[' {
            self.state = State::CdataSequence;
            self.sequence_index = 0;
        } else {
            self.state = if c == b'-' { State::BeforeComment } else { State::InDeclaration };
        }
    }

    fn state_in_declaration(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if c == b'>' || self.fast_forward_to(b'>') {
            cbs.on_declaration(self.section_start, self.index);
            self.state = State::Text;
            self.section_start = self.index as isize + 1;
        }
    }

    fn state_in_processing_instruction(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if c == b'>' || self.fast_forward_to(b'>') {
            cbs.on_processing_instruction(self.section_start, self.index);
            self.state = State::Text;
            self.section_start = self.index as isize + 1;
        }
    }

    fn state_before_comment(&mut self, c: u8) {
        if c == b'-' {
            self.state = State::InCommentLike;
            self.current_sequence = COMMENT_END;
            // short comments like `<!-->` end right away.
            self.sequence_index = 2;
            self.section_start = self.index as isize + 1;
        } else {
            self.state = State::InDeclaration;
        }
    }

    fn state_in_special_comment(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if c == b'>' || self.fast_forward_to(b'>') {
            cbs.on_comment(self.section_start, self.index, 0);
            self.state = State::Text;
            self.section_start = self.index as isize + 1;
        }
    }

    fn state_before_special_s(&mut self, c: u8, cbs: &mut impl Callbacks) {
        let lower = c | 0x20;
        if lower == SCRIPT_END[3] {
            self.start_special(SCRIPT_END, 4);
        } else if lower == STYLE_END[3] {
            self.start_special(STYLE_END, 4);
        } else {
            self.state = State::InTagName;
            self.state_in_tag_name(c, cbs);
        }
    }

    fn state_before_entity(&mut self, c: u8, cbs: &mut impl Callbacks) {
        self.entity_excess = 1;
        self.entity_result = 0;
        self.numeric_result = 0;
        // a second `&` keeps waiting for the entity.
        if c == b'#' {
            self.state = State::BeforeNumericEntity;
        } else if c != b'&' {
            self.trie_index = 0;
            self.trie_current = HTML_DECODE_TREE[0];
            self.state = State::InNamedEntity;
            self.state_in_named_entity(c, cbs);
        }
    }

    fn state_in_named_entity(&mut self, c: u8, cbs: &mut impl Callbacks) {
        let tree = &*HTML_DECODE_TREE;
        self.entity_excess += 1;
        // the trie only holds ascii, other bytes never branch.
        self.trie_index = if c < 0x80 { determine_branch(tree, self.trie_current, self.trie_index + 1, c) } else { -1 };
        if self.trie_index < 0 {
            self.emit_named_entity(cbs);
            self.index -= 1;
            return;
        }
        self.trie_current = tree[self.trie_index as usize];
        let masked = self.trie_current & VALUE_LENGTH;
        if masked != 0 {
            let value_length = i64::from(masked >> 14) - 1;
            if !self.allow_legacy_entity() && c != b';' {
                self.trie_index += value_length;
            } else {
                let entity_start = self.index + 1 - self.entity_excess;
                if entity_start as isize > self.section_start {
                    self.emit_partial(self.section_start, entity_start, cbs);
                }
                self.entity_result = self.trie_index;
                self.trie_index += value_length;
                self.entity_excess = 0;
                self.section_start = self.index as isize + 1;
                if value_length == 0 {
                    self.emit_named_entity(cbs);
                }
            }
        }
    }

    fn emit_named_entity(&mut self, cbs: &mut impl Callbacks) {
        self.state = self.base_state;
        if self.entity_result == 0 {
            return;
        }
        let tree = &*HTML_DECODE_TREE;
        let result = self.entity_result as usize;
        // multi unit values are utf-16, astral entities come as a surrogate pair.
        let units: Vec<u16> = match (tree[result] & VALUE_LENGTH) >> 14 {
            1 => vec![tree[result] & !VALUE_LENGTH],
            2 => vec![tree[result + 1]],
            3 => vec![tree[result + 1], tree[result + 2]],
            _ => return,
        };
        self.emit_value(&String::from_utf16_lossy(&units), cbs);
    }

    fn state_before_numeric_entity(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if (c | 0x20) == b'x' {
            self.entity_excess += 1;
            self.state = State::InHexEntity;
        } else {
            self.state = State::InNumericEntity;
            self.state_in_numeric_entity(c, cbs);
        }
    }

    fn emit_numeric_entity(&mut self, strict: bool, cbs: &mut impl Callbacks) {
        let entity_start = self.index as isize - self.entity_excess as isize - 1;
        let number_start = entity_start + 2 + isize::from(self.state == State::InHexEntity);
        if number_start != self.index as isize {
            if entity_start > self.section_start {
                self.emit_partial(self.section_start, entity_start as usize, cbs);
            }
            self.section_start = self.index as isize + isize::from(strict);
            let value = from_code_point(replace_code_point(self.numeric_result));
            self.emit_value(value.encode_utf8(&mut [0; 4]), cbs);
        }
        self.state = self.base_state;
    }

    fn push_digit(&mut self, base: u64, digit: u64) {
        self.numeric_result = self.numeric_result.saturating_mul(base).saturating_add(digit).min(u64::from(u32::MAX));
        self.entity_excess += 1;
    }

    fn state_in_numeric_entity(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if c == b';' {
            self.emit_numeric_entity(true, cbs);
        } else if c.is_ascii_digit() {
            self.push_digit(10, u64::from(c - b'0'));
        } else {
            if self.allow_legacy_entity() {
                self.emit_numeric_entity(false, cbs);
            } else {
                self.state = self.base_state;
            }
            self.index -= 1;
        }
    }

    fn state_in_hex_entity(&mut self, c: u8, cbs: &mut impl Callbacks) {
        if c == b';' {
            self.emit_numeric_entity(true, cbs);
        } else if c.is_ascii_digit() {
            self.push_digit(16, u64::from(c - b'0'));
        } else if is_hex_digit(c) {
            self.push_digit(16, u64::from((c | 0x20) - b'a' + 10));
        } else {
            if self.allow_legacy_entity() {
                self.emit_numeric_entity(false, cbs);
            } else {
                self.state = self.base_state;
            }
            self.index -= 1;
        }
    }

    fn allow_legacy_entity(&self) -> bool {
        self.base_state == State::Text || self.base_state == State::InSpecialTag
    }

    fn cleanup(&mut self, cbs: &mut impl Callbacks) {
        if self.section_start != self.index as isize {
            if self.state == State::Text || (self.state == State::InSpecialTag && self.sequence_index == 0) {
                cbs.on_text(self.section_start, self.index);
                self.section_start = self.index as isize;
            } else if matches!(
                self.state,
                State::InAttributeValueDq | State::InAttributeValueSq | State::InAttributeValueNq
            ) {
                cbs.on_attrib_data(self.section_start, self.index);
                self.section_start = self.index as isize;
            }
        }
    }

    fn parse(&mut self, cbs: &mut impl Callbacks) {
        while self.index < self.buffer.len() {
            let c = self.buffer[self.index];
            match self.state {
                State::Text => self.state_text(c, cbs),
                State::SpecialStartSequence => self.state_special_start_sequence(c, cbs),
                State::InSpecialTag => self.state_in_special_tag(c, cbs),
                State::CdataSequence => self.state_cdata_sequence(c, cbs),
                State::InAttributeValueDq => self.handle_in_attribute_value(c, b'"', cbs),
                State::InAttributeName => self.state_in_attribute_name(c, cbs),
                State::InCommentLike => self.state_in_comment_like(c, cbs),
                State::InSpecialComment => self.state_in_special_comment(c, cbs),
                State::BeforeAttributeName => self.state_before_attribute_name(c, cbs),
                State::InTagName => self.state_in_tag_name(c, cbs),
                State::InClosingTagName => self.state_in_closing_tag_name(c, cbs),
                State::BeforeTagName => self.state_before_tag_name(c, cbs),
                State::AfterAttributeName => self.state_after_attribute_name(c, cbs),
                State::InAttributeValueSq => self.handle_in_attribute_value(c, b'\'', cbs),
                State::BeforeAttributeValue => self.state_before_attribute_value(c, cbs),
                State::BeforeClosingTagName => self.state_before_closing_tag_name(c),
                State::AfterClosingTagName => self.state_after_closing_tag_name(c),
                State::BeforeSpecialS => self.state_before_special_s(c, cbs),
                State::InAttributeValueNq => self.state_in_attribute_value_no_quotes(c, cbs),
                State::InSelfClosingTag => self.state_in_self_closing_tag(c, cbs),
                State::InDeclaration => self.state_in_declaration(c, cbs),
                State::BeforeDeclaration => self.state_before_declaration(c),
                State::BeforeComment => self.state_before_comment(c),
                State::InProcessingInstruction => self.state_in_processing_instruction(c, cbs),
                State::InNamedEntity => self.state_in_named_entity(c, cbs),
                State::BeforeEntity => self.state_before_entity(c, cbs),
                State::InHexEntity => self.state_in_hex_entity(c, cbs),
                State::InNumericEntity => self.state_in_numeric_entity(c, cbs),
                State::BeforeNumericEntity => self.state_before_numeric_entity(c, cbs),
            }
            self.index += 1;
        }
        self.cleanup(cbs);
    }

    fn finish(&mut self, cbs: &mut impl Callbacks) {
        if self.state == State::InNamedEntity {
            self.emit_named_entity(cbs);
        }
        if self.section_start < self.index as isize {
            self.handle_trailing_data(cbs);
        }
        cbs.on_end();
    }

    fn handle_trailing_data(&mut self, cbs: &mut impl Callbacks) {
        let end = self.buffer.len();
        match self.state {
            State::InCommentLike => {
                if self.current_sequence == CDATA_END {
                    cbs.on_cdata(self.section_start, end, 0);
                } else {
                    cbs.on_comment(self.section_start, end, 0);
                }
            }
            State::InNumericEntity | State::InHexEntity if self.allow_legacy_entity() => {
                self.emit_numeric_entity(false, cbs);
            }
            // an unfinished tag is dropped.
            State::InTagName
            | State::BeforeAttributeName
            | State::BeforeAttributeValue
            | State::AfterAttributeName
            | State::InAttributeName
            | State::InAttributeValueSq
            | State::InAttributeValueDq
            | State::InAttributeValueNq
            | State::InClosingTagName => {}
            _ => cbs.on_text(self.section_start, end),
        }
    }

    fn emit_partial(&mut self, start: isize, end: usize, cbs: &mut impl Callbacks) {
        if self.base_state != State::Text && self.base_state != State::InSpecialTag {
            cbs.on_attrib_data(start, end);
        } else {
            cbs.on_text(start, end);
        }
    }

    fn emit_value(&mut self, value: &str, cbs: &mut impl Callbacks) {
        if self.base_state != State::Text && self.base_state != State::InSpecialTag {
            cbs.on_attrib_entity(value);
        } else {
            cbs.on_text_entity(value);
        }
    }
}
