//! the parts of entities 4.5.0 htmlparser2's tokenizer decodes with.

use std::sync::LazyLock;

/// `htmlDecodeTree` from `entities/lib/generated/decode-data-html.js`, as little endian `u16`s.
pub static HTML_DECODE_TREE: LazyLock<Vec<u16>> = LazyLock::new(|| {
    include_bytes!("decode_html.bin").chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect()
});

// `BinTrieFlags`.
pub const VALUE_LENGTH: u16 = 0b1100_0000_0000_0000;
const BRANCH_LENGTH: u16 = 0b0011_1111_1000_0000;
const JUMP_TABLE: u16 = 0b0000_0000_0111_1111;

/// `determineBranch`: the index of the node `char` leads to, or -1.
pub fn determine_branch(tree: &[u16], current: u16, node_index: i64, char: u8) -> i64 {
    let char = i64::from(char);
    let branch_count = i64::from((current & BRANCH_LENGTH) >> 7);
    let jump_offset = i64::from(current & JUMP_TABLE);
    if branch_count == 0 {
        return if jump_offset != 0 && char == jump_offset { node_index } else { -1 };
    }
    if jump_offset != 0 {
        let value = char - jump_offset;
        return if value < 0 || value >= branch_count {
            -1
        } else {
            i64::from(tree[(node_index + value) as usize]) - 1
        };
    }
    let (mut lo, mut hi) = (node_index, node_index + branch_count - 1);
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let mid_value = i64::from(tree[mid as usize]);
        match mid_value.cmp(&char) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid - 1,
            std::cmp::Ordering::Equal => return i64::from(tree[(mid + branch_count) as usize]),
        }
    }
    -1
}

/// `replaceCodePoint`: surrogates and out of range values become U+FFFD, c1 controls their windows-1252 meaning.
pub fn replace_code_point(code_point: u64) -> u32 {
    if (0xd800..=0xdfff).contains(&code_point) || code_point > 0x10ffff {
        return 0xfffd;
    }
    match code_point {
        0 => 0xfffd,
        128 => 8364,
        130 => 8218,
        131 => 402,
        132 => 8222,
        133 => 8230,
        134 => 8224,
        135 => 8225,
        136 => 710,
        137 => 8240,
        138 => 352,
        139 => 8249,
        140 => 338,
        142 => 381,
        145 => 8216,
        146 => 8217,
        147 => 8220,
        148 => 8221,
        149 => 8226,
        150 => 8211,
        151 => 8212,
        152 => 732,
        153 => 8482,
        154 => 353,
        155 => 8250,
        156 => 339,
        158 => 382,
        159 => 376,
        other => other as u32,
    }
}

/// `fromCodePoint` for a value that went through `replace_code_point`.
pub fn from_code_point(code_point: u32) -> char {
    char::from_u32(code_point).unwrap_or('\u{fffd}')
}
