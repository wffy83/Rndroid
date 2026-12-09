// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Process-shared owner of com.android.internal.protolog.ProtoLogImpl.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use once_cell::sync::Lazy;
use std::sync::atomic::{AtomicBool, Ordering};
mod base;
mod base_sdk_owner;
use base::{BaseProtoLogImpl, ViewerConfig};

// ProtoLogGroup.values() order in this Android 14 tree. ProtoLogImpl's class
// initializer registers every group in BaseProtoLogImpl.LOG_GROUPS before the
// first isEnabled call; it does not construct the service singleton yet.
// Original com.android.internal.protolog.common.ProtoLog field, distinct from
// generated ProtoLogImpl/group enable flags. SystemUIApplication writes this
// same Framework class field, not an APP-local copy of logging policy.
static REQUIRE_PROTOLOG_TOOL: AtomicBool = AtomicBool::new(true);

/// Original direct field assignment by SystemUIApplication's constructor.
// API: F:com.android.internal.protolog.common.ProtoLog#REQUIRE_PROTOLOGTOOL
#[no_mangle]
pub extern "C" fn native_protolog_sdk_set_require_tool(required: bool) {
    REQUIRE_PROTOLOG_TOOL.store(required, Ordering::Relaxed);
}

/// Original field value for actual untransformed common.ProtoLog call sites.
/// Generated ProtoLogImpl methods do not consult this different class field.
pub fn require_protolog_tool() -> bool {
    REQUIRE_PROTOLOG_TOOL.load(Ordering::Relaxed)
}

const GROUP_NAMES: [&str; 37] = [
    "WM_ERROR",
    "WM_DEBUG_ORIENTATION",
    "WM_DEBUG_FOCUS_LIGHT",
    "WM_DEBUG_BOOT",
    "WM_DEBUG_RESIZE",
    "WM_DEBUG_ADD_REMOVE",
    "WM_DEBUG_CONFIGURATION",
    "WM_DEBUG_SWITCH",
    "WM_DEBUG_CONTAINERS",
    "WM_DEBUG_FOCUS",
    "WM_DEBUG_IMMERSIVE",
    "WM_DEBUG_LOCKTASK",
    "WM_DEBUG_STATES",
    "WM_DEBUG_TASKS",
    "WM_DEBUG_STARTING_WINDOW",
    "WM_SHOW_TRANSACTIONS",
    "WM_SHOW_SURFACE_ALLOC",
    "WM_DEBUG_APP_TRANSITIONS",
    "WM_DEBUG_ANIM",
    "WM_DEBUG_APP_TRANSITIONS_ANIM",
    "WM_DEBUG_RECENTS_ANIMATIONS",
    "WM_DEBUG_DRAW",
    "WM_DEBUG_REMOTE_ANIMATIONS",
    "WM_DEBUG_SCREEN_ON",
    "WM_DEBUG_KEEP_SCREEN_ON",
    "WM_DEBUG_WINDOW_MOVEMENT",
    "WM_DEBUG_IME",
    "WM_DEBUG_WINDOW_ORGANIZER",
    "WM_DEBUG_SYNC_ENGINE",
    "WM_DEBUG_WINDOW_TRANSITIONS",
    "WM_DEBUG_WINDOW_TRANSITIONS_MIN",
    "WM_DEBUG_WINDOW_INSETS",
    "WM_DEBUG_CONTENT_RECORDING",
    "WM_DEBUG_WALLPAPER",
    "WM_DEBUG_BACK_PREVIEW",
    "WM_DEBUG_DREAM",
    "TEST_GROUP",
];
const WM_DEBUG_ANIM: usize = 18;
const WM_ERROR: usize = 0;
const WM_SHOW_TRANSACTIONS: usize = 15;
const WM_DEBUG_WINDOW_MOVEMENT: usize = 25;
const WM_DEBUG_SCREEN_ON: usize = 23;

struct Group {
    log_to_proto: AtomicBool,
    log_to_logcat: AtomicBool,
}

