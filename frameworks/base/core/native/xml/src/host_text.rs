// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Existing host-only Expat fixtures; not Android KXml behavior evidence.
use super::*;
extern "C" {
    fn XML_ParserCreateNS(encoding: *const c_char, separator: c_char) -> *mut c_void;
    fn XML_ParserFree(parser: *mut c_void);
    fn XML_SetUserData(parser: *mut c_void, data: *mut c_void);
    fn XML_SetElementHandler(
        parser: *mut c_void,
        start: unsafe extern "C" fn(*mut c_void, *const c_char, *const *const c_char),
        end: unsafe extern "C" fn(*mut c_void, *const c_char),
    );
    fn XML_SetCharacterDataHandler(
        parser: *mut c_void,
        handler: unsafe extern "C" fn(*mut c_void, *const c_char, c_int),
    );
    fn XML_SetExternalEntityRefHandler(
        parser: *mut c_void,
        handler: unsafe extern "C" fn(
            *mut c_void,
            *const c_char,
            *const c_char,
            *const c_char,
            *const c_char,
        ) -> c_int,
    );
    fn XML_Parse(
        parser: *mut c_void,
        bytes: *const c_char,
        length: c_int,
        final_input: c_int,
    ) -> c_int;
    fn XML_GetErrorCode(parser: *mut c_void) -> c_int;
    fn XML_ErrorString(code: c_int) -> *const c_char;
}

#[derive(Default)]
pub(super) struct CallbackState {
    depth: usize,
    events: VecDeque<Event>,
    pub(super) values: Option<kxml_values::Values>,
    text_pending: String,
}

pub(super) struct TextReader {
    file: Box<dyn Read>,
    parser: *mut c_void,
    // Stable address across reader moves. Freed only after XML_ParserFree, which removes callbacks.
    pub(super) state: Box<CallbackState>,
    error: Option<io::Error>,
    ended: bool,
    // Only Xml.newPullParser/setInput has KXml's EOF contract. resolvePullParser's existing
    // format-selection and text/ABX contracts are not changed by this narrow entry point.
    kxml_eof: bool,
    prefetched: Option<(Box<[u8; 4096]>, usize)>,
}

/// Actual Expat error retained by the UTF-8 newPullParser producer, not a guessed class from
/// diagnostic text. The code remains available even when the producer has no Throwable readout.
#[derive(Debug)]
pub struct TextParseError {
    pub(super) code: c_int,
    pub(super) message: String,
}
impl TextParseError {
    /// Original Expat error code from this parser invocation.
    pub fn code(&self) -> i32 {
        self.code
    }
}
impl std::fmt::Display for TextParseError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.code == 1 {
            return output.write_str(&self.message);
        }
        write!(
            output,
            "org.xmlpull.v1.XmlPullParserException: {}",
            self.message
        )
    }
}
impl std::error::Error for TextParseError {}

#[derive(Debug)]
pub(super) struct TextParserAllocationError;
impl std::fmt::Display for TextParserAllocationError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("XML parser allocation failed")
    }
}
impl std::error::Error for TextParserAllocationError {}

#[derive(Debug)]
pub(super) struct TextInputError(pub(super) io::Error);
impl std::fmt::Display for TextInputError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            output,
            "org.xmlpull.v1.XmlPullParserException: Invalid stream or encoding: {}",
            self.0
        )
    }
}
impl std::error::Error for TextInputError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

/// Selective XmlPullParserException catch for this text entry. An allocation Error or an
/// input/policy owner's retained error is not a parser failure and must use its own catch rules.
pub fn is_text_parse_error(error: &io::Error) -> bool {
    error.get_ref().map_or(false, |source| {
        source.is::<TextInputError>()
            || source
                .downcast_ref::<TextParseError>()
                .map_or(false, |error| error.code != 1)
    })
}

impl TextReader {
    pub(super) fn new(file: File) -> io::Result<Self> {
        Self::from_stream(Box::new(file))
    }

    pub(super) fn from_stream(file: Box<dyn Read>) -> io::Result<Self> {
        Self::from_stream_mode(file, false)
    }

