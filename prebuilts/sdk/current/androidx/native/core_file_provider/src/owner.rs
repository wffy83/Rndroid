// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AndroidX FileProvider's reached attach/path-strategy state in one shared owner DSO.
//!
//! `ContentProvider.attachInfo` runs the virtual `onCreate` before this override's checks.
//! The caller retains that ordering and supplies the *second* cached PackageManager lookup,
//! `ProviderInfo.loadXmlMetaData`, and `Context.getCacheDir` through the original Provider
//! Context capability. This DSO keeps AndroidX's one process-static strategy cache; no
//! manifest snapshot or hard-coded `file_paths.xml` substitutes for those Context calls.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_file_path_client::{FilePath, OperationError, PathError};
use native_system_resources_client::{XmlResourceError, XmlResourceParser};
use once_cell::sync::Lazy;
use parking_lot::ReentrantMutex;
use std::cell::RefCell;
use std::collections::HashMap;
use std::error::Error;
use std::fmt::{self, Display};
use std::path::PathBuf;
use std::sync::Arc;

const FILE_PROVIDER_PATHS: &str = "android.support.FILE_PROVIDER_PATHS";
const START_TAG: i32 = 2;
const END_DOCUMENT: i32 = 1;

/// The three original outcomes after `resolveContentProvider` and `loadXmlMetaData`.
pub enum PathsDocument {
    /// `resolveContentProvider(authority, GET_META_DATA)` returned null.
    MissingProvider,
    /// The resolved ProviderInfo had no nonzero metadata resource or `getXml` returned null.
    MissingXml,
    /// A uniquely owned compiled XML cursor; dropping it closes/releases the owner cursor.
    Parser(XmlResourceParser),
}

/// The original Java error branch or an unmodified underlying Context/Resources failure.
#[derive(Debug)]
pub enum AttachError<E> {
    /// Original `SecurityException("Provider must not be exported")`.
    Exported,
    /// Original `SecurityException("Provider must grant uri permissions")`.
    NoGrantUriPermissions,
    /// Original `IllegalArgumentException` after nullable ProviderInfo lookup.
    MissingProvider(String),
    /// Original `IllegalArgumentException` after nullable XML metadata lookup.
    MissingXml,
    /// Original `IllegalArgumentException("Name must not be empty")`.
    EmptyRootName,
    /// Original `IllegalArgumentException` wrapping canonical-path `IOException`.
    CanonicalPath {
        path: FilePath,
        cause: OperationError,
    },
    /// File value construction failure before canonical I/O; outside FileProvider's catch.
    FilePath(PathError),
    /// Canonical producer failure that is not IOException; the catch must not intercept it.
    CanonicalOutsideCatch(OperationError),
    /// Context's Native path bytes cannot represent the original Java File string losslessly.
    NonUnicodeContextPath,
    /// Original `IllegalArgumentException` wrapping parser XML syntax failure.
    XmlSyntax(XmlResourceError),
    /// Underlying Context/PM/Resources/host failure; never turned into a missing-provider null.
    Source(E),
    /// Original Environment/Storage failure at an external-path tag.
    Environment(native_handler_runtime::CallbackFailure),
    /// The XML cursor's owner/bridge failed outside the Java XML syntax catch boundary.
    XmlResource(String),
    /// A newly reached AndroidX path kind lacks its original Context/Environment producer.
    UnsupportedPathTag(String),
}

