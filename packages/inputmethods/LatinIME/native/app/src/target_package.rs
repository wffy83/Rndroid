// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Latin TargetPackageInfoGetterTask, its APP-private 64-entry cache,
//! and AppWorkaroundsUtils. Scheduling/state remain in Framework AsyncTask.
use super::{async_result::AsyncResultHolder, latin_ime::LatinContext};
use native_async_task_executor::{AsyncTask, AsyncTaskSubclass};
use native_handler_runtime::CallbackFailure;
use native_input_method_service_client::{PackageInfo, PackageInfoError};
use std::{collections::VecDeque, sync::{Arc, Mutex}};
use once_cell::sync::OnceCell;

// This is the original APP-owned sCache instance. Generic LruCache/LinkedHashMap
// container shape folds into Rust, not another Framework PackageInfo authority.
// Eldest-first order implements String equality and the default sizeOf=1/create=null
// and entryRemoved=no-op hooks used by this actual, unsubclassed instance.
struct PackageInfoCache {
    entries: VecDeque<(Vec<u16>, Arc<PackageInfo>)>,
    size: i32,
    put_count: i32,
    eviction_count: i32,
    hit_count: i32,
    miss_count: i32,
}
static CACHE: OnceCell<Mutex<PackageInfoCache>> = OnceCell::new();
fn cache() -> &'static Mutex<PackageInfoCache> {
    CACHE.get_or_init(|| Mutex::new(PackageInfoCache { entries: VecDeque::new(), size: 0,
        put_count: 0, eviction_count: 0, hit_count: 0, miss_count: 0 }))
}
pub(crate) fn cached_package_info(package: Option<&[u16]>) -> Option<Arc<PackageInfo>> {
    let cache = cache(); // Original class initialization precedes its method's null check.
    let package = package?;
    let mut cache = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(index) = cache.entries.iter().position(|(key, _)| key == package) {
        let entry = cache.entries.remove(index).expect("live cache index");
        let result = entry.1.clone();
        cache.entries.push_back(entry); // Same value, accessed-to-tail LinkedHashMap order.
        cache.hit_count = cache.hit_count.wrapping_add(1);
        Some(result)
    } else {
        cache.miss_count = cache.miss_count.wrapping_add(1);
        None // Original default create(key) is genuinely null.
    }
}
#[allow(dead_code)] // Original package-change invalidation remains before receiver registration is paired.
pub(crate) fn remove_cached_package_info(package: Option<&[u16]>) -> Result<(), CallbackFailure> {
    let cache = cache();
    let package = package.ok_or_else(|| native_throwable_sdk::null_pointer_message(
        Some(&"key == null".encode_utf16().collect::<Vec<_>>())))?;
    let previous = {
        let mut cache = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.entries.iter().position(|(key, _)| key == package).map(|index| {
            cache.size -= 1;
            cache.entries.remove(index).expect("live cache index")
        })
    };
    drop(previous); // Original entryRemoved/default value retirement is outside the monitor.
    Ok(())
}
fn put_cached(package: Option<&[u16]>, info: Arc<PackageInfo>) -> Result<(), CallbackFailure> {
    let package = package.ok_or_else(|| native_throwable_sdk::null_pointer_message(
        Some(&"key == null || value == null".encode_utf16().collect::<Vec<_>>())))?;
    let previous = {
        let mut cache = cache().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.put_count = cache.put_count.wrapping_add(1);
        cache.size += 1;
        let previous = cache.entries.iter().position(|(key, _)| key == package)
            .map(|index| cache.entries.remove(index).expect("live cache index"));
        cache.entries.push_back((package.to_vec(), info));
        if previous.is_some() { cache.size -= 1; }
        previous
    };
    drop(previous);
    // trimToSize deliberately reacquires the same monitor per eldest removal,
    // allowing another original get/put/remove between the commit and each eviction.
    loop {
        let removed = {
            let mut cache = cache().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if cache.size <= 64 { break; }
            let Some(entry) = cache.entries.pop_front() else { break; };
            cache.size -= 1;
            cache.eviction_count = cache.eviction_count.wrapping_add(1);
            entry
        };
        drop(removed);
    }
    Ok(())
}