    pub(super) fn from_kxml_stream(file: Box<dyn Read>) -> io::Result<Self> {
        let mut reader = Self::from_stream_mode(file, true)?;
        // KXml.setInput(UTF-8) peeks for the BOM before returning. InputStreamReader fills
        // its buffer at that position; parsing starts only after the owner's next(). Preserve
        // these same input bytes instead of parsing early, seeking back or reopening the file.
        let mut bytes = [0; 4096];
        let size = reader.file.read(&mut bytes).map_err(|error| {
            let exception = error
                .get_ref()
                .and_then(|source| source.downcast_ref::<super::file_stream::Error>())
                .map_or(error.kind() != io::ErrorKind::OutOfMemory, |error| {
                    error.is_io() || error.is_runtime_exception()
                });
            // Original catch(Exception), not Error. Retain the original input/policy cause.
            if exception {
                io::Error::new(io::ErrorKind::Other, TextInputError(error))
            } else {
                error
            }
        })?;
        reader.prefetched = Some((Box::new(bytes), size));
        Ok(reader)
    }

    pub(super) fn from_stream_mode(file: Box<dyn Read>, kxml_eof: bool) -> io::Result<Self> {
        // SAFETY: encoding is a static NUL-terminated string. Expat returns a new owned parser.
        let parser = unsafe { XML_ParserCreateNS(b"UTF-8\0".as_ptr().cast(), 0x1f) };
        if parser.is_null() {
            if kxml_eof {
                return Err(io::Error::new(
                    io::ErrorKind::OutOfMemory,
                    TextParserAllocationError,
                ));
            }
            return Err(io::Error::new(
                io::ErrorKind::OutOfMemory,
                "XML parser allocation failed",
            ));
        }
        let mut state = Box::<CallbackState>::default();
        // SAFETY: callbacks run synchronously during XML_Parse. state is boxed and retained until
        // after parser destruction; no callback can escape or access the Rust reader itself.
        unsafe {
            XML_SetUserData(parser, (state.as_mut() as *mut CallbackState).cast());
            XML_SetElementHandler(parser, start_element, end_element);
            XML_SetCharacterDataHandler(parser, characters);
            XML_SetExternalEntityRefHandler(parser, ignore_external_entity);
        }
        Ok(Self {
            file,
            parser,
            state,
            error: None,
            ended: false,
            kxml_eof,
            prefetched: None,
        })
    }

    pub(super) fn next_event(&mut self) -> io::Result<Event> {
        loop {
            if let Some(event) = self.state.events.pop_front() {
                return Ok(event);
            }
            if let Some(error) = self.error.take() {
                return Err(error);
            }
            if self.ended {
                return Ok(Event::EndDocument);
            }
            let mut bytes = [0_u8; 4096];
            let size = match self.prefetched.take() {
                Some((prefix, size)) => {
                    bytes[..size].copy_from_slice(&prefix[..size]);
                    size
                }
                None => self.file.read(&mut bytes)?,
            };
            self.ended = size == 0;
            let (adapted, value_error) = match self.state.values.as_mut() {
                Some(values) => values.feed(&bytes[..size], self.ended),
                None => (bytes[..size].to_vec(), None),
            };
            // SAFETY: parser is live and not concurrently used; bounded input is valid for the
            // synchronous call. Callbacks only append owned events to the separately boxed state.
            let status = unsafe {
                XML_Parse(
                    self.parser,
                    adapted.as_ptr().cast(),
                    adapted.len() as c_int,
                    i32::from(self.ended && value_error.is_none()),
                )
            };
            if status == 0 {
                let code = unsafe { XML_GetErrorCode(self.parser) };
                // KXml.peekType returns END_DOCUMENT at EOF even with no root, or with
                // complete start tokens but open elements. Expat calls these NO_ELEMENTS.
                // Incomplete tokens/characters/CDATA retain their real parse errors. Do not
                // apply this behavior to the other text entry or any ABX parser.
                const XML_ERROR_NO_ELEMENTS: c_int = 3;
                if self.kxml_eof && self.ended && code == XML_ERROR_NO_ELEMENTS {
                    continue;
                }
                // Retain valid prefix events: policy parsers may already have accepted entries
                // before this file's malformed suffix. Do not discard them as a whole-file failure.
                let message = unsafe { CStr::from_ptr(XML_ErrorString(code)) }
                    .to_string_lossy()
                    .into_owned();
                self.error = Some(if self.kxml_eof {
                    io::Error::new(io::ErrorKind::InvalidData, TextParseError { code, message })
                } else {
                    io::Error::new(io::ErrorKind::InvalidData, message)
                });
                self.ended = true;
            } else if let Some(error) = value_error {
                self.error = Some(error);
                self.ended = true;
            }
        }
    }
}

