// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! CutoutSpecification's edge anchors, bounds and safe insets.

use crate::native_path_parser::{create_path_from_path_data, PathParserError};
use crate::native_rect::Rect;
use native_utf16::EncodeUtf16 as _;

const LEFT: usize = 0;
const TOP: usize = 1;
const RIGHT: usize = 2;
const BOTTOM: usize = 3;

#[derive(Default)]
enum Vertical {
    #[default]
    Top,
    Center,
    Bottom,
}

#[derive(Default)]
struct Piece {
    horizontal: Option<usize>,
    vertical: Vertical,
    side: Option<usize>,
}

pub(super) struct Specification {
    pub bounds: [[i32; 4]; 4],
    pub safe: [i32; 4],
}

struct Parser {
    width: i32,
    height: i32,
    density: f32,
    pieces: [Option<Rect>; 4],
    safe: [i32; 4],
}

fn scale_rect(mut rect: Rect, ratio: f32) -> [i32; 4] {
    rect.scale(ratio);
    [rect.left, rect.top, rect.right, rect.bottom]
}

impl Parser {
    fn add(&mut self, text: &str, piece: &Piece) -> Result<(), PathParserError> {
        if text.encode_utf16().count() < "H1V1Z".len() {
            return Ok(());
        }
        let side = piece.side.unwrap_or(TOP);
        let path = create_path_from_path_data(Some(&text.to_utf16_vec()))?;
        let x = match piece.horizontal {
            Some(LEFT) => 0.0,
            Some(RIGHT) => self.width as f32,
            _ => self.width as f32 / 2.0,
        };
        let y = match piece.vertical {
            Vertical::Top => 0.0,
            Vertical::Center => self.height as f32 / 2.0,
            Vertical::Bottom => self.height as f32,
        };
        let [left, top, right, bottom] = path.bounds();
        let round = |value: f32, offset: f32| (f64::from(value * self.density + offset) + 0.5).floor() as i32;
        let bounds = Rect { left: round(left, x), top: round(top, y),
            right: round(right, x), bottom: round(bottom, y) };
        if bounds.is_empty() || self.pieces[side].is_some() {
            return Ok(());
        }
        self.pieces[side] = Some(bounds);

        // A corner belongs to its declared bounding side, but may inset the adjacent
        // short edge. A piece spanning both short edges stays on its declared side.
        let portrait = self.width < self.height;
        let (short_start, short_end, start, end, size) = if portrait {
            (TOP, BOTTOM, bounds.top, bounds.bottom, self.height)
        } else {
            (LEFT, RIGHT, bounds.left, bounds.right, self.width)
        };
        let safe_side = if side != short_start && side != short_end && ((start <= 0) != (end >= size)) {
            if (start.wrapping_add(end) >> 1) < size / 2 { short_start } else { short_end }
        } else {
            side
        };
        let inset = match safe_side {
            LEFT if (1..self.width).contains(&bounds.right) => bounds.right,
            TOP if (1..self.height).contains(&bounds.bottom) => bounds.bottom,
            RIGHT if (1..self.width).contains(&bounds.left) => self.width - bounds.left,
            BOTTOM if (1..self.height).contains(&bounds.top) => self.height - bounds.top,
            _ => 0,
        };
        self.safe[safe_side] = self.safe[safe_side].max(inset);
        Ok(())
    }
}

pub(super) fn parse(text: &str, width: i32, height: i32, density: f32, ratio: f32)
    -> Result<Specification, PathParserError> {
    let mut buffer;
    let (mut text, density) = if let Some(dp) = text.rfind("@dp") {
        buffer = String::with_capacity(text.len() - 3);
        buffer.push_str(&text[..dp]);
        buffer.push_str(&text[dp + 3..]);
        (buffer.as_str(), density)
    } else {
        (text, 1.0)
    };
    let mut parser = Parser { width, height, density, pieces: [None; 4], safe: [0; 4] };
    let mut piece = Piece::default();
    let mut svg = String::new();
    while let Some(index) = text.find('@') {
        svg.push_str(&text[..index]);
        text = &text[index..];
        if let Some(rest) = text.strip_prefix("@left") {
            piece.horizontal.get_or_insert(LEFT);
            text = rest;
        } else if let Some(rest) = text.strip_prefix("@right") {
            piece.horizontal.get_or_insert(RIGHT);
            text = rest;
        } else if let Some(rest) = text.strip_prefix("@bind_left_cutout") {
            piece.side = Some(LEFT);
            text = rest;
        } else if let Some(rest) = text.strip_prefix("@bind_right_cutout") {
            piece.side = Some(RIGHT);
            text = rest;
        } else if let Some((rest, next)) = text.strip_prefix("@cutout")
            .map(|r| (r, Piece::default()))
            .or_else(|| text.strip_prefix("@bottom")
                .map(|r| (r, Piece { vertical: Vertical::Bottom, side: Some(BOTTOM), ..Piece::default() })))
            .or_else(|| text.strip_prefix("@center_vertical")
                .map(|r| (r, Piece { vertical: Vertical::Center, ..Piece::default() }))) {
            parser.add(&svg, &piece)?;
            svg.clear();
            piece = next;
            text = rest;
        } else {
            text = &text[1..];
        }
    }
    svg.push_str(text);
    parser.add(&svg, &piece)?;
    let bounds = parser.pieces.map(|piece| piece.map_or([0; 4], |rect| scale_rect(rect, ratio)));
    let safe = parser.safe.map(|inset| if ratio == 1.0 { inset } else { (inset as f32 * ratio + 0.5) as i32 });
    Ok(Specification { bounds, safe })
}
