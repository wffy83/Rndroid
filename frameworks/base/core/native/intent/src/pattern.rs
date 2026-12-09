// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UTF-16-compatible mechanical port of Android 14 `android.os.PatternMatcher`.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
const TOKEN_SET_START: i32 = -1;
const TOKEN_INVERSE_SET_START: i32 = -2;
const TOKEN_SET_STOP: i32 = -3;
const TOKEN_ANY: i32 = -4;
const MODIFIER_RANGE_START: i32 = -5;
const MODIFIER_RANGE_STOP: i32 = -6;
const MODIFIER_ZERO_OR_MORE: i32 = -7;
const MODIFIER_ONE_OR_MORE: i32 = -8;
const MAX_PATTERN_STORAGE: usize = 2048;

/// Android's historical simple-glob matcher over Java UTF-16 code units.
pub fn simple_glob_matches(pattern: &str, value: &str) -> bool {
    let pattern = pattern.to_utf16_vec();
    let value = value.to_utf16_vec();
    let pattern_len = pattern.len();
    if pattern_len == 0 {
        return value.is_empty();
    }
    let value_len = value.len();
    let mut pattern_index: usize = 0;
    let mut value_index: usize = 0;
    let mut next = pattern[0];
    while pattern_index < pattern_len && value_index < value_len {
        let mut current = next;
        pattern_index += 1;
        next = pattern.get(pattern_index).copied().unwrap_or(0);
        let escaped = current == u16::from(b'\\');
        if escaped {
            current = next;
            pattern_index += 1;
            next = pattern.get(pattern_index).copied().unwrap_or(0);
        }
        if next == u16::from(b'*') {
            if !escaped && current == u16::from(b'.') {
                if pattern_index >= pattern_len - 1 {
                    return true;
                }
                pattern_index += 1;
                next = pattern[pattern_index];
                if next == u16::from(b'\\') {
                    pattern_index += 1;
                    next = pattern.get(pattern_index).copied().unwrap_or(0);
                }
                while value_index < value_len && value[value_index] != next {
                    value_index += 1;
                }
                if value_index == value_len {
                    return false;
                }
                pattern_index += 1;
                next = pattern.get(pattern_index).copied().unwrap_or(0);
                value_index += 1;
            } else {
                while value_index < value_len && value[value_index] == current {
                    value_index += 1;
                }
                pattern_index += 1;
                next = pattern.get(pattern_index).copied().unwrap_or(0);
            }
        } else {
            if current != u16::from(b'.') && value[value_index] != current {
                return false;
            }
            value_index += 1;
        }
    }
    if pattern_index >= pattern_len && value_index >= value_len {
        return true;
    }
    pattern_index == pattern_len.saturating_sub(2)
        && pattern.get(pattern_index) == Some(&u16::from(b'.'))
        && pattern.get(pattern_index + 1) == Some(&u16::from(b'*'))
}

/// Validates Android advanced-glob construction-time structure.
pub fn validate_advanced_glob(pattern: &str) -> Result<(), String> {
    parse_advanced_glob(pattern).map(|_| ())
}

/// Matches Android's no-backtracking advanced glob over Java UTF-16 code units.
pub fn advanced_glob_matches(pattern: &str, value: &str) -> bool {
    let Ok(parsed) = parse_advanced_glob(pattern) else {
        return false;
    };
    match_advanced_glob(&parsed, &value.to_utf16_vec())
}