#[allow(dead_code)] // The actual onPostExecute result retains PackageInfo before its input consumers.
pub(crate) struct AppWorkarounds {
    package_info: Option<Arc<PackageInfo>>,
    broken_by_recorrection: bool,
}
impl AppWorkarounds {
    pub(crate) fn new(package_info: Option<Arc<PackageInfo>>) -> Arc<Self> {
        // AppWorkaroundsHelper.evaluateIsBrokenByRecorrection is literally false
        // in this original source; no package/service availability is inferred.
        Arc::new(Self { package_info, broken_by_recorrection: false })
    }
    #[allow(dead_code)] // Original APP workaround consumer remains without inventing an input call.
    pub(crate) fn is_broken_by_recorrection(&self) -> bool { self.broken_by_recorrection }
    #[allow(dead_code)] // Original retained PackageInfo consumer remains before input callers.
    pub(crate) fn is_before_jelly_bean(&self) -> Result<bool, CallbackFailure> {
        let Some(info) = &self.package_info else { return Ok(false); };
        Ok(info.application_info()?.map_or(false, |app| app.target_sdk_version < 16))
    }
    #[allow(dead_code)] // Original diagnostic/result consumer remains before input callers.
    pub(crate) fn text(&self) -> Result<Vec<u16>, CallbackFailure> {
        let Some(info) = &self.package_info else { return Ok(Vec::new()); };
        let Some(app) = info.application_info()? else { return Ok(Vec::new()); };
        let mut text: Vec<u16> = "Target application : ".encode_utf16().collect();
        text.extend(app.name.unwrap_or_else(|| "null".encode_utf16().collect()));
        text.extend("\nPackage : ".encode_utf16());
        text.extend(app.package_name.unwrap_or_else(|| "null".encode_utf16().collect()));
        text.extend("\nTarget app sdk version : ".encode_utf16());
        text.extend(app.target_sdk_version.to_string().encode_utf16());
        Ok(text)
    }
}

// Subclass body does not own the AsyncTask capability: Framework Task -> body
// -> result Holder must not close a body -> Task -> body resident strong cycle.
struct Body {
    context: Mutex<Option<LatinContext>>,
    result: OnceCell<Arc<AsyncResultHolder<AppWorkarounds>>>,
}
pub(crate) struct TargetPackageInfoGetterTask { task: AsyncTask<Body> }

impl TargetPackageInfoGetterTask {
    pub(crate) fn new(context: LatinContext, result: Arc<AsyncResultHolder<AppWorkarounds>>)
        -> Result<Self, CallbackFailure> {
        let body = Arc::new(Body { context: Mutex::new(None), result: OnceCell::new() });
        let source = context.shared_source().clone();
        // The superclass constructor precedes both subclass field assignments.
        let task = AsyncTask::new(body.clone(), &source)?;
        *body.context.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(context);
        body.result.set(result).map_err(|_| super::latin_ime::invariant(
            "TargetPackageInfoGetterTask result field supplied twice"))?;
        Ok(Self { task })
    }

    pub(crate) fn execute(&self, package: Option<Vec<u16>>) -> Result<(), CallbackFailure> {
        self.task.execute(Some(Arc::new(vec![package])))
    }
}

impl AsyncTaskSubclass for Body {
    type Params = Vec<Option<Vec<u16>>>;
    type Output = PackageInfo;

    fn do_in_background(
        self: &Arc<Self>, params: Option<&Self::Params>,
    ) -> Result<Option<Arc<Self::Output>>, CallbackFailure> {
        let context = self.context.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let manager = context.object.base()?.package_manager()?;
        drop(context);
        let old = self.context.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(old); // Original mContext=null before the try/getPackageInfo and its failures.
        let manager = manager.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let params = params.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package = params.first().ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(
            Some(&"length=0; index=0".encode_utf16().collect::<Vec<_>>())))?.as_deref();
        let info = match manager.package_info(package) {
            Ok(info) => Arc::new(info),
            Err(PackageInfoError::NameNotFound) => return Ok(None),
            Err(PackageInfoError::Failure(error)) => return Err(error),
        };
        put_cached(package, info.clone())?;
        Ok(Some(info))
    }

    fn on_post_execute(&self, info: Option<Arc<Self::Output>>) -> Result<(), CallbackFailure> {
        // Construct the original AppWorkarounds before publishing the result.
        let info = AppWorkarounds::new(info);
        self.result.get().expect("constructor final result field").set(Some(info));
        Ok(())
    }
}
