// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original immutable BubbleEntity storage object; strings retain UTF-16 units.
/// Original Bubble storage value, shared by repository lists by the same Arc.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BubbleEntity {
    /// Original userId.
    pub user_id: i32,
    /// Original nonnull packageName.
    pub package_name: Vec<u16>,
    /// Original nonnull shortcutId.
    pub shortcut_id: Vec<u16>,
    /// Original nonnull key.
    pub key: Vec<u16>,
    /// Original desiredHeight.
    pub desired_height: i32,
    /// Original desiredHeightResId.
    pub desired_height_res_id: i32,
    /// Original nullable title, retaining empty versus null.
    pub title: Option<Vec<u16>>,
    /// Original taskId.
    pub task_id: i32,
    /// Original nullable locus.
    pub locus: Option<Vec<u16>>,
    /// Original isDismissable, initially false at its default caller.
    pub is_dismissable: bool,
}