struct Groups {
    by_ordinal: [Group; GROUP_NAMES.len()],
}

static GROUPS: Lazy<Groups> = Lazy::new(|| {
    let groups = Groups { by_ordinal: std::array::from_fn(|index| Group {
        log_to_proto: AtomicBool::new(true),
        log_to_logcat: AtomicBool::new(matches!(index, 0 | 30 | 32 | 34 | 35)),
    }) };
    // The same protected Base class map also accepts original Shell enum
    // objects; do not create a separate Framework-only by-name policy table.
    base_sdk_owner::register_framework_groups(&GROUP_NAMES);
    groups
});

static INSTANCE: Lazy<BaseProtoLogImpl> = Lazy::new(|| {
    // ProtoLogImpl evaluates `new File` and `new ProtoLogViewerConfigReader`
    // before entering BaseProtoLogImpl's constructor. Base field initialization
    // allocates mProtoLogEnabledLock before its body creates mBuffer.
    let log_file = "/data/misc/wmtrace/wm_log.winscope".to_utf16_vec();
    let viewer_config = ViewerConfig::new();
    BaseProtoLogImpl::new(log_file, "/system/etc/protolog.conf.json.gz".to_utf16_vec(),
        1024 * 1024, viewer_config, 1024)
});

/// The reached AppTransition call: ProtoLogImpl.isEnabled(WM_DEBUG_ANIM).
/// This reads the group object and the same process singleton's lock-free
/// mutable enable bit, including first-access singleton construction.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub extern "C" fn native_protolog_wm_debug_anim_enabled() -> bool {
    is_enabled(WM_DEBUG_ANIM)
}

fn is_enabled(ordinal: usize) -> bool {
    let group = &GROUPS.by_ordinal[ordinal];
    group.log_to_logcat.load(Ordering::SeqCst)
        || (group.log_to_proto.load(Ordering::SeqCst)
            && INSTANCE.is_proto_enabled())
}

/// Original WM_ERROR gate, before ProtoLogTool evaluates String.valueOf arguments.
pub fn wm_error_enabled() -> bool { is_enabled(WM_ERROR) }

/// Original generated WM_DEBUG_ADD_REMOVE gate, before its arguments are evaluated.
pub fn wm_debug_add_remove_enabled() -> bool { is_enabled(5) }

/// Original generated configuration gate; String arguments are evaluated only after it.
pub fn wm_debug_configuration_enabled() -> bool { is_enabled(6) }

/// Original generated ActivityRecord stop-state gate before String.valueOf.
pub fn wm_debug_states_enabled() -> bool { is_enabled(12) }

/// Original transformed stop-state sites, sharing the same group and singleton.
pub fn log_wm_debug_states(priority: i32, hash: i32, args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(12, priority, hash, None, args)
}

/// Original DisplayRotation generated orientation-group gate and stripped-format calls.
pub fn wm_debug_orientation_enabled() -> bool { is_enabled(1) }

/// Same group/singleton and generated source hash, no separate WMS logger or cached policy.
pub fn verbose_wm_debug_orientation(hash: i32, args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(1, 2, hash, None, args)
}

/// The original initial/global configuration transformed call on this shared ProtoLog owner.
pub fn verbose_wm_debug_configuration(hash: i32, config: &[u16])
    -> Result<(), CallbackFailure> {
    log_strings(6, 2, hash, None, &[Some(config)])
}

/// Original transformed WPC configuration-send call, retaining the two String
/// arguments and the stripped null format of the existing platform log site.
pub fn verbose_wm_debug_configuration_send(name: &[u16], config: &[u16])
    -> Result<(), CallbackFailure> {
    log_strings(6, 2, 1_049_367_566, None, &[Some(name), Some(config)])
}

