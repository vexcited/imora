//! a backtracking matcher following ecma-262 for patterns without the u flag, so the regexes
//! ua-parser-js ships behave as in v8: utf-16 code units, ascii `\d` `\w` `\b`, annex b escapes,
//! `toUpperCase` case folding, captures reset on every repetition and empty repetitions rejected.

use std::{collections::HashMap, ops::Range, sync::LazyLock};

pub type Captures = Vec<Option<(usize, usize)>>;

pub struct Regex {
    alternatives: Vec<Vec<Node>>,
    captures: usize,
    icase: bool,
    global: bool,
    first: Option<Set>,
    /// literal strings one of which every match contains, ascii only, uppercase under the i flag.
    required: Option<Vec<memchr::memmem::Finder<'static>>>,
}

enum Node {
    Char(u16),
    Class(Class),
    Start,
    End,
    Boundary(bool),
    Backref(usize),
    Group(Option<usize>, Vec<Vec<Node>>),
    Look(bool, Vec<Vec<Node>>),
    Repeat(Box<Repeat>),
}

struct Repeat {
    node: Node,
    min: usize,
    max: Option<usize>,
    greedy: bool,
    captures: Range<usize>,
}

struct Class {
    negated: bool,
    items: Vec<Item>,
    ascii: Set,
}

const LINE_TERMINATORS: [Item; 3] = [Item::Range(0x0a, 0x0a), Item::Range(0x0d, 0x0d), Item::Range(0x2028, 0x2029)];

#[derive(Clone, Copy)]
enum Item {
    Range(u16, u16),
    Digit(bool),
    Word(bool),
    Space(bool),
}

/// possible code units, exact below 128 and a single flag above.
#[derive(Clone, Copy, Default)]
struct Set {
    ascii: u128,
    other: bool,
}

impl Set {
    fn contains(&self, unit: u16) -> bool {
        if unit < 128 { (self.ascii >> unit) & 1 == 1 } else { self.other }
    }

    fn union(self, other: Set) -> Set {
        Set { ascii: self.ascii | other.ascii, other: self.other || other.other }
    }
}

impl Regex {
    pub fn new(source: &str, flags: &str) -> Result<Regex, String> {
        let mut regex =
            Regex { alternatives: Vec::new(), captures: 0, icase: false, global: false, first: None, required: None };
        for flag in flags.chars() {
            match flag {
                'i' => regex.icase = true,
                'g' => regex.global = true,
                _ => return Err(format!("unsupported flag {flag}")),
            }
        }
        let mut parser = Parser {
            chars: source.chars().collect(),
            pos: 0,
            groups: 0,
            total_groups: count_groups(source),
            icase: regex.icase,
        };
        regex.alternatives = parser.disjunction()?;
        if parser.pos != parser.chars.len() {
            return Err("unmatched )".into());
        }
        regex.captures = parser.groups;
        let (first, nullable) = first_of_alternatives(&regex.alternatives, regex.icase);
        regex.first = first.filter(|_| !nullable);
        regex.required =
            required_of_alternatives(&regex.alternatives).filter(|set| set.iter().all(|l| l.len() >= 2)).map(|set| {
                set.into_iter()
                    .map(|l| {
                        memchr::memmem::Finder::new(&l.into_iter().map(|u| u as u8).collect::<Vec<u8>>()).into_owned()
                    })
                    .collect()
            });
        Ok(regex)
    }

    /// `RegExp.prototype.exec` from `start`, ignoring `lastIndex` bookkeeping.
    pub fn exec_at(&self, input: &[u16], start: usize) -> Option<Captures> {
        self.exec_input(&Input::new(input), start)
    }

