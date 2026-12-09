// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SelectionBuilder/DbQueryUtils composition for these real queries.
//! Every code unit and the original extra parentheses remain in the SQL input.
pub(crate) struct SelectionBuilder {
    clauses: Vec<Vec<u16>>,
}
impl SelectionBuilder {
    pub(crate) fn new(base: Option<&[u16]>) -> Self {
        let mut value = Self {
            clauses: Vec::new(),
        };
        value.add(base);
        value
    }
    pub(crate) fn add(&mut self, clause: Option<&[u16]>) -> &mut Self {
        if let Some(clause) = clause.filter(|clause| !clause.is_empty()) {
            self.clauses.push(clause.to_vec());
        }
        self
    }
    pub(crate) fn build(&self) -> Option<Vec<u16>> {
        if self.clauses.is_empty() {
            return None;
        }
        let mut result = Vec::new();
        for clause in &self.clauses {
            if !result.is_empty() {
                result.extend(" AND ".encode_utf16());
            }
            result.push(40);
            result.extend_from_slice(clause);
            result.push(41);
        }
        Some(result)
    }
}

pub(crate) fn equality_long(field: &str, value: i64) -> Vec<u16> {
    format!("({field} = {value})").encode_utf16().collect()
}
pub(crate) fn inequality_long(field: &str, value: i64) -> Vec<u16> {
    format!("({field} != {value})").encode_utf16().collect()
}
