// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LauncherModel routing for LauncherApps package callbacks.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PackageOperation {
    Add,
    Update,
    Remove,
    Unavailable,
    Suspend,
    Unsuspend,
    UserAvailability,
}

use PackageOperation::*;

/// Translate the LauncherApps callback kinds to LauncherModel operations.
/// The boolean indicates whether the callback carries a package array.
pub(crate) fn package_operation(kind: i32, replacing: bool) -> Option<(PackageOperation, bool)> {
    match (kind, replacing) {
        (1, _) => Some((Add, false)),
        (2, _) => Some((Remove, false)),
        (3, _) => Some((Update, false)),
        (4, _) => Some((Update, true)),
        (5, false) => Some((Unavailable, true)),
        (6, _) => Some((Suspend, true)),
        (7, _) => Some((Unsuspend, true)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_changed_and_available_enqueue_updates() {
        assert_eq!(package_operation(3, false), Some((Update, false)));
        assert_eq!(package_operation(4, true), Some((Update, true)));
        assert_eq!(package_operation(4, false), Some((Update, true)));
    }

    #[test]
    fn replacing_package_unavailability_does_not_enqueue_removal() {
        assert_eq!(package_operation(5, true), None);
        assert_eq!(package_operation(5, false), Some((Unavailable, true)));
        assert_eq!(package_operation(2, false), Some((Remove, false)));
    }
}