/// Original generated ATMS IME-process warnings. The format is stripped by the
/// platform tool; Number.longValue's decimal is the existing text projection.
/// Enabled binary proto output retains this owner's explicit unpaired boundary.
pub fn warn_wm_debug_configuration(hash: i32, pid: Option<i32>)
    -> Result<(), CallbackFailure> {
    match pid {
        None => log_strings(6, 5, hash, None, &[]),
        Some(pid) => {
            let decimal = i64::from(pid).to_string().to_utf16_vec();
            log_strings(6, 5, hash, None, &[Some(&decimal)])
        },
    }
}

/// Original generated WallpaperWindowToken.addWindow focus diagnostic gate.
pub fn wm_debug_focus_enabled() -> bool { is_enabled(9) }
/// Original WM_DEBUG_FOCUS_LIGHT gate for WMS.reportFocusChanged. The two
/// String.valueOf arguments are evaluated only after this same live gate.
pub fn wm_debug_focus_light_enabled() -> bool { is_enabled(2) }

/// Original generated INFO call; hash 115358443 is the platform viewer-config
/// entry, not a new diagnostic/event identifier.
pub fn info_wm_debug_focus_light_strings(args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(2, 4, 115358443, None, args)
}

/// Original WM_SHOW_TRANSACTIONS gate, including the same live proto-enabled bit.
pub fn wm_show_transactions_enabled() -> bool { is_enabled(WM_SHOW_TRANSACTIONS) }

/// The WindowToken child-removal call's original WM_DEBUG_WINDOW_MOVEMENT gate.
pub fn wm_debug_window_movement_enabled() -> bool { is_enabled(WM_DEBUG_WINDOW_MOVEMENT) }

/// The original generated ActivityRecord commitVisibility WM_DEBUG_APP_TRANSITIONS gate.
/// It reads the same group/ProtoLogImpl state rather than a separate launch diagnostic flag.
pub fn wm_debug_app_transitions_enabled() -> bool { is_enabled(17) }

/// Original generated starting-window gate reads the same group/singleton.
pub fn wm_debug_starting_window_enabled() -> bool { is_enabled(14) }

/// Same live gates used by the transformed animation-finished calls.
pub fn wm_debug_anim_enabled() -> bool { is_enabled(WM_DEBUG_ANIM) }
/// Same WM_DEBUG_IME gate, before animation screenshot arguments.
pub fn wm_debug_ime_enabled() -> bool { is_enabled(26) }
/// Original transition-done wallpaper diagnostic's same group state.
pub fn wm_debug_wallpaper_enabled() -> bool { is_enabled(33) }

/// Original generated TaskFragmentOrganizer registration diagnostic gate.
pub fn wm_debug_window_organizer_enabled() -> bool { is_enabled(27) }

/// Original generated SyncEngine gate, before evaluating object diagnostics.
pub fn wm_debug_sync_engine_enabled() -> bool { is_enabled(28) }

/// Original transformed SyncEngine and WindowContainer verbose calls.
pub fn verbose_wm_debug_sync_engine_strings(hash: i32, args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(28, 2, hash, None, args)
}

/// Original generated transitions-min gate, before evaluating the sync ID.
pub fn wm_debug_window_transitions_min_enabled() -> bool { is_enabled(30) }

/// Original transformed legacy-sync queue log; this group's text format is retained.
pub fn verbose_wm_debug_window_transitions_min_strings(hash: i32, format: &[u16],
    args: &[Option<&[u16]>]) -> Result<(), CallbackFailure> {
    log_strings(30, 2, hash, Some(format), args)
}

/// Original screen-on group gate, before generated argument evaluation.
pub fn wm_debug_screen_on_enabled() -> bool { is_enabled(WM_DEBUG_SCREEN_ON) }

/// Original transformed screen-on calls: the format is stripped in services.core.protolog.
/// The shared owner checks proto output before the selected logcat string representation.
pub fn log_wm_screen_on(priority: i32, hash: i32, args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(WM_DEBUG_SCREEN_ON, priority, hash, None, args)
}

