//! reproduces the messages of v8's `JSON.parse` for invalid input, which gallery
//! returns verbatim when a request body is not valid json.
//!
//! positions count utf-16 code units, like javascript strings.

const MAX_CONTEXT: usize = 10;
const MIN_LENGTH_FOR_CONTEXT: usize = MAX_CONTEXT * 2 + 1;

enum Token {
    Eos,
    Number,
    String,
    Other,
}

struct Parser<'a> {
    src: &'a [u16],
    pos: usize,
}

type Result<T = ()> = std::result::Result<T, String>;

fn is_ws(c: u16) -> bool {
    matches!(c, 0x20 | 0x09 | 0x0a | 0x0d)
}

fn is_digit(c: u16) -> bool {
    (b'0' as u16..=b'9' as u16).contains(&c)
}

impl Parser<'_> {
    fn peek(&self) -> Option<u16> {
        self.src.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(is_ws) {
            self.pos += 1;
        }
    }

    fn token(&self) -> Token {
        match self.peek() {
            None => Token::Eos,
            Some(c) if c == b'"' as u16 => Token::String,
            Some(c) if c == b'-' as u16 || is_digit(c) => Token::Number,
            Some(_) => Token::Other,
        }
    }

    fn location(&self) -> String {
        let before = &self.src[..self.pos.min(self.src.len())];
        let line = before.iter().filter(|&&c| c == b'\n' as u16).count() + 1;
        let column = match before.iter().rposition(|&c| c == b'\n' as u16) {
            Some(newline) => self.pos - newline,
            None => self.pos + 1,
        };
        format!("at position {} (line {line} column {column})", self.pos)
    }

    fn fail(&self, message: &str) -> String {
        format!("{message} in JSON {}", self.location())
    }

    /// the generic message used when no context specific one applies.
    fn unexpected(&self) -> String {
        match self.token() {
            Token::Eos => "Unexpected end of JSON input".into(),
            Token::Number => self.fail("Unexpected number"),
            Token::String => self.fail("Unexpected string"),
            Token::Other => {
                let token = String::from_utf16_lossy(&self.src[self.pos..self.pos + 1]);
                let len = self.src.len();
                let slice = |from: usize, to: usize| String::from_utf16_lossy(&self.src[from..to.min(len)]);

                if len < MIN_LENGTH_FOR_CONTEXT {
                    format!("Unexpected token '{token}', \"{}\" is not valid JSON", slice(0, len))
                } else if self.pos < MAX_CONTEXT {
                    format!("Unexpected token '{token}', \"{}\"... is not valid JSON", slice(0, self.pos + MAX_CONTEXT))
                } else if self.pos < len - MAX_CONTEXT {
                    format!(
                        "Unexpected token '{token}', ...\"{}\"... is not valid JSON",
                        slice(self.pos - MAX_CONTEXT, self.pos + MAX_CONTEXT)
                    )
                } else {
                    format!(
                        "Unexpected token '{token}', ...\"{}\" is not valid JSON",
                        slice(self.pos - MAX_CONTEXT, len)
                    )
                }
            }
        }
    }

    fn expect(&mut self, c: u8, message: &str) -> Result {
        self.skip_ws();
        if self.peek() == Some(c as u16) {
            self.pos += 1;
            Ok(())
        } else {
            Err(self.fail(message))
        }
    }

    fn value(&mut self) -> Result {
        self.skip_ws();
        match self.peek().and_then(|c| u8::try_from(c).ok()) {
            Some(b'"') => self.string(),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b't') => self.literal("true"),
            Some(b'f') => self.literal("false"),
            Some(b'n') => self.literal("null"),
            _ => Err(self.unexpected()),
        }
    }

    fn literal(&mut self, word: &str) -> Result {
        for expected in word.encode_utf16() {
            match self.peek() {
                Some(c) if c == expected => self.pos += 1,
                _ => return Err(self.unexpected()),
            }
        }
        Ok(())
    }

    fn object(&mut self) -> Result {
        self.pos += 1;
        self.skip_ws();
        if self.peek() == Some(b'}' as u16) {
            self.pos += 1;
            return Ok(());
        }

        let mut first = true;
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"' as u16) {
                return Err(self.fail(if first {
                    "Expected property name or '}'"
                } else {
                    "Expected double-quoted property name"
                }));
            }
            first = false;
            self.string()?;
            self.expect(b':', "Expected ':' after property name")?;
            self.value()?;
            self.skip_ws();
            match self.peek() {
                Some(c) if c == b',' as u16 => self.pos += 1,
                Some(c) if c == b'}' as u16 => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => return Err(self.fail("Expected ',' or '}' after property value")),
            }
        }
    }

    fn array(&mut self) -> Result {
        self.pos += 1;
        self.skip_ws();
        if self.peek() == Some(b']' as u16) {
            self.pos += 1;
            return Ok(());
        }

        loop {
            self.value()?;
            self.skip_ws();
            match self.peek() {
                Some(c) if c == b',' as u16 => self.pos += 1,
                Some(c) if c == b']' as u16 => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => return Err(self.fail("Expected ',' or ']' after array element")),
            }
        }
    }

    fn string(&mut self) -> Result {
        self.pos += 1;
        loop {
            let Some(c) = self.peek() else {
                return Err(self.fail("Unterminated string"));
            };

            match c {
                0x22 => {
                    self.pos += 1;
                    return Ok(());
                }
                0x5c => {
                    self.pos += 1;
                    let Some(escaped) = self.peek() else {
                        return Err(self.unexpected());
                    };
                    match u8::try_from(escaped) {
                        Ok(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => self.pos += 1,
                        Ok(b'u') => {
                            for _ in 0..4 {
                                self.pos += 1;
                                let hex = self
                                    .peek()
                                    .and_then(|c| char::from_u32(c.into()))
                                    .is_some_and(|c| c.is_ascii_hexdigit());
                                if !hex {
                                    return Err(self.fail("Bad Unicode escape"));
                                }
                            }
                            self.pos += 1;
                        }
                        _ => return Err(self.fail("Bad escaped character")),
                    }
                }
                c if c < 0x20 => return Err(self.fail("Bad control character in string literal")),
                _ => self.pos += 1,
            }
        }
    }

    fn digits(&mut self) {
        while self.peek().is_some_and(is_digit) {
            self.pos += 1;
        }
    }

    fn number(&mut self) -> Result {
        if self.peek() == Some(b'-' as u16) {
            self.pos += 1;
            if !self.peek().is_some_and(is_digit) {
                return Err(self.fail("No number after minus sign"));
            }
        }

        if self.peek() == Some(b'0' as u16) {
            self.pos += 1;
            if self.peek().is_some_and(is_digit) {
                return Err(self.unexpected());
            }
        } else {
            self.digits();
        }

        if self.peek() == Some(b'.' as u16) {
            self.pos += 1;
            if !self.peek().is_some_and(is_digit) {
                return Err(self.fail("Unterminated fractional number"));
            }
            self.digits();
        }

        if matches!(self.peek(), Some(c) if c == b'e' as u16 || c == b'E' as u16) {
            self.pos += 1;
            if matches!(self.peek(), Some(c) if c == b'+' as u16 || c == b'-' as u16) {
                self.pos += 1;
            }
            if !self.peek().is_some_and(is_digit) {
                return Err(self.fail("Exponent part is missing a number"));
            }
            self.digits();
        }

        Ok(())
    }
}