    /// `exec_at` on an input whose byte views are ready, when many regexes run on one string.
    pub fn exec_input(&self, input: &Input, start: usize) -> Option<Captures> {
        if let Some(required) = &self.required {
            let bytes = if self.icase { &input.upper } else { &input.raw };
            let haystack = bytes.get(start..).unwrap_or_default();
            if !required.iter().any(|finder| finder.find(haystack).is_some()) {
                return None;
            }
        }
        let input = input.units;
        let matcher = Matcher { regex: self, input };
        let mut captures = vec![None; self.captures + 1];
        for from in start..=input.len() {
            if let Some(first) = &self.first
                && input.get(from).is_none_or(|&unit| !first.contains(unit))
            {
                continue;
            }
            captures.fill(None);
            let found =
                matcher.alternatives(&self.alternatives, None, &[], from, &mut captures, &mut |end, captures| {
                    captures[0] = Some((from, end));
                    true
                });
            if found {
                return Some(captures);
            }
        }
        None
    }

    pub fn exec(&self, input: &[u16]) -> Option<Captures> {
        self.exec_at(input, 0)
    }
}

/// a string and its bytes for the literal prefilter: ascii units as they are and uppercased, every
/// other unit as 0xff, which no ascii literal contains. ecma-262's `Canonicalize` never folds a
/// unit at or above 128 onto an ascii one, so the uppercased view answers the i flag exactly.
pub struct Input<'a> {
    units: &'a [u16],
    raw: Vec<u8>,
    upper: Vec<u8>,
}

impl<'a> Input<'a> {
    pub fn units(&self) -> &'a [u16] {
        self.units
    }

    pub fn new(units: &'a [u16]) -> Self {
        let raw: Vec<u8> = units.iter().map(|&u| if u < 128 { u as u8 } else { 0xff }).collect();
        let upper = raw.to_ascii_uppercase();
        Self { units, raw, upper }
    }
}

impl Regex {
    /// `String.prototype.replace` with a string replacement.
    pub fn replace(&self, input: &[u16], replacement: &str) -> Vec<u16> {
        let mut matches = Vec::new();
        let mut from = 0;
        while from <= input.len()
            && let Some(captures) = self.exec_at(input, from)
        {
            let (start, end) = captures[0].unwrap();
            from = if end == start { end + 1 } else { end };
            matches.push(captures);
            if !self.global {
                break;
            }
        }

        let template: Vec<u16> = replacement.encode_utf16().collect();
        let mut out = Vec::new();
        let mut copied = 0;
        for captures in &matches {
            let (start, end) = captures[0].unwrap();
            out.extend_from_slice(&input[copied..start]);
            substitute(&template, input, captures, &mut out);
            copied = end;
        }
        out.extend_from_slice(&input[copied..]);
        out
    }
}

/// `GetSubstitution`.
fn substitute(template: &[u16], input: &[u16], captures: &Captures, out: &mut Vec<u16>) {
    let (start, end) = captures[0].unwrap();
    let digit = |i: usize| template.get(i).filter(|u| (0x30..=0x39).contains(*u)).map(|u| usize::from(u - 0x30));
    let mut i = 0;
    while i < template.len() {
        if template[i] != u16::from(b'$') || i + 1 == template.len() {
            out.push(template[i]);
            i += 1;
            continue;
        }
        match template[i + 1] {
            0x24 => out.push(0x24),
            0x26 => out.extend_from_slice(&input[start..end]),
            0x60 => out.extend_from_slice(&input[..start]),
            0x27 => out.extend_from_slice(&input[end..]),
            _ => {
                let Some(first) = digit(i + 1) else {
                    out.push(template[i]);
                    i += 1;
                    continue;
                };
                let (index, length) = match digit(i + 2) {
                    Some(second) if first * 10 + second < captures.len() => (first * 10 + second, 2),
                    _ => (first, 1),
                };
                if (1..captures.len()).contains(&index) {
                    if let Some((s, e)) = captures[index] {
                        out.extend_from_slice(&input[s..e]);
                    }
                } else {
                    out.extend_from_slice(&template[i..i + 1 + length]);
                }
                i += 1 + length;
                continue;
            }
        }
        i += 2;
    }
}

fn count_groups(source: &str) -> usize {
    let chars: Vec<char> = source.chars().collect();
    let (mut count, mut i, mut in_class) = (0, 0, false);
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 1,
            '[' => in_class = true,
            ']' => in_class = false,
            '(' if !in_class && chars.get(i + 1) != Some(&'?') => count += 1,
            _ => {}
        }
        i += 1;
    }
    count
}