/// Original generated five boolean arguments (mask 1023), in their evaluation order.
/// Positive proto output remains the same explicit unpaired owner branch, not string fields.
pub fn debug_wm_screen_on_bools(hash: i32, values: &[bool; 5])
    -> Result<(), CallbackFailure> {
    let values: Vec<Vec<u16>> = values.iter()
        .map(|value| value.to_string().to_utf16_vec()).collect();
    let args: Vec<Option<&[u16]>> = values.iter().map(|value| Some(value.as_slice())).collect();
    log_strings(WM_DEBUG_SCREEN_ON, 3, hash, None, &args)
}

/// Original transformed WallpaperWindowToken setVisible diagnostic. The caller
/// evaluates this same token's Object.toString only after the shared group gate.
/// The non-text-enabled group's format is stripped by the original ProtoLogTool.
pub fn debug_wm_debug_wallpaper_token(hash: i32, token: &[u16], visible: bool)
    -> Result<(), CallbackFailure> {
    let visible = visible.to_string().to_utf16_vec();
    log_strings(33, 3, hash, None, &[Some(token), Some(&visible)])
}

/// Original WallpaperController string arguments, already evaluated by the
/// caller after the shared wallpaper group gate; transformed format is stripped.
pub fn debug_wm_debug_wallpaper_strings(hash: i32, args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(33, 3, hash, None, args)
}

/// Original WallpaperWindowToken.commitVisibility verbose call with the same
/// two boolean values, preserving the generated argument evaluation order.
pub fn verbose_wm_debug_app_transitions_token(hash: i32, token: &[u16],
    visible: bool, visible_requested: bool) -> Result<(), CallbackFailure> {
    let visible = visible.to_string().to_utf16_vec();
    let visible_requested = visible_requested.to_string().to_utf16_vec();
    log_strings(17, 2, hash, None, &[Some(token), Some(&visible), Some(&visible_requested)])
}

/// Original setClientVisible diagnostic: same token, boolean and already
/// evaluated Debug.getCallers(5) value, not a reconstructed stack or logger.
pub fn verbose_wm_debug_app_transitions_client_visible(hash: i32, token: &[u16],
    visible: bool, callers: &[u16]) -> Result<(), CallbackFailure> {
    let visible = visible.to_string().to_utf16_vec();
    log_strings(17, 2, hash, None, &[Some(token), Some(&visible), Some(callers)])
}

/// Original WallpaperWindowToken.addWindow focus call; its two String-value
/// arguments are evaluated only after the same live group gate above.
pub fn debug_wm_debug_focus_window(hash: i32, window: &[u16], callers: &[u16])
    -> Result<(), CallbackFailure> {
    log_strings(9, 3, hash, None, &[Some(window), Some(callers)])
}

/// Original transformed screen-turning-on info call with no arguments.
pub fn info_wm_screen_on(hash: i32) -> Result<(), CallbackFailure> {
    log_strings(WM_DEBUG_SCREEN_ON, 4, hash, None, &[])
}

/// Original stripped services.core.proto call, retaining its Binder/uid/pid arguments.
pub fn verbose_wm_debug_window_organizer(hash: i32, organizer: &[u16], uid: i32, pid: i32)
    -> Result<(), CallbackFailure> {
    let uid: Vec<u16> = i64::from(uid).to_string().to_utf16_vec();
    let pid: Vec<u16> = i64::from(pid).to_string().to_utf16_vec();
    log_strings(27, 2, hash, None, &[Some(organizer), Some(&uid), Some(&pid)])
}

/// Original TaskOrganizerController registration/notification transformed calls.
/// The caller first evaluates this same group's live generated enable gate.
pub fn verbose_wm_debug_window_organizer_strings(hash: i32, args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(27, 2, hash, None, args)
}

/// Original TaskOrganizerController's transformed unknown-display error.
pub fn error_wm_debug_window_organizer_strings(hash: i32, args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(27, 6, hash, None, args)
}

