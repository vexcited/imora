//! gallery's text utilities.

/// `tokenizeForSearch`: whitespace separated words, cjk runs as overlapping pairs.
pub fn tokenize_for_search(text: &str) -> Vec<String> {
    const MAX_SEARCH_LENGTH: usize = 1000;
    let is_cjk = |c: u16| {
        (0x4e00..=0x9fff).contains(&c)
            || (0xac00..=0xd7af).contains(&c)
            || (0x3040..=0x309f).contains(&c)
            || (0x30a0..=0x30ff).contains(&c)
            || (0x3400..=0x4dbf).contains(&c)
    };
    // javascript indexes utf-16 code units, surrogate halves are never cjk.
    let units: Vec<u16> = text.encode_utf16().collect();
    let len = units.len().min(MAX_SEARCH_LENGTH);
    let slice = |from: usize, to: usize| String::from_utf16_lossy(&units[from..to]);
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < len {
        let c = units[i];
        if c <= 32 {
            i += 1;
            continue;
        }
        let start = i;
        if is_cjk(c) {
            while i < len && is_cjk(units[i]) {
                i += 1;
            }
            if i - start == 1 {
                tokens.push(slice(start, start + 1));
            } else {
                for k in start..i - 1 {
                    tokens.push(slice(k, k + 2));
                }
            }
        } else {
            while i < len && units[i] > 32 && !is_cjk(units[i]) {
                i += 1;
            }
            tokens.push(slice(start, i));
        }
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_like_gallery() {
        assert_eq!(tokenize_for_search("  hello   world "), ["hello", "world"]);
        assert_eq!(tokenize_for_search("東京タワー"), ["東京", "京タ", "タワ", "ワー"]);
        assert_eq!(tokenize_for_search("a東b"), ["a", "東", "b"]);
    }
}
