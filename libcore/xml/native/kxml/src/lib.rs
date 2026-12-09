/* Copyright (c) 2002,2003, Stefan Haustein, Oberhausen, Rhld., Germany
 *
 * Permission is hereby granted, free of charge, to any person obtaining a copy
 * of this software and associated documentation files (the "Software"), to deal
 * in the Software without restriction, including without limitation the rights
 * to use, copy, modify, merge, publish, distribute, sublicense, and/or
 * sell copies of the Software, and to permit persons to whom the Software is
 * furnished to do so, subject to the following conditions:
 *
 * The  above copyright notice and this permission notice shall be included in
 * all copies or substantial portions of the Software.
 *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
 * IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
 * FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
 * AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
 * LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
 * FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS
 * IN THE SOFTWARE. */
// SPDX-License-Identifier: MIT
//! libcore/xml/src/main/java/com/android/org/kxml2/io/KXmlSerializer.java.
//! Original UTF-16 serializer, once in core-libart. Java's Writer wrapper for
//! byte output folds into CoreOj's same StreamEncoder; no codec is copied here.
use crate::native_char_array_storage::CharArray;
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk as throwable;
use std::{cell::RefCell, rc::Rc, sync::Arc};
type Result<T> = std::result::Result<T, CallbackFailure>;
type Text = Arc<[u16]>;
const BUFFER_LEN: i32 = 8192;
const INDENT: &str = "http://xmlpull.org/v1/doc/features.html#indent-output";
fn equals_ascii(text: Option<&[u16]>, ascii: &str) -> bool {
    text.map_or(false, |text| {
        text.len() == ascii.len()
            && text
                .iter()
                .zip(ascii.bytes())
                .all(|(&a, b)| a == u16::from(b))
    })
}
fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}
fn owned(text: &[u16]) -> Result<Text> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(text.len())
        .map_err(|_| throwable::out_of_memory_failure())?;
    copy.extend_from_slice(text);
    Ok(Arc::from(copy.into_boxed_slice()))
}
fn resize<T: Clone>(values: &mut Vec<T>, length: usize, value: T) -> Result<()> {
    values
        .try_reserve_exact(length.saturating_sub(values.len()))
        .map_err(|_| throwable::out_of_memory_failure())?;
    values.resize(length, value);
    Ok(())
}
fn argument(text: &str) -> CallbackFailure {
    throwable::illegal_argument_message(Some(&units(text)))
}
fn state(text: &str) -> CallbackFailure {
    throwable::illegal_state_message(Some(&units(text)))
}
fn runtime(text: &str) -> CallbackFailure {
    throwable::runtime_exception_message(Some(&units(text)))
}
fn index(index: i32, length: usize) -> CallbackFailure {
    throwable::array_index_out_of_bounds_message(Some(&units(&format!(
        "length={length}; index={index}"
    ))))
}
fn nullable(text: Option<&[u16]>) -> Result<&[u16]> {
    text.ok_or_else(throwable::null_pointer_failure)
}
/// Original Writer.write(char[],off,len) and flush projection. Concrete IO,
/// synchronization and errors stay with the same original Writer owner.
pub trait Writer {
    /// # Safety
    /// Preserve the actual receiver and array-alias conditions through IO.
    unsafe fn write(&self, chars: &CharArray, count: i32) -> Result<()>;
    /// # Safety
    /// Preserve the same actual receiver conditions through flush.
    unsafe fn flush(&self) -> Result<()>;
}
/// A language projection of the actual OutputStream argument and the fixed
/// CoreOj OutputStreamWriter constructor. This is per argument, with no lookup,
/// registry, selectable provider, converter or formatting state in XML.
/// # Safety
/// Implementations must call the canonical CoreOj constructor exactly once,
/// retaining this same original OutputStream and its original error/IO behavior.
/// The returned Writer must own the original stream through its last use.
pub unsafe trait ByteOutput {
    /// Original named/default-charset OutputStreamWriter construction.
    fn open_writer(&self, encoding: Option<&[u16]>) -> Result<Rc<dyn Writer>>;
}
struct Fields {
    pos: i32,
    writer: Option<Rc<dyn Writer>>,
    pending: bool,
    auto: i32,
    depth: i32,
    elements: Vec<Option<Text>>,
    counts: Vec<i32>,
    namespaces: Vec<Option<Text>>,
    indent: Vec<bool>,
    unicode: bool,
    encoding: Option<Text>,
}
/// Original unsynchronized serializer. Each instance stays with its Native
/// caller; short data loans end before IO, error construction and reentry.
/// - text / owned same fixed char[] / append buffer and virtual Writer argument / instance or escaped array's final holder.
/// - writer / owned same Writer or folded OutputStreamWriter / original output / setOutput replacement or final release; never implicit flush/close.
/// - elements / owned immutable UTF-16 namespace/prefix/name / original element stack / overwritten stack slots or final release.
/// - namespaces / owned immutable UTF-16 prefix/URI / namespace stack, including retired slots / overwrite or final release.
/// - counts, indent / owned primitive arrays / namespace scope and formatting / original growth replacement or final release.
/// - encoding / owned immutable UTF-16 name / declaration state / successful assignment or final release.
pub struct KXmlSerializer {
    text: CharArray,
    fields: RefCell<Fields>,
}
impl KXmlSerializer {
    /// Original default constructor, including its initial array sizes.
    pub fn new() -> Result<Self> {
        let text = CharArray::new(BUFFER_LEN)?;
        let (mut elements, mut counts, mut namespaces, mut indent) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        resize(&mut elements, 12, None)?;
        resize(&mut counts, 4, 0)?;
        resize(&mut namespaces, 8, None)?;
        resize(&mut indent, 4, false)?;
        Ok(Self {
            text,
            fields: RefCell::new(Fields {
                pos: 0,
                writer: None,
                pending: false,
                auto: 0,
                depth: 0,
                elements,
                counts,
                namespaces,
                indent,
                unicode: false,
                encoding: None,
            }),
        })
    }
    fn depth(&self) -> i32 {
        self.fields.borrow().depth
    }
    fn pending(&self) -> bool {
        self.fields.borrow().pending
    }
    fn count(&self, index_: i32) -> Result<i32> {
        let (value, length) = {
            let fields = self.fields.borrow();
            (
                fields.counts.get(index_ as usize).copied(),
                fields.counts.len(),
            )
        };
        value.ok_or_else(|| index(index_, length))
    }
    fn put_count(&self, index_: i32, value: i32) -> Result<()> {
        let written = {
            let mut fields = self.fields.borrow_mut();
            match fields.counts.get_mut(index_ as usize) {
                Some(slot) => {
                    *slot = value;
                    true
                }
                None => false,
            }
        };
        if written {
            Ok(())
        } else {
            let length = self.fields.borrow().counts.len();
            Err(index(index_, length))
        }
    }
    fn stack(&self, element: bool, index_: i32) -> Result<Option<Text>> {
        let (value, length) = {
            let fields = self.fields.borrow();
            let stack = if element {
                &fields.elements
            } else {
                &fields.namespaces
            };
            (stack.get(index_ as usize).cloned(), stack.len())
        };
        value.ok_or_else(|| index(index_, length))
    }
    fn indented(&self, index_: i32) -> Result<bool> {
        let (value, length) = {
            let fields = self.fields.borrow();
            (
                fields.indent.get(index_ as usize).copied(),
                fields.indent.len(),
            )
        };
        value.ok_or_else(|| index(index_, length))
    }
    fn put_indent(&self, index_: i32, value: bool) -> Result<()> {
        let written = {
            let mut fields = self.fields.borrow_mut();
            match fields.indent.get_mut(index_ as usize) {
                Some(slot) => {
                    *slot = value;
                    true
                }
                None => false,
            }
        };
        if written {
            Ok(())
        } else {
            let length = self.fields.borrow().indent.len();
            Err(index(index_, length))
        }
    }
    unsafe fn append_char(&self, value: u16) -> Result<()> {
        if self.fields.borrow().pos >= BUFFER_LEN {
            self.flush_buffer()?;
        }
        let pos = self.fields.borrow().pos;
        self.fields.borrow_mut().pos = pos.wrapping_add(1);
        self.text.set(pos, value)?;
        Ok(())
    }
    unsafe fn append(&self, text: Option<&[u16]>) -> Result<()> {
        let text = nullable(text)?;
        let mut offset = 0;
        while offset < text.len() {
            if self.fields.borrow().pos == BUFFER_LEN {
                self.flush_buffer()?;
            }
            let pos = self.fields.borrow().pos;
            let count = ((BUFFER_LEN - pos) as usize).min(text.len() - offset);
            self.text
                .copy_string(pos, Some(text), offset as i32, (offset + count) as i32)?;
            offset += count;
            self.fields.borrow_mut().pos = pos + count as i32;
        }
        Ok(())
    }
    unsafe fn ascii(&self, text: &str) -> Result<()> {
        for byte in text.bytes() {
            self.append_char(u16::from(byte))?;
        }
        Ok(())
    }
    unsafe fn append_spaces(&self, mut length: i32) -> Result<()> {
        while length > 0 {
            if self.fields.borrow().pos == BUFFER_LEN {
                self.flush_buffer()?;
            }
            let pos = self.fields.borrow().pos;
            let batch = (BUFFER_LEN - pos).min(length);
            self.text
                .with_units_mut(|text| text[pos as usize..(pos + batch) as usize].fill(32));
            length -= batch;
            self.fields.borrow_mut().pos = pos + batch;
        }
        Ok(())
    }
    unsafe fn flush_buffer(&self) -> Result<()> {
        if self.fields.borrow().pos > 0 {
            let writer = { self.fields.borrow().writer.clone() }
                .ok_or_else(throwable::null_pointer_failure)?;
            let pos = self.fields.borrow().pos;
            writer.write(&self.text, pos)?;
            // The original field is read again after each virtual operation.
            let writer = { self.fields.borrow().writer.clone() }
                .ok_or_else(throwable::null_pointer_failure)?;
            writer.flush()?;
            self.fields.borrow_mut().pos = 0;
        }
        Ok(())
    }
    unsafe fn check(&self, close: bool) -> Result<()> {
        if !self.pending() {
            return Ok(());
        }
        {
            let mut fields = self.fields.borrow_mut();
            fields.depth = fields.depth.wrapping_add(1);
            fields.pending = false;
        }
        let depth = self.depth();
        if self.fields.borrow().indent.len() <= depth as usize {
            let mut grown = Vec::new();
            resize(&mut grown, (depth + 4) as usize, false)?;
            {
                let fields = self.fields.borrow();
                grown[..depth as usize].copy_from_slice(&fields.indent[..depth as usize]);
            }
            self.fields.borrow_mut().indent = grown;
        }
        self.put_indent(depth, self.indented(depth - 1)?)?;
        let mut i = self.count(depth - 1)?;
        while i < self.count(self.depth())? {
            self.ascii(" xmlns")?;
            let prefix = self
                .stack(false, i * 2)?
                .ok_or_else(throwable::null_pointer_failure)?;
            if !prefix.is_empty() {
                self.append_char(58)?;
                let prefix = self.stack(false, i * 2)?;
                self.append(prefix.as_deref())?;
            } else {
                let namespace = self
                    .get_namespace()?
                    .ok_or_else(throwable::null_pointer_failure)?;
                if namespace.is_empty() {
                    let namespace = self
                        .stack(false, i * 2 + 1)?
                        .ok_or_else(throwable::null_pointer_failure)?;
                    if !namespace.is_empty() {
                        return Err(state(
                            "Cannot set default namespace for elements in no namespace",
                        ));
                    }
                }
            }
            self.ascii("=\"")?;
            let namespace = self.stack(false, i * 2 + 1)?;
            self.write_escaped(namespace.as_deref(), 34)?;
            self.append_char(34)?;
            i += 1;
        }
        let depth = self.depth();
        if self.fields.borrow().counts.len() <= (depth + 1) as usize {
            let mut grown = Vec::new();
            resize(&mut grown, (depth + 8) as usize, 0)?;
            {
                let fields = self.fields.borrow();
                grown[..(depth + 1) as usize]
                    .copy_from_slice(&fields.counts[..(depth + 1) as usize]);
            }
            self.fields.borrow_mut().counts = grown;
        }
        self.put_count(depth + 1, self.count(depth)?)?;
        self.ascii(if close { " />" } else { ">" })
    }
    unsafe fn write_escaped(&self, text: Option<&[u16]>, quote: i32) -> Result<()> {
        let text = nullable(text)?;
        let mut i = 0;
        while i < text.len() {
            let c = text[i];
            match c {
                9 | 10 | 13 => {
                    if quote == -1 {
                        self.append_char(c)?
                    } else {
                        self.ascii(&format!("&#{c};"))?
                    }
                }
                38 => self.ascii("&amp;")?,
                62 => self.ascii("&gt;")?,
                60 => self.ascii("&lt;")?,
                _ if i32::from(c) == quote => {
                    self.ascii(if c == 34 { "&quot;" } else { "&apos;" })?
                }
                _ if (32..=0xd7ff).contains(&c) || (0xe000..=0xfffd).contains(&c) => {
                    if self.fields.borrow().unicode || c < 127 {
                        self.append_char(c)?
                    } else {
                        self.ascii(&format!("&#{c};"))?
                    }
                }
                0xd800..=0xdbff if i + 1 < text.len() => {
                    self.write_surrogate(c, text[i + 1])?;
                    i += 1;
                }
                _ => return Err(argument(&format!("Illegal character (U+{c:x})"))),
            }
            i += 1;
        }
        Ok(())
    }
    unsafe fn write_surrogate(&self, high: u16, low: u16) -> Result<()> {
        if !(0xdc00..=0xdfff).contains(&low) {
            return Err(argument(&format!(
                "Bad surrogate pair (U+{high:x} U+{low:x})"
            )));
        }
        let code = 0x10000 + ((u32::from(high) - 0xd800) << 10) + u32::from(low) - 0xdc00;
        self.ascii(&format!("&#{code};"))
    }
    /// Original setOutput(Writer), including reset omissions: buffer position,
    /// declaration encoding and indentation entries deliberately survive.
    pub fn set_output_writer(&self, writer: Option<Rc<dyn Writer>>) -> Result<()> {
        self.set_output(writer)
    }
    fn set_output(&self, writer: Option<Rc<dyn Writer>>) -> Result<()> {
        let retired = { std::mem::replace(&mut self.fields.borrow_mut().writer, writer) };
        drop(retired);
        self.put_count(0, 2)?;
        self.put_count(1, 2)?;
        let names = [
            owned(&[])?,
            owned(&[])?,
            owned(&units("xml"))?,
            owned(&units("http://www.w3.org/XML/1998/namespace"))?,
        ];
        {
            let mut fields = self.fields.borrow_mut();
            for (slot, name) in fields.namespaces.iter_mut().zip(names) {
                *slot = Some(name)
            }
            fields.pending = false;
            fields.auto = 0;
            fields.depth = 0;
            fields.unicode = false;
        }
        Ok(())
    }
    /// Original setOutput(OutputStream,String), using CoreOj's sole converter.
    pub fn set_output_stream(
        &self,
        output: Option<&dyn ByteOutput>,
        encoding: Option<&[u16]>,
    ) -> Result<()> {
        let output = output.ok_or_else(|| argument("os == null"))?;
        let writer = output.open_writer(encoding)?;
        self.set_output(Some(writer))?;
        self.fields.borrow_mut().encoding = encoding.map(owned).transpose()?;
        if let Some(encoding) = encoding {
            if utf_encoding(encoding) {
                self.fields.borrow_mut().unicode = true;
            }
        }
        Ok(())
    }
    /// Original indent-output query; every other name, including null, is false.
    pub fn get_feature(&self, name: Option<&[u16]>) -> Result<bool> {
        if equals_ascii(name, INDENT) {
            self.indented(self.depth())
        } else {
            Ok(false)
        }
    }
    /// Original unsupported names throw RuntimeException, not a parser exception.
    pub fn set_feature(&self, name: Option<&[u16]>, value: bool) -> Result<()> {
        if equals_ascii(name, INDENT) {
            self.put_indent(self.depth(), value)
        } else {
            Err(runtime("Unsupported Feature"))
        }
    }
    /// All original properties are unsupported; the name is not evaluated.
    pub fn get_property(&self, _name: Option<&[u16]>) -> Result<()> {
        Err(runtime("Unsupported property"))
    }
    /// The actual property's String.valueOf/toString runs at its original point.
    /// Passing a closure preserves arbitrary owner-defined toString side effects
    /// and failures without creating a VM Object/property compatibility layer.
    pub fn set_property(
        &self,
        _name: Option<&[u16]>,
        value: impl FnOnce() -> Result<Option<Vec<u16>>>,
    ) -> Result<()> {
        let value = value()?;
        let value = value.as_deref().unwrap_or(&[110, 117, 108, 108]);
        let mut message = units("Unsupported Property:");
        message
            .try_reserve(value.len())
            .map_err(|_| throwable::out_of_memory_failure())?;
        message.extend_from_slice(value);
        Err(throwable::runtime_exception_message(Some(&message)))
    }
    /// Namespace lookup, preserving the original reverse scan and shadow check.
    /// # Safety
    /// Preserve output and escaped char[]/byte[] serialization through implicit IO.
    pub unsafe fn get_prefix(
        &self,
        namespace: Option<&[u16]>,
        create: bool,
    ) -> Result<Option<Text>> {
        match self.prefix(namespace, false, create) {
            Err(error)
                if throwable::has_catch_membership(
                    &error,
                    throwable::CatchMembership::IOException,
                ) =>
            {
                let text = throwable::callback_failure_to_string(&error)?;
                Err(throwable::runtime_exception_message(Some(&text)))
            }
            other => other,
        }
    }
    unsafe fn prefix(
        &self,
        namespace: Option<&[u16]>,
        include_default: bool,
        create: bool,
    ) -> Result<Option<Text>> {
        let mut i = self
            .count(self.depth() + 1)?
            .wrapping_mul(2)
            .wrapping_sub(2);
        while i >= 0 {
            let uri = self
                .stack(false, i + 1)?
                .ok_or_else(throwable::null_pointer_failure)?;
            if Some(uri.as_ref()) == namespace {
                let prefix = self
                    .stack(false, i)?
                    .ok_or_else(throwable::null_pointer_failure)?;
                if include_default || !prefix.is_empty() {
                    let mut candidate = Some(prefix);
                    let mut j = i + 2;
                    while j < self.count(self.depth() + 1)?.wrapping_mul(2) {
                        let later = self
                            .stack(false, j)?
                            .ok_or_else(throwable::null_pointer_failure)?;
                        if candidate.as_deref() == Some(later.as_ref()) {
                            candidate = None;
                            break;
                        }
                        j += 1;
                    }
                    if candidate.is_some() {
                        return Ok(candidate);
                    }
                }
            }
            i -= 2;
        }
        if !create {
            return Ok(None);
        }
        let namespace = nullable(namespace)?;
        let prefix = if namespace.is_empty() {
            owned(&[])?
        } else {
            loop {
                let auto = self.fields.borrow().auto;
                self.fields.borrow_mut().auto = auto.wrapping_add(1);
                let candidate = owned(&units(&format!("n{auto}")))?;
                let mut collision = false;
                let mut i = self
                    .count(self.depth() + 1)?
                    .wrapping_mul(2)
                    .wrapping_sub(2);
                while i >= 0 {
                    if self.stack(false, i)?.as_deref() == Some(candidate.as_ref()) {
                        collision = true;
                        break;
                    }
                    i -= 2;
                }
                if !collision {
                    break candidate;
                }
            }
        };
        let pending = self.pending();
        self.fields.borrow_mut().pending = false;
        self.set_prefix(Some(&prefix), Some(namespace))?;
        self.fields.borrow_mut().pending = pending;
        Ok(Some(prefix))
    }
    /// Original setPrefix normalizes nulls and closes a pending tag first.
    /// # Safety
    /// Same output/array conditions as get_prefix.
    pub unsafe fn set_prefix(
        &self,
        prefix: Option<&[u16]>,
        namespace: Option<&[u16]>,
    ) -> Result<()> {
        self.check(false)?;
        let prefix = prefix.unwrap_or(&[]);
        let namespace = namespace.unwrap_or(&[]);
        if self.prefix(Some(namespace), true, false)?.as_deref() == Some(prefix) {
            return Ok(());
        }
        let depth = self.depth();
        let count = self.count(depth + 1)?;
        self.put_count(depth + 1, count.wrapping_add(1))?;
        let pos = count.wrapping_shl(1);
        if self.fields.borrow().namespaces.len() < (pos + 1) as usize {
            let length = self.fields.borrow().namespaces.len() + 16;
            let mut grown = Vec::new();
            resize(&mut grown, length, None)?;
            {
                let fields = self.fields.borrow();
                grown[..pos as usize].clone_from_slice(&fields.namespaces[..pos as usize]);
            }
            self.fields.borrow_mut().namespaces = grown;
        }
        let prefix = owned(prefix)?;
        let namespace = owned(namespace)?;
        {
            let mut fields = self.fields.borrow_mut();
            fields.namespaces[pos as usize] = Some(prefix);
            fields.namespaces[pos as usize + 1] = Some(namespace);
        }
        Ok(())
    }
    /// Original logical depth includes an unclosed pending start tag.
    pub fn get_depth(&self) -> i32 {
        let fields = self.fields.borrow();
        if fields.pending {
            fields.depth.wrapping_add(1)
        } else {
            fields.depth
        }
    }
    /// Same namespace retained by the current element, including null versus empty.
    pub fn get_namespace(&self) -> Result<Option<Text>> {
        let depth = self.get_depth();
        if depth == 0 {
            Ok(None)
        } else {
            self.stack(true, depth * 3 - 3)
        }
    }
    /// Same current element local name.
    pub fn get_name(&self) -> Result<Option<Text>> {
        let depth = self.get_depth();
        if depth == 0 {
            Ok(None)
        } else {
            self.stack(true, depth * 3 - 1)
        }
    }
    /// # Safety
    /// Same output/array conditions as get_prefix, through all implicit flushes.
    pub unsafe fn start_document(
        &self,
        encoding: Option<&[u16]>,
        standalone: Option<bool>,
    ) -> Result<()> {
        self.ascii("<?xml version='1.0' ")?;
        if let Some(encoding) = encoding {
            self.fields.borrow_mut().encoding = Some(owned(encoding)?);
            if utf_encoding(encoding) {
                self.fields.borrow_mut().unicode = true;
            }
        }
        let has_encoding = self.fields.borrow().encoding.is_some();
        if has_encoding {
            self.ascii("encoding='")?;
            let encoding = self.fields.borrow().encoding.clone();
            self.append(encoding.as_deref())?;
            self.ascii("' ")?;
        }
        if let Some(standalone) = standalone {
            self.ascii("standalone='")?;
            self.ascii(if standalone { "yes" } else { "no" })?;
            self.ascii("' ")?;
        }
        self.ascii("?>")
    }
    /// # Safety
    /// Same output/array conditions as get_prefix.
    pub unsafe fn start_tag(
        &self,
        namespace: Option<&[u16]>,
        name: Option<&[u16]>,
    ) -> Result<&Self> {
        self.check(false)?;
        if self.indented(self.depth())? {
            self.ascii("\r\n")?;
            self.append_spaces(self.depth().wrapping_mul(2))?;
        }
        let esp = self.depth().wrapping_mul(3);
        if self.fields.borrow().elements.len() < (esp + 3) as usize {
            let length = self.fields.borrow().elements.len() + 12;
            let mut grown = Vec::new();
            resize(&mut grown, length, None)?;
            {
                let fields = self.fields.borrow();
                grown[..esp as usize].clone_from_slice(&fields.elements[..esp as usize]);
            }
            self.fields.borrow_mut().elements = grown;
        }
        let prefix = if namespace.is_none() {
            owned(&[])?
        } else {
            self.prefix(namespace, true, true)?
                .ok_or_else(throwable::null_pointer_failure)?
        };
        if namespace == Some(&[]) {
            let mut i = self.count(self.depth())?;
            while i < self.count(self.depth() + 1)? {
                let prefix = self
                    .stack(false, i * 2)?
                    .ok_or_else(throwable::null_pointer_failure)?;
                if prefix.is_empty()
                    && !self
                        .stack(false, i * 2 + 1)?
                        .ok_or_else(throwable::null_pointer_failure)?
                        .is_empty()
                {
                    return Err(state(
                        "Cannot set default namespace for elements in no namespace",
                    ));
                }
                i += 1;
            }
        }
        let ns = namespace.map(owned).transpose()?;
        let name_owned = name.map(owned).transpose()?;
        {
            let mut fields = self.fields.borrow_mut();
            fields.elements[esp as usize] = ns;
            fields.elements[esp as usize + 1] = Some(prefix.clone());
            fields.elements[esp as usize + 2] = name_owned;
        }
        self.append_char(60)?;
        if !prefix.is_empty() {
            self.append(Some(&prefix))?;
            self.append_char(58)?;
        }
        self.append(name)?;
        self.fields.borrow_mut().pending = true;
        Ok(self)
    }
    /// # Safety
    /// Same output/array conditions as get_prefix.
    pub unsafe fn attribute(
        &self,
        namespace: Option<&[u16]>,
        name: Option<&[u16]>,
        value: Option<&[u16]>,
    ) -> Result<&Self> {
        if !self.pending() {
            return Err(state("illegal position for attribute"));
        }
        let namespace = namespace.unwrap_or(&[]);
        let prefix = if namespace.is_empty() {
            owned(&[])?
        } else {
            self.prefix(Some(namespace), false, true)?
                .ok_or_else(throwable::null_pointer_failure)?
        };
        self.append_char(32)?;
        if !prefix.is_empty() {
            self.append(Some(&prefix))?;
            self.append_char(58)?;
        }
        self.append(name)?;
        self.append_char(61)?;
        let value = nullable(value)?;
        let quote = if value.contains(&34) { 39 } else { 34 };
        self.append_char(quote)?;
        self.write_escaped(Some(value), i32::from(quote))?;
        self.append_char(quote)?;
        Ok(self)
    }
    /// # Safety
    /// Same output/array conditions as get_prefix.
    pub unsafe fn end_tag(&self, namespace: Option<&[u16]>, name: Option<&[u16]>) -> Result<&Self> {
        if !self.pending() {
            let depth = self.depth();
            self.fields.borrow_mut().depth = depth.wrapping_sub(1);
        }
        let depth = self.depth();
        let element = self.stack(true, depth * 3)?;
        let mismatch = if namespace.is_none() {
            element.is_some()
        } else {
            namespace != element.as_deref()
        };
        let mismatch = mismatch || {
            let element = self
                .stack(true, depth * 3 + 2)?
                .ok_or_else(throwable::null_pointer_failure)?;
            Some(element.as_ref()) != name
        };
        if mismatch {
            let mut message = units("</{");
            message.extend_from_slice(namespace.unwrap_or(&[110, 117, 108, 108]));
            message.extend(units("}"));
            message.extend_from_slice(name.unwrap_or(&[110, 117, 108, 108]));
            message.extend(units("> does not match start"));
            return Err(throwable::illegal_argument_message(Some(&message)));
        }
        if self.pending() {
            self.check(true)?;
            let depth = self.depth();
            self.fields.borrow_mut().depth = depth.wrapping_sub(1);
        } else {
            if self.indented(self.depth() + 1)? {
                self.ascii("\r\n")?;
                self.append_spaces(self.depth().wrapping_mul(2))?;
            }
            self.ascii("</")?;
            let prefix = self
                .stack(true, self.depth() * 3 + 1)?
                .ok_or_else(throwable::null_pointer_failure)?;
            if !prefix.is_empty() {
                self.append(Some(&prefix))?;
                self.append_char(58)?;
            }
            self.append(name)?;
            self.append_char(62)?;
        }
        self.put_count(self.depth() + 1, self.count(self.depth())?)?;
        Ok(self)
    }
    /// # Safety
    /// Same output/array conditions as get_prefix.
    pub unsafe fn text(&self, text: Option<&[u16]>) -> Result<&Self> {
        self.check(false)?;
        self.put_indent(self.depth(), false)?;
        self.write_escaped(text, -1)?;
        Ok(self)
    }
    /// Original new String(char[],start,len) before text's side effects.
    /// # Safety
    /// Same output/array conditions as get_prefix.
    pub unsafe fn text_chars(
        &self,
        text: Option<&CharArray>,
        start: i32,
        length: i32,
    ) -> Result<&Self> {
        if start < 0 || length < 0 {
            let total = text.ok_or_else(throwable::null_pointer_failure)?.len();
            return Err(throwable::string_index_out_of_bounds_message(Some(&units(
                &format!("length={total}; regionStart={start}; regionLength={length}"),
            ))));
        }
        let text = text.ok_or_else(throwable::null_pointer_failure)?;
        let total = text.len();
        if length > total.wrapping_sub(start) {
            return Err(throwable::string_index_out_of_bounds_message(Some(&units(
                &format!("length={total}; regionStart={start}; regionLength={length}"),
            ))));
        }
        let units = text.snapshot(start, length)?;
        self.text(Some(&units))
    }
    /// # Safety
    /// Same output/array conditions as get_prefix.
    pub unsafe fn cdsect(&self, data: Option<&[u16]>) -> Result<()> {
        self.check(false)?;
        let data = nullable(data)?;
        let mut replaced = Vec::new();
        replaced
            .try_reserve(data.len())
            .map_err(|_| throwable::out_of_memory_failure())?;
        let mut i = 0;
        while i < data.len() {
            if data.get(i..i + 3) == Some(&[93, 93, 62]) {
                replaced
                    .try_reserve(15)
                    .map_err(|_| throwable::out_of_memory_failure())?;
                replaced.extend(units("]]]]><![CDATA[>"));
                i += 3;
            } else {
                replaced
                    .try_reserve(1)
                    .map_err(|_| throwable::out_of_memory_failure())?;
                replaced.push(data[i]);
                i += 1;
            }
        }
        self.ascii("<![CDATA[")?;
        let mut i = 0;
        while i < replaced.len() {
            let c = replaced[i];
            if (32..=0xd7ff).contains(&c)
                || matches!(c, 9 | 10 | 13)
                || (0xe000..=0xfffd).contains(&c)
            {
                self.append_char(c)?;
            } else if (0xd800..=0xdbff).contains(&c) && i + 1 < replaced.len() {
                self.ascii("]]>")?;
                i += 1;
                self.write_surrogate(c, replaced[i])?;
                self.ascii("<![CDATA[")?;
            } else {
                return Err(argument(&format!("Illegal character (U+{c:x})")));
            }
            i += 1;
        }
        self.ascii("]]>")
    }
    /// # Safety
    /// Same output/array conditions as get_prefix.
    pub unsafe fn entity_ref(&self, name: Option<&[u16]>) -> Result<()> {
        self.check(false)?;
        self.append_char(38)?;
        self.append(name)?;
        self.append_char(59)
    }
    /// # Safety
    /// Same output/array conditions as get_prefix.
    pub unsafe fn comment(&self, text: Option<&[u16]>) -> Result<()> {
        self.check(false)?;
        self.ascii("<!--")?;
        self.append(text)?;
        self.ascii("-->")
    }
    /// # Safety
    /// Same output/array conditions as get_prefix.
    pub unsafe fn processing_instruction(&self, text: Option<&[u16]>) -> Result<()> {
        self.check(false)?;
        self.ascii("<?")?;
        self.append(text)?;
        self.ascii("?>")
    }
    /// Original docdecl does not first close a pending tag.
    /// # Safety
    /// Same output/array conditions as get_prefix.
    pub unsafe fn docdecl(&self, text: Option<&[u16]>) -> Result<()> {
        self.ascii("<!DOCTYPE")?;
        self.append(text)?;
        self.append_char(62)
    }
    /// # Safety
    /// Same output/array conditions as get_prefix.
    pub unsafe fn ignorable_whitespace(&self, text: Option<&[u16]>) -> Result<()> {
        self.text(text).map(|_| ())
    }
    /// Flush closes a pending tag, then writes/flushes only a nonempty buffer.
    /// # Safety
    /// Same output/array conditions as get_prefix.
    pub unsafe fn flush(&self) -> Result<()> {
        self.check(false)?;
        self.flush_buffer()
    }
    /// Original loop tests physical depth, including its pending-root behavior.
    /// # Safety
    /// Same output/array conditions as get_prefix.
    pub unsafe fn end_document(&self) -> Result<()> {
        while self.depth() > 0 {
            let depth = self.depth();
            let ns = self.stack(true, depth * 3 - 3)?;
            let name = self.stack(true, depth * 3 - 1)?;
            self.end_tag(ns.as_deref(), name.as_deref())?;
        }
        self.flush()
    }
}
// Locale.US lowercasing followed by ASCII "utf" only examines these first
// three UTF-16 units. U/T/F have no additional Unicode simple-case mappings.
fn utf_encoding(name: &[u16]) -> bool {
    name.len() >= 3
        && matches!(name[0], 85 | 117)
        && matches!(name[1], 84 | 116)
        && matches!(name[2], 70 | 102)
}

/// Original KXml pull parser in the same core-libart owner.
pub mod parser;
pub use parser::KXmlParser;
