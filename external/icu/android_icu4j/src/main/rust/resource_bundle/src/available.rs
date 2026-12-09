// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ICUResourceBundle's per-base AvailEntry/fullNameSet and its actual data owners.
use native_icu_binary_abi as binary;
use native_icu_config_abi as config;
use native_icu_data_abi as data;
use native_icu_resource_bundle_abi::{Failure, LocaleNamesView};
use once_cell::sync::Lazy;
use parking_lot::{Mutex, ReentrantMutex};
use std::{
    collections::{HashMap, HashSet},
    ffi::c_void,
    mem::MaybeUninit,
    ptr,
    sync::Arc,
};
type Names = HashSet<Vec<u16>>;
struct AvailEntry {
    monitor: ReentrantMutex<()>,
    full: Mutex<Option<Arc<Names>>>,
}
// Preserve an AvailEntry independently of returned set lifetimes. Dropping the
// Java SoftReference/GC carrier must not turn every query into a fresh resource scan.
static AVAILABLE: Lazy<Mutex<HashMap<Vec<u16>, Arc<AvailEntry>>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));
fn text(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
enum Error {
    Files,
    Bundle(*mut c_void),
    Query(i32, i32),
    Config,
}
struct ResultOwner {
    value: Option<Arc<Names>>,
    error: Option<Error>,
    files: *mut c_void,
    config: *mut c_void,
    bundles: Vec<*mut c_void>,
    nodes: Vec<*const c_void>,
}
impl ResultOwner {
    fn new() -> Self {
        Self {
            value: None,
            error: None,
            files: ptr::null_mut(),
            config: ptr::null_mut(),
            bundles: Vec::new(),
            nodes: Vec::new(),
        }
    }
    unsafe fn bundle(&mut self, result: *mut c_void) -> Result<*const c_void, Error> {
        self.bundles.push(result);
        let mut view = MaybeUninit::uninit();
        super::native_icu_bundle_view(result, view.as_mut_ptr());
        if view.assume_init().code != 0 {
            return Err(Error::Bundle(result));
        }
        let node = super::native_icu_bundle_take(result);
        self.nodes.push(node);
        Ok(node)
    }
    unsafe fn index_names(&mut self, base: &[u16], names: &mut Names) -> Result<(), Error> {
        let index = text("res_index");
        // instantiateBundle(..., disableFallback=true) is DIRECT, not root fallback.
        let node = self.bundle(super::native_icu_bundle_open_in(
            base.as_ptr(),
            base.len(),
            index.as_ptr(),
            index.len(),
            3,
        ));
        let node = match node {
            Ok(p) => p,
            Err(e) if missing(&e) => return Ok(()),
            Err(e) => return Err(e),
        };
        let key = text("InstalledLocales");
        let table = self.bundle(super::native_icu_bundle_get(node, key.as_ptr(), key.len()));
        let table = match table {
            Ok(p) => p,
            Err(e) if missing(&e) => return Ok(()),
            Err(e) => return Err(e),
        };
        let size = super::native_icu_bundle_size(table);
        if size.code != 0 {
            return Err(Error::Query(size.code, size.detail));
        }
        // The original catch covers open/get only; iterator/index errors propagate.
        for index in 0..size.value {
            let node = self.bundle(super::native_icu_bundle_index(table, index))?;
            super::native_icu_bundle_key(node, (names as *mut Names).cast(), add_name);
        }
        Ok(())
    }
    unsafe fn create(&mut self, base: &[u16]) -> Result<Arc<Names>, Error> {
        let mut prefix = base.to_vec();
        if prefix.last() != Some(&47) {
            prefix.push(47);
        }
        let key = text("android.icu.impl.ICUResourceBundle.skipRuntimeLocaleResourceScan");
        let fallback = text("false");
        self.config = config::native_icu_config_get(
            key.as_ptr(),
            key.len(),
            fallback.as_ptr(),
            fallback.len(),
        );
        let mut view = MaybeUninit::uninit();
        config::native_icu_config_view(self.config, view.as_mut_ptr());
        let view = view.assume_init();
        if view.code != 0 {
            return Err(Error::Config);
        }
        let setting = std::slice::from_raw_parts(view.value, view.length);
        let skip = setting.len() == 4
            && setting
                .iter()
                .zip([116u16, 114, 117, 101])
                .all(|(a, b)| *a == b || *a == b - 32);
        let mut names = Names::new();
        if !skip {
            data::native_icu_data_children(
                prefix.as_ptr(),
                prefix.len(),
                (&mut names as *mut Names).cast(),
                add_resource,
            );
            let main = super::loader::base();
            let folder = if base == main {
                Some(&[][..])
            } else if base.starts_with(&main) && base.get(main.len()) == Some(&47) {
                Some(&base[main.len() + 1..])
            } else {
                None
            };
            if let Some(folder) = folder {
                let suffix = text(".res");
                self.files = binary::native_icu_binary_base_names(
                    folder.as_ptr(),
                    folder.len(),
                    suffix.as_ptr(),
                    suffix.len(),
                );
                let mut view = MaybeUninit::uninit();
                binary::native_icu_binary_file_data_view(self.files, view.as_mut_ptr());
                if view.assume_init().code != 0 {
                    return Err(Error::Files);
                }
                binary::native_icu_binary_base_names_each(
                    self.files,
                    (&mut names as *mut Names).cast(),
                    add_name,
                );
            }
            names.remove(&text("res_index"));
            names.retain(|name| !((name.len() == 1 || name.len() > 3) && !name.contains(&95)));
        }
        if names.is_empty() {
            let mut name = prefix;
            name.extend(text("fullLocaleNames.lst"));
            let list = data::native_icu_data_resource(name.as_ptr(), name.len(), false);
            if list.code == 0 {
                // Original ASCII InputStreamReader + BufferedReader.readLine, including
                // replacement of non-ASCII bytes, CR/LF/CRLF and no trimming of lines.
                let bytes = std::slice::from_raw_parts(list.data, list.length);
                let mut first = 0;
                let mut end = 0;
                while end <= bytes.len() {
                    if end == bytes.len() || bytes[end] == b'\n' || bytes[end] == b'\r' {
                        if end > first && bytes[first] != b'#' {
                            names.insert(
                                bytes[first..end]
                                    .iter()
                                    .map(|b| if *b < 128 { *b as u16 } else { 0xfffd })
                                    .collect(),
                            );
                        }
                        if end < bytes.len()
                            && bytes[end] == b'\r'
                            && bytes.get(end + 1) == Some(&b'\n')
                        {
                            end += 1;
                        }
                        first = end + 1;
                    }
                    end += 1;
                }
            }
        }
        if names.is_empty() {
            self.index_names(base, &mut names)?;
        }
        names.remove(&text("root"));
        names.insert(Vec::new());
        Ok(Arc::new(names))
    }
    unsafe fn get(&mut self, base: &[u16]) -> Result<Arc<Names>, Error> {
        let entry = AVAILABLE
            .lock()
            .entry(base.to_vec())
            .or_insert_with(|| {
                Arc::new(AvailEntry {
                    monitor: ReentrantMutex::new(()),
                    full: Mutex::new(None),
                })
            })
            .clone();
        let existing = entry.full.lock().clone();
        if let Some(value) = existing {
            return Ok(value);
        }
        let _monitor = entry.monitor.lock();
        let existing = entry.full.lock().clone();
        if let Some(value) = existing {
            return Ok(value);
        }
        let value = self.create(base)?;
        *entry.full.lock() = Some(value.clone());
        Ok(value)
    }
    unsafe fn finish_nodes(&mut self) {
        while let Some(node) = self.nodes.pop() {
            self.bundles.push(super::native_icu_bundle_release(node));
        }
    }
}
unsafe fn missing(error: &Error) -> bool {
    if let Error::Bundle(p) = error {
        let mut view = MaybeUninit::uninit();
        super::native_icu_bundle_view(*p, view.as_mut_ptr());
        view.assume_init().code == 1
    } else {
        false
    }
}
unsafe extern "C" fn add_name(context: *mut c_void, name: *const u16, length: usize) {
    (*context.cast::<Names>()).insert(std::slice::from_raw_parts(name, length).to_vec());
}
unsafe extern "C" fn add_resource(context: *mut c_void, name: *const u16, length: usize) {
    let name = std::slice::from_raw_parts(name, length);
    if name.ends_with(&[46, 114, 101, 115]) {
        add_name(context, name.as_ptr(), name.len() - 4);
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_full_locale_names(
    base: *const u16,
    length: usize,
) -> *mut c_void {
    let mut out = ResultOwner::new();
    match out.get(std::slice::from_raw_parts(base, length)) {
        Ok(value) => out.value = Some(value),
        Err(error) => out.error = Some(error),
    }
    out.finish_nodes();
    Box::into_raw(Box::new(out)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_locale_names_view(
    result: *const c_void,
    output: *mut LocaleNamesView,
) {
    let out = &*result.cast::<ResultOwner>();
    let mut view = LocaleNamesView {
        code: 0,
        query_code: 0,
        detail: 0,
        source: ptr::null(),
        set: ptr::null(),
        size: 0,
    };
    if let Some(value) = &out.value {
        view.set = Arc::as_ptr(value).cast();
        view.size = value.len();
    }
    match &out.error {
        Some(Error::Files) => {
            view.code = 1;
            view.source = out.files;
        }
        Some(Error::Bundle(p)) => {
            view.code = 2;
            view.source = *p;
        }
        Some(Error::Query(code, detail)) => {
            view.code = 3;
            view.query_code = *code;
            view.detail = *detail;
        }
        Some(Error::Config) => {
            view.code = 4;
            view.source = out.config;
        }
        None => (),
    }
    *output = view;
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_locale_set_contains(
    set: *const c_void,
    name: *const u16,
    length: usize,
) -> bool {
    (*set.cast::<Names>()).contains(std::slice::from_raw_parts(name, length))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_locale_names_take_data_error(
    result: *mut c_void,
) -> *mut c_void {
    let out = &mut *result.cast::<ResultOwner>();
    match &out.error {
        Some(Error::Files) => std::mem::replace(&mut out.files, ptr::null_mut()),
        Some(Error::Bundle(p)) => super::native_icu_bundle_take_data_error(*p),
        _ => ptr::null_mut(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_locale_names_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    let out = &*result.cast::<ResultOwner>();
    (!out.files.is_null() && binary::native_icu_binary_file_data_cleanup_next(out.files, failure))
        || out
            .bundles
            .iter()
            .any(|p| super::native_icu_bundle_cleanup_next(*p, failure))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_locale_names_drained(result: *const c_void) -> bool {
    let out = &*result.cast::<ResultOwner>();
    out.bundles.iter().all(|p| super::native_icu_bundle_result_drained(*p))
        && (out.files.is_null() || binary::native_icu_binary_file_data_drained(out.files))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_locale_names_release(result: *mut c_void) -> bool {
    if !native_icu_bundle_locale_names_drained(result) {
        return false;
    }
    let out = &mut *result.cast::<ResultOwner>();
    // Try the original FileData release before destroying any other retained result.
    if !out.files.is_null() {
        if !binary::native_icu_binary_file_data_release(out.files) {
            return false;
        }
        out.files = ptr::null_mut();
    }
    let out = Box::from_raw(result.cast::<ResultOwner>());
    for p in out.bundles {
        assert!(super::native_icu_bundle_result_release(p));
    }
    if !out.config.is_null() {
        config::native_icu_config_release(out.config);
    }
    true
}