/// the literals one of which a match of any alternative must contain, `None` when some alternative
/// needs none.
fn required_of_alternatives(alternatives: &[Vec<Node>]) -> Option<Vec<Vec<u16>>> {
    let mut all = Vec::new();
    for alternative in alternatives {
        all.extend(required_of_sequence(alternative)?);
    }
    Some(all)
}

/// the best literal set a sequence must contain: runs of consecutive ascii characters, and the
/// sets of groups and repetitions it cannot skip, the one whose shortest literal is longest.
fn required_of_sequence(nodes: &[Node]) -> Option<Vec<Vec<u16>>> {
    let mut best: Option<Vec<Vec<u16>>> = None;
    let mut consider = |set: Vec<Vec<u16>>| {
        let score = |s: &Vec<Vec<u16>>| s.iter().map(Vec::len).min().unwrap_or(0);
        if !set.is_empty() && best.as_ref().is_none_or(|b| score(&set) > score(b)) {
            best = Some(set);
        }
    };
    let mut run = Vec::new();
    for node in nodes {
        match node {
            Node::Char(c) if *c < 128 => {
                run.push(*c);
                continue;
            }
            Node::Group(_, alternatives) => {
                if let Some(set) = required_of_alternatives(alternatives) {
                    consider(set);
                }
            }
            Node::Repeat(repeat) if repeat.min >= 1 => {
                if let Node::Group(_, alternatives) = &repeat.node
                    && let Some(set) = required_of_alternatives(alternatives)
                {
                    consider(set);
                }
            }
            // zero width assertions keep a run going, everything else ends it.
            Node::Start | Node::End | Node::Boundary(_) | Node::Look(..) => continue,
            _ => {}
        }
        consider(vec![std::mem::take(&mut run)]);
    }
    consider(vec![run]);
    best
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    groups: usize,
    total_groups: usize,
    icase: bool,
}