impl<E: Display> Display for AttachError<E> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exported => out.write_str("Provider must not be exported"),
            Self::NoGrantUriPermissions => out.write_str("Provider must grant uri permissions"),
            Self::MissingProvider(authority) => write!(
                out,
                "Couldn't find meta-data for provider with authority {authority}"
            ),
            Self::MissingXml => write!(out, "Missing {FILE_PROVIDER_PATHS} meta-data"),
            Self::EmptyRootName => out.write_str("Name must not be empty"),
            Self::CanonicalPath { path, .. } => {
                out.write_str("Failed to resolve canonical path for ")?;
                for unit in std::char::decode_utf16(path.as_utf16().iter().copied()) {
                    match unit {
                        Ok(character) => write!(out, "{character}")?,
                        Err(error) => write!(out, "\\u{:04x}", error.unpaired_surrogate())?,
                    }
                }
                Ok(())
            }
            Self::FilePath(error) => Display::fmt(error, out),
            Self::CanonicalOutsideCatch(error) => Display::fmt(error, out),
            Self::NonUnicodeContextPath => {
                out.write_str("FileProvider Context path cannot be represented as a Java File")
            }
            Self::XmlSyntax(_) => write!(out, "Failed to parse {FILE_PROVIDER_PATHS} meta-data"),
            Self::Source(error) => Display::fmt(error, out),
            Self::Environment(error) => Display::fmt(error, out),
            Self::XmlResource(error) => out.write_str(error),
            Self::UnsupportedPathTag(tag) => {
                write!(
                    out,
                    "FileProvider path tag {tag} has no reached Context producer"
                )
            }
        }
    }
}

impl<E: Error + 'static> Error for AttachError<E> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::CanonicalPath { cause, .. } => Some(cause),
            Self::FilePath(cause) => Some(cause),
            Self::CanonicalOutsideCatch(cause) => Some(cause),
            Self::XmlSyntax(cause) => Some(cause),
            Self::Source(error) => Some(error),
            Self::Environment(error) => Some(error),
            _ => None,
        }
    }
}

/// Original FileProvider's per-authority map of canonical roots.
pub struct SimplePathStrategy {
    authority: String,
    roots: HashMap<String, FilePath>,
}

impl SimplePathStrategy {
    fn new(authority: String) -> Self {
        Self {
            authority,
            roots: HashMap::new(),
        }
    }

    fn add_root<E>(&mut self, name: Option<String>, path: FilePath) -> Result<(), AttachError<E>> {
        let name = name
            .filter(|name| !name.is_empty())
            .ok_or(AttachError::EmptyRootName)?;
        let root = match path.canonical_file() {
            Ok(root) => root,
            Err(cause) if cause.is_io() => return Err(AttachError::CanonicalPath { path, cause }),
            Err(cause) => return Err(AttachError::CanonicalOutsideCatch(cause)),
        };
        self.roots.insert(name, root);
        Ok(())
    }

    fn authority(&self) -> &str {
        &self.authority
    }
}

// AndroidX FileProvider.sCache is a single process-static map. The monitor remains held across
// parsing, as in Java. RefCell borrows are deliberately short so a reentrant monitor entry does
// not borrow the map mutably across Context/PM/XML callbacks.
static CACHE: Lazy<ReentrantMutex<RefCell<HashMap<String, Arc<SimplePathStrategy>>>>> =
    Lazy::new(|| ReentrantMutex::new(RefCell::new(HashMap::new())));

/// The original default `FileProvider()` instance; its `mResourceId` is `ID_NULL`.
pub struct FileProvider {
    strategy: Option<Arc<SimplePathStrategy>>,
}

impl FileProvider {
    /// Construct before `ContentProvider.attachInfo`; no Context/PM lookup occurs here.
    pub fn new() -> Self {
        Self { strategy: None }
    }

    /// Default AndroidX FileProvider `onCreate`, invoked by base attach before this override.
    pub fn on_create_during_super_attach(&self) -> bool {
        true
    }