fn parse_advanced_glob(pattern: &str) -> Result<Vec<i32>, String> {
    let pattern = pattern.to_utf16_vec();
    let mut parsed = Vec::new();
    let mut pattern_index = 0;
    let mut in_set = false;
    let mut in_range = false;
    let mut in_character_class = false;
    while pattern_index < pattern.len() {
        if parsed.len() > MAX_PATTERN_STORAGE - 3 {
            return Err("advanced pattern is too large".to_owned());
        }
        let mut current = pattern[pattern_index];
        let mut add_literal = false;
        match current {
            value if value == u16::from(b'[') => {
                if in_set {
                    add_literal = true;
                } else {
                    let next = pattern
                        .get(pattern_index + 1)
                        .copied()
                        .ok_or_else(|| "advanced set is not terminated".to_owned())?;
                    if next == u16::from(b'^') {
                        parsed.push(TOKEN_INVERSE_SET_START);
                        pattern_index += 1;
                    } else {
                        parsed.push(TOKEN_SET_START);
                    }
                    pattern_index += 1;
                    in_set = true;
                    continue;
                }
            }
            value if value == u16::from(b']') => {
                if !in_set {
                    add_literal = true;
                } else {
                    if matches!(
                        parsed.last().copied(),
                        Some(TOKEN_SET_START | TOKEN_INVERSE_SET_START)
                    ) {
                        return Err("advanced set must contain characters".to_owned());
                    }
                    parsed.push(TOKEN_SET_STOP);
                    in_set = false;
                    in_character_class = false;
                }
            }
            value if value == u16::from(b'{') && !in_set => {
                if parsed.last().copied().map(is_modifier).unwrap_or(true) {
                    return Err("advanced modifier must follow a token".to_owned());
                }
                parsed.push(MODIFIER_RANGE_START);
                pattern_index += 1;
                in_range = true;
            }
            value if value == u16::from(b'}') => {
                if in_range {
                    parsed.push(MODIFIER_RANGE_STOP);
                    in_range = false;
                }
            }
            value if value == u16::from(b'*') && !in_set => {
                if parsed.last().copied().map(is_modifier).unwrap_or(true) {
                    return Err("advanced modifier must follow a token".to_owned());
                }
                parsed.push(MODIFIER_ZERO_OR_MORE);
            }
            value if value == u16::from(b'+') && !in_set => {
                if parsed.last().copied().map(is_modifier).unwrap_or(true) {
                    return Err("advanced modifier must follow a token".to_owned());
                }
                parsed.push(MODIFIER_ONE_OR_MORE);
            }
            value if value == u16::from(b'.') && !in_set => parsed.push(TOKEN_ANY),
            value if value == u16::from(b'\\') => {
                current = pattern
                    .get(pattern_index + 1)
                    .copied()
                    .ok_or_else(|| "escape found at end of advanced pattern".to_owned())?;
                pattern_index += 1;
                add_literal = true;
            }
            _ => add_literal = true,
        }

        if in_set {
            if in_character_class {
                parsed.push(i32::from(current));
                in_character_class = false;
            } else if pattern_index + 2 < pattern.len()
                && pattern[pattern_index + 1] == u16::from(b'-')
                && pattern[pattern_index + 2] != u16::from(b']')
            {
                in_character_class = true;
                parsed.push(i32::from(current));
                pattern_index += 1;
            } else {
                parsed.push(i32::from(current));
                parsed.push(i32::from(current));
            }
        } else if in_range {
            let range_end = pattern[pattern_index..]
                .iter()
                .position(|character| *character == u16::from(b'}'))
                .map(|offset| pattern_index + offset)
                .ok_or_else(|| "advanced range is not terminated".to_owned())?;
            let range = String::from_utf16(&pattern[pattern_index..range_end])
                .map_err(|_| "advanced range is not valid UTF-16".to_owned())?;
            let (minimum, maximum) = if let Some(comma) = range.find(',') {
                let minimum = parse_range_number(&range[..comma])?;
                let maximum = if comma + 1 == range.len() {
                    i32::MAX
                } else {
                    parse_range_number(&range[comma + 1..])?
                };
                (minimum, maximum)
            } else {
                let exact = parse_range_number(&range)?;
                (exact, exact)
            };
            if minimum > maximum {
                return Err("advanced range minimum exceeds maximum".to_owned());
            }
            parsed.push(minimum);
            parsed.push(maximum);
            pattern_index = range_end;
            continue;
        } else if add_literal {
            parsed.push(i32::from(current));
        }
        pattern_index += 1;
    }
    if in_set {
        return Err("advanced set is not terminated".to_owned());
    }
    Ok(parsed)
}

fn parse_range_number(value: &str) -> Result<i32, String> {
    value
        .parse::<i32>()
        .map_err(|_| "advanced range number is malformed".to_owned())
}

fn is_modifier(value: i32) -> bool {
    matches!(
        value,
        MODIFIER_ONE_OR_MORE | MODIFIER_ZERO_OR_MORE | MODIFIER_RANGE_START | MODIFIER_RANGE_STOP
    )
}