enum ClassAtom {
    Unit(u16),
    Escape(Item),
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        if found {
            self.pos += 1;
        }
        found
    }

    fn unit(c: char) -> Result<u16, String> {
        u16::try_from(u32::from(c)).map_err(|_| "astral characters are not supported".to_string())
    }

    fn disjunction(&mut self) -> Result<Vec<Vec<Node>>, String> {
        let mut alternatives = vec![self.alternative()?];
        while self.eat('|') {
            alternatives.push(self.alternative()?);
        }
        Ok(alternatives)
    }

    fn alternative(&mut self) -> Result<Vec<Node>, String> {
        let mut nodes = Vec::new();
        while let Some(c) = self.peek()
            && c != '|'
            && c != ')'
        {
            nodes.push(self.term()?);
        }
        Ok(nodes)
    }

    fn term(&mut self) -> Result<Node, String> {
        let groups_before = self.groups;
        let c = self.peek().unwrap();
        self.pos += 1;
        let (atom, quantifiable) = match c {
            '^' => (Node::Start, false),
            '$' => (Node::End, false),
            '\\' if self.peek() == Some('b') => {
                self.pos += 1;
                (Node::Boundary(true), false)
            }
            '\\' if self.peek() == Some('B') => {
                self.pos += 1;
                (Node::Boundary(false), false)
            }
            '\\' => (self.atom_escape()?, true),
            '(' => (self.group()?, true),
            '.' => (self.class_node(true, LINE_TERMINATORS.to_vec()), true),
            '[' => (self.class()?, true),
            '*' | '+' | '?' => return Err("nothing to repeat".into()),
            '{' if self.braced_quantifier(self.pos - 1).is_some() => return Err("nothing to repeat".into()),
            c => (self.char_node(Self::unit(c)?), true),
        };

        let quantifier = match self.peek() {
            Some('*') => Some((1, 0, None)),
            Some('+') => Some((1, 1, None)),
            Some('?') => Some((1, 0, Some(1))),
            Some('{') => self.braced_quantifier(self.pos),
            _ => None,
        };
        let Some((length, min, max)) = quantifier else { return Ok(atom) };
        if !quantifiable {
            return Err("nothing to repeat".into());
        }
        if max.is_some_and(|max| max < min) {
            return Err("numbers out of order in {} quantifier".into());
        }
        self.pos += length;
        let greedy = !self.eat('?');
        Ok(Node::Repeat(Box::new(Repeat {
            node: atom,
            min,
            max,
            greedy,
            captures: groups_before + 1..self.groups + 1,
        })))
    }

    /// `{n}`, `{n,}` or `{n,m}` at `start`, as its length, min and max.
    fn braced_quantifier(&self, start: usize) -> Option<(usize, usize, Option<usize>)> {
        let mut i = start + 1;
        let number = |i: &mut usize| {
            let from = *i;
            let mut value: usize = 0;
            while let Some(d) = self.chars.get(*i).and_then(|c| c.to_digit(10)) {
                value = value.saturating_mul(10).saturating_add(d as usize);
                *i += 1;
            }
            (*i > from).then_some(value)
        };
        let min = number(&mut i)?;
        let max = if self.chars.get(i) == Some(&',') {
            i += 1;
            number(&mut i)
        } else {
            Some(min)
        };
        (self.chars.get(i) == Some(&'}')).then_some((i + 1 - start, min, max))
    }

    fn group(&mut self) -> Result<Node, String> {
        let node = if self.peek() == Some('?') {
            match self.peek_at(1) {
                Some(':') => {
                    self.pos += 2;
                    Node::Group(None, self.disjunction()?)
                }
                Some(c @ ('=' | '!')) => {
                    self.pos += 2;
                    Node::Look(c == '!', self.disjunction()?)
                }
                _ => return Err("unsupported group".into()),
            }
        } else {
            self.groups += 1;
            let index = self.groups;
            Node::Group(Some(index), self.disjunction()?)
        };
        if !self.eat(')') {
            return Err("unterminated group".into());
        }
        Ok(node)
    }

    fn char_node(&self, unit: u16) -> Node {
        Node::Char(if self.icase { canonicalize(unit) } else { unit })
    }

    fn class_node(&self, negated: bool, items: Vec<Item>) -> Node {
        let mut class = Class { negated, items, ascii: Set::default() };
        for unit in 0..128 {
            if class.matches_slow(unit, self.icase) {
                class.ascii.ascii |= 1 << unit;
            }
        }
        Node::Class(class)
    }

    fn atom_escape(&mut self) -> Result<Node, String> {
        let c = self.peek().ok_or("\\ at end of pattern")?;
        if let Some(item) = class_escape(c) {
            self.pos += 1;
            return Ok(self.class_node(false, vec![item]));
        }
        if matches!(c, '1'..='9') {
            let from = self.pos;
            let mut value: usize = 0;
            while let Some(d) = self.peek().and_then(|c| c.to_digit(10)) {
                value = value.saturating_mul(10).saturating_add(d as usize);
                self.pos += 1;
            }
            if value <= self.total_groups {
                return Ok(Node::Backref(value));
            }
            self.pos = from;
        }
        let unit = self.character_escape(false)?;
        Ok(self.char_node(unit))
    }

    /// the escapes shared by atoms and classes, with annex b fallbacks.
    fn character_escape(&mut self, in_class: bool) -> Result<u16, String> {
        let c = self.peek().ok_or("\\ at end of pattern")?;
        self.pos += 1;
        let hex = |parser: &mut Parser, digits: usize| {
            let text: String = parser.chars.iter().skip(parser.pos).take(digits).collect();
            if text.len() == digits
                && text.chars().all(|c| c.is_ascii_hexdigit())
                && let Ok(value) = u16::from_str_radix(&text, 16)
            {
                parser.pos += digits;
                Some(value)
            } else {
                None
            }
        };
        Ok(match c {
            't' => 0x09,
            'n' => 0x0a,
            'v' => 0x0b,
            'f' => 0x0c,
            'r' => 0x0d,
            'c' => match self.peek() {
                Some(l) if l.is_ascii_alphabetic() || (in_class && (l.is_ascii_digit() || l == '_')) => {
                    self.pos += 1;
                    (l as u16) % 32
                }
                _ => {
                    self.pos -= 1;
                    u16::from(b'\\')
                }
            },
            'x' => hex(self, 2).unwrap_or(u16::from(b'x')),
            'u' => hex(self, 4).unwrap_or(u16::from(b'u')),
            '0'..='7' => {
                let mut value = c.to_digit(8).unwrap();
                let limit = if c <= '3' { 2 } else { 1 };
                for _ in 0..limit {
                    match self.peek().and_then(|c| c.to_digit(8)) {
                        Some(d) => {
                            value = value * 8 + d;
                            self.pos += 1;
                        }
                        None => break,
                    }
                }
                value as u16
            }
            c => Self::unit(c)?,
        })
    }

    fn class(&mut self) -> Result<Node, String> {
        let negated = self.eat('^');
        let mut items = Vec::new();
        loop {
            match self.peek() {
                None => return Err("unterminated character class".into()),
                Some(']') => {
                    self.pos += 1;
                    break;
                }
                _ => {}
            }
            let first = self.class_atom()?;
            if self.peek() == Some('-') && self.peek_at(1).is_some_and(|c| c != ']') {
                self.pos += 1;
                let second = self.class_atom()?;
                match (first, second) {
                    (ClassAtom::Unit(a), ClassAtom::Unit(b)) => {
                        if a > b {
                            return Err("range out of order in character class".into());
                        }
                        items.push(Item::Range(a, b));
                    }
                    (first, second) => {
                        items.push(first.item());
                        items.push(Item::Range(0x2d, 0x2d));
                        items.push(second.item());
                    }
                }
            } else {
                items.push(first.item());
            }
        }
        Ok(self.class_node(negated, items))
    }

    fn class_atom(&mut self) -> Result<ClassAtom, String> {
        let c = self.peek().unwrap();
        self.pos += 1;
        if c != '\\' {
            return Ok(ClassAtom::Unit(Self::unit(c)?));
        }
        let c = self.peek().ok_or("\\ at end of pattern")?;
        if let Some(item) = class_escape(c) {
            self.pos += 1;
            return Ok(ClassAtom::Escape(item));
        }
        if c == 'b' {
            self.pos += 1;
            return Ok(ClassAtom::Unit(0x08));
        }
        Ok(ClassAtom::Unit(self.character_escape(true)?))
    }
}