/// Original DisplayAreaOrganizerController untrusted-display transformed warning.
pub fn warn_wm_debug_window_organizer_strings(hash: i32, args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(27, 5, hash, None, args)
}

/// These groups' generated format strings are stripped in services.core.protolog.srcjar.
pub fn info_wm_debug_anim_strings(hash: i32, args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(WM_DEBUG_ANIM, 4, hash, None, args)
}

/// Original stripped WindowStateAnimator animation selection diagnostic.
pub fn verbose_wm_debug_anim_strings(hash: i32, args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(WM_DEBUG_ANIM, 2, hash, None, args)
}

/// Original transformed WindowState exit flag diagnostic.
pub fn debug_wm_debug_anim_strings(hash: i32, args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(WM_DEBUG_ANIM, 3, hash, None, args)
}

/// Original transformed exit-animation removal diagnostic.
pub fn verbose_wm_debug_add_remove_strings(hash: i32, args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(5, 2, hash, None, args)
}

/// Generated theme argument is Number.longValue(), retaining its signed int value.
pub fn verbose_wm_debug_starting_window_int(hash: i32, value: i32)
    -> Result<(), CallbackFailure> {
    let decimal = i64::from(value).to_string().to_utf16_vec();
    log_strings(14, 2, hash, None, &[Some(&decimal)])
}

/// Original transformed verbose call; its non-text group's format is stripped.
pub fn verbose_wm_debug_starting_window_strings(hash: i32, args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(14, 2, hash, None, args)
}

/// Original generated WindowToken warning; its format is stripped because the
/// group is not text-enabled by default, just as in services.core.protolog.srcjar.
pub fn warn_wm_debug_window_movement_strings(hash: i32, args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(WM_DEBUG_WINDOW_MOVEMENT, 5, hash, None, args)
}

/// Original transformed WM_ERROR warning with String arguments and its generated hash.
pub fn warn_wm_error_strings(hash: i32, format: &[u16], args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(WM_ERROR, 5, hash, Some(format), args)
}

/// Generated integral argument: ProtoLogTool supplies Number.longValue(), whose
/// decimal spelling is consumed by TextUtils.formatSimple's reached `%d` branch.
pub fn warn_wm_error_int(hash: i32, format: &[u16], value: i32)
    -> Result<(), CallbackFailure> {
    let decimal = i64::from(value).to_string().to_utf16_vec();
    log_strings(WM_ERROR, 5, hash, Some(format), &[Some(&decimal)])
}

/// Original constructor's transformed WM_ERROR error with two object strings.
pub fn error_wm_error_strings(hash: i32, format: &[u16], args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(WM_ERROR, 6, hash, Some(format), args)
}

/// This group's format is stripped by ProtoLogTool, not a replacement Slog call.
pub fn info_wm_debug_add_remove(hash: i32) -> Result<(), CallbackFailure> {
    log_strings(5, 4, hash, None, &[])
}

/// Original transformed WM_SHOW_TRANSACTIONS info call, whose format is stripped by
/// ProtoLogTool because the group is not text-enabled by default.
pub fn info_wm_show_transactions_strings(hash: i32, args: &[Option<&[u16]>])
    -> Result<(), CallbackFailure> {
    log_strings(WM_SHOW_TRANSACTIONS, 4, hash, None, args)
}

fn log_strings(ordinal: usize, priority: i32, hash: i32, format: Option<&[u16]>,
    args: &[Option<&[u16]>]) -> Result<(), CallbackFailure> {
    // ProtoLogImpl.w/i obtains the singleton before BaseProtoLogImpl.log reads
    // either group flag. Enabled proto output is an explicit unpaired branch,
    // not a fabricated false value or successful write to a private buffer.
    let instance = &*INSTANCE;
    let group = &GROUPS.by_ordinal[ordinal];
    instance.log_strings(group.log_to_proto.load(Ordering::SeqCst),
        group.log_to_logcat.load(Ordering::SeqCst),
        &"WindowManager".to_utf16_vec(), priority, hash, format, args)
}
