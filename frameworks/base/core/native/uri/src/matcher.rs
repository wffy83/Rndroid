// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original UriMatcher insertion-ordered tree. No wildcard backtracking or
//! URI normalization is added to the two actual DictionaryProvider matchers.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::Uri;
use native_handler_runtime::CallbackFailure;

enum Which { Root, Exact, Number, Text }
/// Original UriMatcher node, including its own mCode and ordered child objects.
pub struct UriMatcher { code: i32, which: Which, text: Option<Vec<u16>>, children: Vec<Self> }
impl UriMatcher {
    /// Original root constructor accepts its supplied code unchanged.
    pub fn new(code: i32) -> Self { Self { code, which: Which::Root, text: None, children: Vec::new() } }
    /// Original code validation and String.split("/") limit-zero path tokenization.
    pub fn add_uri(&mut self, authority: Option<&[u16]>, path: Option<&[u16]>, code: i32)
        -> Result<(), CallbackFailure> {
        if code < 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&
                format!("code {code} is invalid: it must be positive").to_utf16_vec())));
        }
        let mut parts = path.map_or_else(Vec::new, |path| {
            let path = if path.len() > 1 && path[0] == 0x2f { &path[1..] } else { path };
            let mut tokens: Vec<_> = path.split(|unit| *unit == 0x2f).collect();
            if !path.is_empty() { while tokens.last().map_or(false, |token| token.is_empty()) { tokens.pop(); } }
            tokens
        });
        parts.insert(0, authority.unwrap_or_default());
        let mut node = self;
        for (index, token) in parts.into_iter().enumerate() {
            // Null authority fails at token.equals/createChild, after code/path prefix.
            if index == 0 && authority.is_none() { return Err(native_throwable_sdk::null_pointer_failure()); }
            let child = node.children.iter().position(|child| child.text.as_deref() == Some(token));
            let index = child.unwrap_or_else(|| {
                let which = match token { [0x23] => Which::Number, [0x2a] => Which::Text, _ => Which::Exact };
                node.children.push(Self { code: -1, which, text: Some(token.to_vec()), children: Vec::new() });
                node.children.len() - 1
            });
            node = &mut node.children[index];
        }
        node.code = code; Ok(())
    }
    /// Original first matching child, with a separate authority read after empty-path gate.
    pub fn matches(&self, uri: &Uri) -> Result<i32, CallbackFailure> {
        let path = uri.path_segments()?;
        if path.is_empty() && uri.authority()?.is_none() { return Ok(self.code); }
        let authority = uri.authority()?;
        let mut node = self;
        for token in std::iter::once(authority.as_deref()).chain(path.iter().map(|part| Some(part.as_slice()))) {
            let mut matched = None;
            for child in &node.children {
                let accepted = match child.which {
                    Which::Exact => child.text.as_deref() == token,
                    Which::Number => token.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .iter().all(|unit| (0x30..=0x39).contains(unit)),
                    Which::Text => true, Which::Root => false,
                };
                if accepted { matched = Some(child); break; }
            }
            let Some(child) = matched else { return Ok(-1); }; node = child;
        }
        Ok(node.code)
    }
}