/// the message `JSON.parse(source)` throws, or `None` when the source is valid.
pub fn parse_error(source: &str) -> Option<String> {
    let src: Vec<u16> = source.encode_utf16().collect();
    let mut parser = Parser { src: &src, pos: 0 };

    let result = parser.value().and_then(|()| {
        parser.skip_ws();
        match parser.peek() {
            Some(_) => Err(format!("Unexpected non-whitespace character after JSON {}", parser.location())),
            None => Ok(()),
        }
    });

    result.err()
}

/// the message body-parser produces in strict mode, where only objects and arrays
/// are accepted: the rejected value is parsed as `#` characters and put back.
pub fn strict_error(source: &str) -> Option<String> {
    let Some(index) = source.find(|c: char| !matches!(c, ' ' | '\t' | '\n' | '\r')) else {
        return parse_error(source);
    };

    if source[index..].starts_with(['{', '[']) {
        return parse_error(source);
    }

    let masked: String = source[..index].chars().chain(source[index..].chars().map(|_| '#')).collect();
    let message = parse_error(&masked).unwrap_or_default();

    // each run of `#` becomes the source text at the rejected value.
    let tail: Vec<char> = source[index..].chars().collect();
    let mut output = String::new();
    let mut chars = message.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '#' {
            output.push(c);
            continue;
        }
        let mut run = 1;
        while chars.peek() == Some(&'#') {
            chars.next();
            run += 1;
        }
        output.extend(tail.iter().take(run));
    }

    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_v8_messages() {
        let cases: Vec<(String, Option<String>)> =
            serde_json::from_str(include_str!("../../tests/v8_json_errors.json")).unwrap();

        for (input, expected) in cases {
            assert_eq!(parse_error(&input), expected, "input {input:?}");
        }
    }

    #[test]
    fn matches_body_parser_strict_mode() {
        assert_eq!(strict_error("null").unwrap(), "Unexpected token 'n', \"null\" is not valid JSON");
        assert_eq!(strict_error("5").unwrap(), "Unexpected token '5', \"5\" is not valid JSON");
        assert_eq!(strict_error("\"x\"").unwrap(), "Unexpected token '\"', \"\"x\"\" is not valid JSON");
        assert_eq!(strict_error("{}"), None);
    }
}