impl ClassAtom {
    fn item(self) -> Item {
        match self {
            ClassAtom::Unit(unit) => Item::Range(unit, unit),
            ClassAtom::Escape(item) => item,
        }
    }
}

fn class_escape(c: char) -> Option<Item> {
    Some(match c {
        'd' => Item::Digit(false),
        'D' => Item::Digit(true),
        'w' => Item::Word(false),
        'W' => Item::Word(true),
        's' => Item::Space(false),
        'S' => Item::Space(true),
        _ => return None,
    })
}

fn is_word(unit: u16) -> bool {
    matches!(unit, 0x30..=0x39 | 0x41..=0x5a | 0x61..=0x7a | 0x5f)
}

/// `WhiteSpace` and `LineTerminator`, both `\s` and what the ua-parser-js `trim` helper strips.
pub fn is_space(unit: u16) -> bool {
    matches!(
        unit,
        0x09..=0x0d | 0x20 | 0xa0 | 0x1680 | 0x2000..=0x200a | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff
    )
}

impl Item {
    fn contains(self, unit: u16) -> bool {
        match self {
            Item::Range(from, to) => (from..=to).contains(&unit),
            Item::Digit(negated) => (0x30..=0x39).contains(&unit) != negated,
            Item::Word(negated) => is_word(unit) != negated,
            Item::Space(negated) => is_space(unit) != negated,
        }
    }

    fn is_ascii(self) -> bool {
        match self {
            Item::Range(_, to) => to < 128,
            Item::Digit(negated) | Item::Word(negated) => !negated,
            Item::Space(_) => false,
        }
    }
}