    /// Execute the override tail after `super.attachInfo` has invoked `onCreate` and ignored
    /// its true result. `resolve_paths_xml` must perform the original same-Context cached-PM
    /// resolve, second getter, and `ProviderInfo.loadXmlMetaData` sequence, including nulls.
    /// `get_directory` calls the same Context's cache/files getter only upon its
    /// matching XML start tag; a legitimate null files directory omits that root.
    pub fn after_super_attach<E>(
        &mut self,
        exported: bool,
        grant_uri_permissions: bool,
        declared_authority: &str,
        mut resolve_paths_xml: impl FnMut(&str, &str) -> Result<PathsDocument, E>,
        mut get_directory: impl FnMut(bool) -> Result<Option<PathBuf>, E>,
    ) -> Result<(), AttachError<E>> {
        if exported {
            return Err(AttachError::Exported);
        }
        if !grant_uri_permissions {
            return Err(AttachError::NoGrantUriPermissions);
        }
        // Java String.split(";")[0] on a nonempty manifest authority.
        let authority = declared_authority
            .split(';')
            .next()
            .unwrap_or_default()
            .to_owned();
        {
            let cache = CACHE.lock();
            cache.borrow_mut().remove(&authority);
        }
        let cache = CACHE.lock();
        let cached = { cache.borrow().get(&authority).cloned() };
        let strategy = if let Some(cached) = cached {
            cached
        } else {
            let document =
                resolve_paths_xml(&authority, FILE_PROVIDER_PATHS).map_err(AttachError::Source)?;
            let mut parser = match document {
                PathsDocument::MissingProvider => {
                    return Err(AttachError::MissingProvider(authority))
                }
                PathsDocument::MissingXml => return Err(AttachError::MissingXml),
                PathsDocument::Parser(parser) => parser,
            };
            let mut strategy = SimplePathStrategy::new(authority.clone());
            while let Some(tag) = next_start_tag(&mut parser)? {
                // FileProvider obtains both values for every START_TAG, including unknown tags.
                let name = parser
                    .attribute_value(None, "name")
                    .map_err(AttachError::XmlResource)?;
                let path = parser
                    .attribute_value(None, "path")
                    .map_err(AttachError::XmlResource)?;
                let root = match tag.as_str() {
                    "root-path" => Some(FilePath::new(Some(&[47])).map_err(AttachError::FilePath)?),
                    "cache-path" | "files-path" => {
                        match get_directory(tag == "files-path").map_err(AttachError::Source)? {
                            Some(path) => {
                                let text = path.to_str().ok_or(AttachError::NonUnicodeContextPath)?;
                                let units: Vec<u16> = text.to_utf16_vec();
                                Some(FilePath::new(Some(&units)).map_err(AttachError::FilePath)?)
                            },
                            None => None,
                        }
                    }
                    "external-path" => Some(native_environment_root::external_storage_directory()
                        .map_err(AttachError::Environment)?),
                    // Other AndroidX tags require their original Context/Environment producers.
                    // The selected XML uses cache/files/root paths; reject a
                    // newly reached known tag rather than silently omit a security root.
                    "external-files-path"
                    | "external-cache-path"
                    | "external-media-path" => return Err(AttachError::UnsupportedPathTag(tag)),
                    _ => None,
                };
                if let Some(root) = root {
                    // Android File(File,String) appends even an absolute child to a non-root
                    // parent. std::path::PathBuf::join would replace that parent instead.
                    let root = if let Some(path) = path {
                        let units: Vec<u16> = path.to_utf16_vec();
                        root.child(Some(&units)).map_err(AttachError::FilePath)?
                    } else {
                        root
                    };
                    strategy.add_root(name, root)?;
                }
            }
            let strategy = Arc::new(strategy);
            cache
                .borrow_mut()
                .insert(strategy.authority().to_owned(), strategy.clone());
            strategy
        };
        self.strategy = Some(strategy);
        Ok(())
    }
}

impl Drop for FileProvider {
    fn drop(&mut self) {
        // Release this instance's original mStrategy reference. The separate process-static
        // sCache reference remains until a later attach replaces/removes that authority.
        drop(self.strategy.take());
    }
}

impl Default for FileProvider {
    fn default() -> Self {
        Self::new()
    }
}

fn next_start_tag<E>(parser: &mut XmlResourceParser) -> Result<Option<String>, AttachError<E>> {
    loop {
        let event = parser.next_event().map_err(|error| match error {
            error @ XmlResourceError::Parser(_) => AttachError::XmlSyntax(error),
            XmlResourceError::Resource(error) => AttachError::XmlResource(error),
        })?;
        match event.event_type {
            END_DOCUMENT => return Ok(None),
            START_TAG => {
                return event.name.map(Some).ok_or_else(|| {
                    AttachError::XmlResource(
                        "FileProvider XmlBlock START_TAG had no name".to_owned(),
                    )
                })
            }
            _ => {}
        }
    }
}
