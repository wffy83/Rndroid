// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/utils/quota/Category.java
// Copyright (C) 2019 The Android Open Source Project

//! Original Category name identity and Categorizer selection contract.

/// A quota category compares by name, as `Category.equals` does in Android 14.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Category(String);
impl Category {
    /// Constructs a category with its original immutable name.
    pub fn new(name: impl Into<String>) -> Self { Self(name.into()) }
    /// Returns the immutable name used by the quota owner and diagnostics.
    pub fn name(&self) -> &str { &self.0 }
}
impl std::fmt::Display for Category {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Category{{{}}}", self.0)
    }
}

/// Maps one user-package-tag combination to its live quota category.
pub trait Categorizer: Send + Sync {
    /// Selects the category at the original stat-refresh point, not at construction.
    fn get_category(&self, user_id: i32, package: &str, tag: Option<&str>) -> Category;
}

impl<F> Categorizer for F where F: Fn(i32, &str, Option<&str>) -> Category + Send + Sync {
    fn get_category(&self, user_id: i32, package: &str, tag: Option<&str>) -> Category {
        self(user_id, package, tag)
    }
}