impl Class {
    fn contains(&self, unit: u16) -> bool {
        self.items.iter().any(|item| item.contains(unit))
    }

    /// `CharacterSetMatcher`: some member canonicalizes to the same unit as the input.
    fn matches_slow(&self, unit: u16, icase: bool) -> bool {
        let found = if icase { equivalents(unit, |c| self.contains(c)) } else { self.contains(unit) };
        found != self.negated
    }

    fn matches(&self, unit: u16, icase: bool) -> bool {
        if unit < 128 { self.ascii.contains(unit) } else { self.matches_slow(unit, icase) }
    }
}

/// `Canonicalize` without the u flag.
fn canonicalize_uncached(unit: u16) -> u16 {
    let Some(c) = char::from_u32(u32::from(unit)) else { return unit };
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(first), None) => match u16::try_from(u32::from(first)) {
            Ok(first) if unit < 128 || first >= 128 => first,
            _ => unit,
        },
        _ => unit,
    }
}

static CANONICAL: LazyLock<Vec<u16>> = LazyLock::new(|| (0..=u16::MAX).map(canonicalize_uncached).collect());

/// units sharing a canonical form with at least one other unit, keyed by that form.
static EQUIVALENTS: LazyLock<HashMap<u16, Vec<u16>>> = LazyLock::new(|| {
    let mut classes: HashMap<u16, Vec<u16>> = HashMap::new();
    for (unit, &canonical) in CANONICAL.iter().enumerate() {
        if unit as u16 != canonical {
            classes.entry(canonical).or_default().push(unit as u16);
        }
    }
    for (&canonical, units) in &mut classes {
        if CANONICAL[canonical as usize] == canonical {
            units.push(canonical);
        }
    }
    classes
});

fn canonicalize(unit: u16) -> u16 {
    if unit < 128 { u16::from((unit as u8).to_ascii_uppercase()) } else { CANONICAL[unit as usize] }
}

fn equivalents(unit: u16, mut test: impl FnMut(u16) -> bool) -> bool {
    match EQUIVALENTS.get(&canonicalize(unit)) {
        Some(units) => units.iter().any(|&c| test(c)),
        None => test(unit),
    }
}

/// the units a match can start with, or none when it may be empty or start anywhere.
fn first_of_alternatives(alternatives: &[Vec<Node>], icase: bool) -> (Option<Set>, bool) {
    let mut set = Set::default();
    let mut nullable = false;
    for alternative in alternatives {
        match first_of_sequence(alternative, icase) {
            (Some(first), false) => set = set.union(first),
            (Some(first), true) => {
                set = set.union(first);
                nullable = true;
            }
            (None, _) => return (None, true),
        }
    }
    (Some(set), nullable)
}

/// the first set of a sequence and whether it can match without consuming anything.
fn first_of_sequence(nodes: &[Node], icase: bool) -> (Option<Set>, bool) {
    let mut set = Set::default();
    for node in nodes {
        let (first, nullable) = first_of_node(node, icase);
        let Some(first) = first else { return (None, true) };
        set = set.union(first);
        if !nullable {
            return (Some(set), false);
        }
    }
    (Some(set), true)
}

fn first_of_node(node: &Node, icase: bool) -> (Option<Set>, bool) {
    match node {
        Node::Char(unit) => {
            let mut set = Set::default();
            if *unit >= 128 {
                set.other = true;
            } else if icase {
                set.ascii |= (1 << (*unit as u8).to_ascii_lowercase()) | (1 << unit);
            } else {
                set.ascii |= 1 << unit;
            }
            (Some(set), false)
        }
        Node::Class(class) => {
            let other = class.negated || !class.items.iter().all(|item| item.is_ascii());
            (Some(Set { ascii: class.ascii.ascii, other }), false)
        }
        Node::Start | Node::End | Node::Boundary(_) | Node::Look(..) => (Some(Set::default()), true),
        Node::Backref(_) => (None, true),
        Node::Group(_, alternatives) => first_of_alternatives(alternatives, icase),
        Node::Repeat(repeat) => {
            let (first, nullable) = first_of_node(&repeat.node, icase);
            (first, nullable || repeat.min == 0)
        }
    }
}