impl Drop for TextReader {
    fn drop(&mut self) {
        // SAFETY: the parser is exclusively owned and freed before callback state/file are dropped.
        unsafe { XML_ParserFree(self.parser) };
    }
}

fn split_name(name: &str) -> (Option<String>, String) {
    match name.rsplit_once('\u{1f}') {
        Some((namespace, local)) => (Some(namespace.to_owned()), local.to_owned()),
        None => (None, name.to_owned()),
    }
}

// ABI-INTEROP: XML_SetElementHandler
unsafe extern "C" fn start_element(
    data: *mut c_void,
    name: *const c_char,
    attributes: *const *const c_char,
) {
    let state = &mut *data.cast::<CallbackState>();
    flush_text(state, true);
    state.depth += 1;
    let (_, name) = split_name(&CStr::from_ptr(name).to_string_lossy());
    let mut values = Vec::new();
    let mut cursor = attributes;
    while !(*cursor).is_null() {
        let (namespace, name) = split_name(&CStr::from_ptr(*cursor).to_string_lossy());
        let value = CStr::from_ptr(*cursor.add(1))
            .to_string_lossy()
            .into_owned();
        let value = match &state.values {
            None => AttributeValue::String(value),
            Some(values) => {
                let (units, _) = values.decode(&value, true);
                match String::from_utf16(&units) {
                    Ok(value) => AttributeValue::String(value),
                    Err(_) => AttributeValue::Utf16(units),
                }
            }
        };
        values.push(Attribute {
            name,
            namespace,
            value,
            binary_type: None,
        });
        cursor = cursor.add(2);
    }
    state.events.push_back(Event::Start(Element {
        name,
        depth: state.depth,
        attributes: values,
    }));
}

// ABI-INTEROP: XML_SetElementHandler
unsafe extern "C" fn end_element(data: *mut c_void, name: *const c_char) {
    let state = &mut *data.cast::<CallbackState>();
    flush_text(state, true);
    let (_, name) = split_name(&CStr::from_ptr(name).to_string_lossy());
    state.events.push_back(Event::End {
        name,
        depth: state.depth,
    });
    state.depth -= 1;
}

// ABI-INTEROP: XML_SetCharacterDataHandler
unsafe extern "C" fn characters(data: *mut c_void, text: *const c_char, length: c_int) {
    let state = &mut *data.cast::<CallbackState>();
    let bytes = std::slice::from_raw_parts(text.cast::<u8>(), length as usize);
    if state.values.is_some() {
        state.text_pending.push_str(&String::from_utf8_lossy(bytes));
        flush_text(state, false);
    } else {
        state
            .events
            .push_back(Event::Text(String::from_utf8_lossy(bytes).into_owned()));
    }
}

fn flush_text(state: &mut CallbackState, complete: bool) {
    if state.text_pending.is_empty() {
        return;
    }
    let (units, consumed) = state
        .values
        .as_ref()
        .expect("numeric value adapter")
        .decode(&state.text_pending, complete);
    state.text_pending.drain(..consumed);
    if !units.is_empty() {
        // The selected persistence consumer ignores free text. This existing String event
        // is not advertised as a full CharSequence/isolated-surrogate text projection.
        state
            .events
            .push_back(Event::Text(String::from_utf16_lossy(&units)));
    }
}

// ABI-INTEROP: XML_SetExternalEntityRefHandler
unsafe extern "C" fn ignore_external_entity(
    _: *mut c_void,
    _: *const c_char,
    _: *const c_char,
    _: *const c_char,
    _: *const c_char,
) -> c_int {
    // Never install an external resolver, open a resource, or fetch a URL.
    1
}