fn match_advanced_glob(pattern: &[i32], value: &[u16]) -> bool {
    let mut pattern_index: usize = 0;
    let mut value_index: usize = 0;
    while pattern_index < pattern.len() {
        let pattern_character = pattern[pattern_index];
        let (token_type, token_start, token_end) = match pattern_character {
            TOKEN_ANY => {
                pattern_index += 1;
                (TokenType::Any, 0, 0)
            }
            TOKEN_SET_START | TOKEN_INVERSE_SET_START => {
                let token_type = if pattern_character == TOKEN_SET_START {
                    TokenType::Set
                } else {
                    TokenType::InverseSet
                };
                let token_start = pattern_index + 1;
                pattern_index += 1;
                while pattern_index < pattern.len() && pattern[pattern_index] != TOKEN_SET_STOP {
                    pattern_index += 1;
                }
                let token_end = pattern_index.saturating_sub(1);
                pattern_index += 1;
                (token_type, token_start, token_end)
            }
            _ => {
                let token_start = pattern_index;
                pattern_index += 1;
                (TokenType::Literal, token_start, token_start)
            }
        };
        let (minimum, maximum) = match pattern.get(pattern_index).copied() {
            Some(MODIFIER_ZERO_OR_MORE) => {
                pattern_index += 1;
                (0, i32::MAX)
            }
            Some(MODIFIER_ONE_OR_MORE) => {
                pattern_index += 1;
                (1, i32::MAX)
            }
            Some(MODIFIER_RANGE_START) => {
                let Some(minimum) = pattern.get(pattern_index + 1).copied() else {
                    return false;
                };
                let Some(maximum) = pattern.get(pattern_index + 2).copied() else {
                    return false;
                };
                pattern_index += 4;
                (minimum, maximum)
            }
            _ => (1, 1),
        };
        if minimum > maximum {
            return false;
        }
        let mut matched = 0;
        while matched < maximum
            && token_matches(
                value,
                value_index.saturating_add(usize::try_from(matched).unwrap_or(usize::MAX)),
                token_type,
                pattern,
                token_start,
                token_end,
            )
        {
            matched += 1;
        }
        if matched < minimum {
            return false;
        }
        let Ok(matched) = usize::try_from(matched) else {
            return false;
        };
        value_index = value_index.saturating_add(matched);
    }
    pattern_index >= pattern.len() && value_index >= value.len()
}

#[derive(Clone, Copy)]
enum TokenType {
    Literal,
    Any,
    Set,
    InverseSet,
}

fn token_matches(
    value: &[u16],
    value_index: usize,
    token_type: TokenType,
    pattern: &[i32],
    token_start: usize,
    token_end: usize,
) -> bool {
    let Some(character) = value.get(value_index).copied().map(i32::from) else {
        return false;
    };
    match token_type {
        TokenType::Any => true,
        TokenType::Literal => pattern.get(token_start).copied() == Some(character),
        TokenType::Set | TokenType::InverseSet => {
            let mut found = false;
            let mut index = token_start;
            while index < token_end {
                let Some(start) = pattern.get(index).copied() else {
                    return false;
                };
                let Some(end) = pattern.get(index + 1).copied() else {
                    return false;
                };
                if (start..=end).contains(&character) {
                    found = true;
                    break;
                }
                index += 2;
            }
            matches!(token_type, TokenType::Set) == found
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_glob_matches_android_star_dot_and_escape_rules() {
        assert!(simple_glob_matches("ab*c", "abbbc"));
        assert!(simple_glob_matches("a.*", "anything"));
        assert!(simple_glob_matches(r"a\*b", "a*b"));
        assert!(!simple_glob_matches("ab*c", "accc"));
    }

    #[test]
    fn advanced_glob_matches_sets_inverse_sets_and_ranges_without_backtracking() {
        assert!(advanced_glob_matches("[a-c]+[0-9]{2,3}", "abc12"));
        assert!(advanced_glob_matches("[^a]{2}", "bc"));
        assert!(!advanced_glob_matches("[^a]+", "ba"));
        assert!(!advanced_glob_matches(".*a", "ba"));
    }

    #[test]
    fn advanced_glob_validation_rejects_aosp_structural_errors() {
        assert!(validate_advanced_glob("[]").is_err());
        assert!(validate_advanced_glob("[abc").is_err());
        assert!(validate_advanced_glob("a{3,2}").is_err());
        assert!(validate_advanced_glob("*").is_err());
        assert!(validate_advanced_glob("a\\").is_err());
    }
}