type Continuation<'k> = &'k mut dyn FnMut(usize, &mut Captures) -> bool;

struct Matcher<'r, 'i> {
    regex: &'r Regex,
    input: &'i [u16],
}

impl Matcher<'_, '_> {
    fn unit(&self, node: &Node, pos: usize) -> bool {
        let Some(&unit) = self.input.get(pos) else { return false };
        match node {
            Node::Char(c) => *c == if self.regex.icase { canonicalize(unit) } else { unit },
            Node::Class(class) => class.matches(unit, self.regex.icase),
            _ => unreachable!(),
        }
    }

    fn word(&self, pos: usize) -> bool {
        self.input.get(pos).is_some_and(|&unit| is_word(unit))
    }

    fn sequence(&self, nodes: &[Node], pos: usize, captures: &mut Captures, k: Continuation) -> bool {
        let Some((node, rest)) = nodes.split_first() else { return k(pos, captures) };
        match node {
            Node::Char(_) | Node::Class(_) => self.unit(node, pos) && self.sequence(rest, pos + 1, captures, k),
            Node::Start => pos == 0 && self.sequence(rest, pos, captures, k),
            Node::End => pos == self.input.len() && self.sequence(rest, pos, captures, k),
            Node::Boundary(expected) => {
                (self.word(pos.wrapping_sub(1)) != self.word(pos)) == *expected && self.sequence(rest, pos, captures, k)
            }
            Node::Backref(index) => {
                let Some((start, end)) = captures[*index] else { return self.sequence(rest, pos, captures, k) };
                let length = end - start;
                if pos + length > self.input.len() {
                    return false;
                }
                let same = (0..length).all(|i| {
                    let (a, b) = (self.input[start + i], self.input[pos + i]);
                    if self.regex.icase { canonicalize(a) == canonicalize(b) } else { a == b }
                });
                same && self.sequence(rest, pos + length, captures, k)
            }
            Node::Group(index, alternatives) => self.alternatives(alternatives, *index, rest, pos, captures, k),
            Node::Look(negated, alternatives) => {
                let saved = captures.clone();
                let matched = self.alternatives(alternatives, None, &[], pos, captures, &mut |_, _| true);
                if *negated {
                    *captures = saved;
                    !matched && self.sequence(rest, pos, captures, k)
                } else if matched {
                    self.sequence(rest, pos, captures, k) || {
                        *captures = saved;
                        false
                    }
                } else {
                    false
                }
            }
            Node::Repeat(repeat) if matches!(repeat.node, Node::Char(_) | Node::Class(_)) => {
                let max = repeat.max.unwrap_or(usize::MAX);
                let mut count = 0;
                while count < max && self.unit(&repeat.node, pos + count) {
                    count += 1;
                }
                if count < repeat.min {
                    return false;
                }
                if repeat.greedy {
                    (repeat.min..=count).rev().any(|n| self.sequence(rest, pos + n, captures, k))
                } else {
                    (repeat.min..=count).any(|n| self.sequence(rest, pos + n, captures, k))
                }
            }
            Node::Repeat(repeat) => self.repeat(repeat, rest, 0, pos, captures, k),
        }
    }

    fn alternatives(
        &self,
        alternatives: &[Vec<Node>],
        index: Option<usize>,
        rest: &[Node],
        pos: usize,
        captures: &mut Captures,
        k: Continuation,
    ) -> bool {
        for alternative in alternatives {
            let found = self.sequence(alternative, pos, captures, &mut |end, captures| {
                let Some(index) = index else { return self.sequence(rest, end, captures, k) };
                let previous = captures[index].replace((pos, end));
                self.sequence(rest, end, captures, k) || {
                    captures[index] = previous;
                    false
                }
            });
            if found {
                return true;
            }
        }
        false
    }

    /// `RepeatMatcher`.
    fn repeat(
        &self,
        repeat: &Repeat,
        rest: &[Node],
        count: usize,
        pos: usize,
        captures: &mut Captures,
        k: Continuation,
    ) -> bool {
        if repeat.max == Some(count) {
            return self.sequence(rest, pos, captures, k);
        }
        if count < repeat.min {
            return self.iterate(repeat, rest, count, pos, captures, k);
        }
        if repeat.greedy && self.iterate(repeat, rest, count, pos, captures, k) {
            return true;
        }
        self.sequence(rest, pos, captures, k) || (!repeat.greedy && self.iterate(repeat, rest, count, pos, captures, k))
    }

    fn iterate(
        &self,
        repeat: &Repeat,
        rest: &[Node],
        count: usize,
        pos: usize,
        captures: &mut Captures,
        k: Continuation,
    ) -> bool {
        let saved = captures[repeat.captures.clone()].to_vec();
        captures[repeat.captures.clone()].fill(None);
        let found = self.sequence(std::slice::from_ref(&repeat.node), pos, captures, &mut |end, captures| {
            if count >= repeat.min && end == pos {
                return false;
            }
            self.repeat(repeat, rest, count + 1, end, captures, k)
        });
        if !found {
            captures[repeat.captures.clone()].copy_from_slice(&saved);
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exec(source: &str, flags: &str, input: &str) -> Option<Vec<Option<String>>> {
        let input: Vec<u16> = input.encode_utf16().collect();
        let captures = Regex::new(source, flags).unwrap().exec(&input)?;
        Some(captures.iter().map(|c| c.map(|(s, e)| String::from_utf16(&input[s..e]).unwrap())).collect())
    }

    fn strings(values: &[Option<&str>]) -> Option<Vec<Option<String>>> {
        Some(values.iter().map(|v| v.map(str::to_string)).collect())
    }

    #[test]
    fn follows_javascript_semantics() {
        // captures inside a repetition reset on every iteration.
        assert_eq!(exec("(?:(a)|b)+", "", "ab"), strings(&[Some("ab"), None]));
        // an empty iteration past the minimum fails.
        assert_eq!(exec("(a*)*b", "", "b"), strings(&[Some("b"), None]));
        assert_eq!(exec(r"\b(\w+) x\/\1", "i", "Hm X/hM"), strings(&[Some("Hm X/hM"), Some("Hm")]));
        assert_eq!(exec(r"[\w-.]+", "", "a-.b"), strings(&[Some("a-.b")]));
        assert_eq!(exec("k", "i", "\u{212a}"), None);
        assert_eq!(exec("s", "i", "\u{17f}"), None);
        assert_eq!(exec(r"é", "i", "\u{c9}"), strings(&[Some("\u{c9}")]));
        assert_eq!(exec("a.b", "", "a\rb"), None);
        assert_eq!(exec(r"a\sb", "", "a\u{85}b"), None);
        assert_eq!(exec(r"a\sb", "", "a\u{feff}b"), strings(&[Some("a\u{feff}b")]));
        assert_eq!(exec(r"\bé", "", " é"), None);
        assert_eq!(exec("a{,2}", "", "a{,2}"), strings(&[Some("a{,2}")]));
        assert_eq!(exec("(?=(a))?a", "", "a"), strings(&[Some("a"), None]));
        assert_eq!(exec("(?=(a))a", "", "a"), strings(&[Some("a"), Some("a")]));
        assert_eq!(exec(r"\8\01", "", "8\u{1}"), strings(&[Some("8\u{1}")]));
    }

    #[test]
    fn replaces_like_javascript() {
        let replace = |source: &str, flags: &str, input: &str, replacement: &str| {
            let input: Vec<u16> = input.encode_utf16().collect();
            String::from_utf16(&Regex::new(source, flags).unwrap().replace(&input, replacement)).unwrap()
        };
        assert_eq!(replace("(.+)", "", "Avast", "$1 Secure Browser"), "Avast Secure Browser");
        assert_eq!(replace("_", "g", "a_b_c", " "), "a b c");
        assert_eq!(replace("^", "", "x", "SmartTV"), "SmartTVx");
        assert_eq!(replace("(b)", "", "abc", "[$0$2$$$&$`$']"), "a[$0$2$bac]c");
    }
}
