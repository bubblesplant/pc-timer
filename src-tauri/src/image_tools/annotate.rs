use std::borrow::Borrow;

use image::{Pixel, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};

use super::{CommandError, ImageRect, windows_io};

const MAX_STROKE_WIDTH: u32 = 64;
const MAX_MOSAIC_BRUSH_WIDTH: u32 = 128;
const MAX_PEN_POINTS: usize = 4_096;
const MAX_TEXT_CHARS: usize = 1_024;
const MAX_RENDER_WORK: u64 = 160_000_000;

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub(super) struct Point {
    x: i32,
    y: i32,
}

impl Point {
    fn validate(self, image: &RgbaImage) -> Result<(), CommandError> {
        if self.x < 0
            || self.y < 0
            || self.x as u32 >= image.width()
            || self.y as u32 >= image.height()
        {
            return Err(CommandError::invalid("标注坐标超出图片范围。"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Stroke {
    color: String,
    width_px: u32,
}

impl Stroke {
    fn validate(&self) -> Result<(), CommandError> {
        if !(1..=MAX_STROKE_WIDTH).contains(&self.width_px) {
            return Err(CommandError::invalid("标注线宽必须在 1 到 64 像素之间。"));
        }
        color(&self.color).map(|_| ())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(super) enum Operation {
    Rectangle {
        bounds: ImageRect,
        stroke: Stroke,
    },
    Arrow {
        start: Point,
        end: Point,
        stroke: Stroke,
    },
    Pen {
        points: Vec<Point>,
        stroke: Stroke,
    },
    Text {
        position: Point,
        text: String,
        color: String,
        font_size_px: u32,
    },
    Mosaic {
        bounds: ImageRect,
        block_size_px: u32,
    },
    MosaicBrush {
        points: Vec<Point>,
        width_px: u32,
        block_size_px: u32,
    },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(super) enum EditChange {
    Apply { operation: Operation },
    Replace { index: usize, operation: Operation },
    Undo,
    Redo,
}

impl Operation {
    pub(super) fn storage_bytes(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::Rectangle { stroke, .. } | Self::Arrow { stroke, .. } => stroke.color.len(),
                Self::Pen { points, stroke } => {
                    points.len() * size_of::<Point>() + stroke.color.len()
                }
                Self::MosaicBrush { points, .. } => points.len() * size_of::<Point>(),
                Self::Text { text, color, .. } => text.len() + color.len(),
                Self::Mosaic { .. } => 0,
            }
    }

    pub(super) fn validate(&self, image: &RgbaImage) -> Result<(), CommandError> {
        match self {
            Self::Rectangle { bounds, stroke } => {
                bounds.check(image)?;
                stroke.validate()?;
            }
            Self::Arrow { start, end, stroke } => {
                start.validate(image)?;
                end.validate(image)?;
                stroke.validate()?;
            }
            Self::Pen { points, stroke } => {
                if points.is_empty() || points.len() > MAX_PEN_POINTS {
                    return Err(CommandError::limit("画笔轨迹为空或超过 4096 点。"));
                }
                for point in points {
                    point.validate(image)?;
                }
                stroke.validate()?;
            }
            Self::Text {
                position,
                text,
                color: fill,
                font_size_px,
            } => {
                position.validate(image)?;
                color(fill)?;
                if text.trim().is_empty()
                    || text.contains('\0')
                    || text.chars().count() > MAX_TEXT_CHARS
                {
                    return Err(CommandError::invalid("文字标注为空或超过 1024 字。"));
                }
                if !(8..=128).contains(font_size_px) {
                    return Err(CommandError::invalid("字号必须在 8 到 128 像素之间。"));
                }
            }
            Self::Mosaic {
                bounds,
                block_size_px,
            } => {
                bounds.check(image)?;
                check_mosaic_block_size(*block_size_px)?;
            }
            Self::MosaicBrush {
                points,
                width_px,
                block_size_px,
            } => {
                if points.is_empty() || points.len() > MAX_PEN_POINTS {
                    return Err(CommandError::limit("马赛克笔刷轨迹为空或超过 4096 点。"));
                }
                for point in points {
                    point.validate(image)?;
                }
                if !(1..=MAX_MOSAIC_BRUSH_WIDTH).contains(width_px) {
                    return Err(CommandError::invalid(
                        "马赛克笔刷宽度必须在 1 到 128 像素之间。",
                    ));
                }
                check_mosaic_block_size(*block_size_px)?;
            }
        }
        Ok(())
    }

    fn work(&self, image: &RgbaImage) -> u64 {
        let lines = |points: &[Point], stroke: &Stroke| {
            let distance: u64 = points
                .windows(2)
                .map(|pair| {
                    u64::from(
                        pair[0]
                            .x
                            .abs_diff(pair[1].x)
                            .max(pair[0].y.abs_diff(pair[1].y)),
                    ) + u64::from(stroke.width_px)
                        + 2
                })
                .sum();
            let columns = u64::from(stroke.width_px) * 2 + 4;
            let area = if let Some(first) = points.first() {
                let (left, top, right, bottom) =
                    points
                        .iter()
                        .fold((first.x, first.y, first.x, first.y), |bounds, point| {
                            (
                                bounds.0.min(point.x),
                                bounds.1.min(point.y),
                                bounds.2.max(point.x),
                                bounds.3.max(point.y),
                            )
                        });
                (u64::from(left.abs_diff(right)) + columns)
                    * (u64::from(top.abs_diff(bottom)) + columns)
            } else {
                0
            };
            area + distance * columns
        };
        match self {
            Self::Rectangle { bounds, stroke } => lines(&rectangle(*bounds), stroke),
            Self::Arrow { start, end, stroke } => {
                lines(&arrow(*start, *end, stroke.width_px), stroke)
            }
            Self::Pen { points, stroke } => lines(points, stroke),
            Self::Text {
                position,
                text,
                font_size_px,
                ..
            } => {
                let (width, height) = text_extent(image, *position, text, *font_size_px);
                u64::from(width) * u64::from(height)
            }
            Self::Mosaic { bounds, .. } => u64::from(bounds.width) * u64::from(bounds.height) * 2,
            Self::MosaicBrush {
                points,
                width_px,
                block_size_px,
            } => mosaic_brush_work(image, points, *width_px, *block_size_px),
        }
    }

    fn apply(&self, image: &mut RgbaImage) -> Result<(), CommandError> {
        match self {
            Self::Rectangle { bounds, stroke } => paint_stroke(image, &rectangle(*bounds), stroke),
            Self::Arrow { start, end, stroke } => {
                paint_stroke(image, &arrow(*start, *end, stroke.width_px), stroke)
            }
            Self::Pen { points, stroke } => paint_stroke(image, points, stroke),
            Self::Text {
                position,
                text,
                color: fill,
                font_size_px,
            } => {
                let (width, height) = text_extent(image, *position, text, *font_size_px);
                let mask = windows_io::text_mask(text, *font_size_px, width, height)?;
                let fill = color(fill)?;
                for (index, alpha) in mask.into_iter().enumerate() {
                    if alpha != 0 {
                        let column = index as u32 % width;
                        let row = index as u32 / width;
                        paint_pixel(
                            image,
                            position.x as u32 + column,
                            position.y as u32 + row,
                            fill,
                            alpha,
                        );
                    }
                }
                Ok(())
            }
            Self::Mosaic {
                bounds,
                block_size_px,
            } => mosaic(image, *bounds, *block_size_px),
            Self::MosaicBrush {
                points,
                width_px,
                block_size_px,
            } => {
                mosaic_brush(image, points, *width_px, *block_size_px);
                Ok(())
            }
        }
    }
}

pub(super) fn render<T: Borrow<Operation>>(
    base: &RgbaImage,
    operations: &[T],
) -> Result<RgbaImage, CommandError> {
    let mut work = 0_u64;
    for operation in operations {
        work = work.saturating_add(operation.borrow().work(base));
        if work > MAX_RENDER_WORK {
            return Err(CommandError::limit(
                "标注工作量已超过上限，请减少笔迹或缩小马赛克区域。",
            ));
        }
    }
    let mut rendered = base.clone();
    for operation in operations {
        operation.borrow().apply(&mut rendered)?;
    }
    Ok(rendered)
}

fn color(value: &str) -> Result<Rgba<u8>, CommandError> {
    let bytes = value.as_bytes();
    if bytes.len() != 9 || bytes[0] != b'#' || !bytes[1..].iter().all(u8::is_ascii_hexdigit) {
        return Err(CommandError::invalid("标注颜色必须使用 #RRGGBBAA。"));
    }
    let packed = u32::from_str_radix(&value[1..], 16)
        .map_err(|_| CommandError::invalid("标注颜色无效。"))?;
    Ok(Rgba(packed.to_be_bytes()))
}

fn rectangle(bounds: ImageRect) -> [Point; 5] {
    let left = bounds.x;
    let top = bounds.y;
    let right = left + bounds.width as i32 - 1;
    let bottom = top + bounds.height as i32 - 1;
    [
        Point { x: left, y: top },
        Point { x: right, y: top },
        Point {
            x: right,
            y: bottom,
        },
        Point { x: left, y: bottom },
        Point { x: left, y: top },
    ]
}

fn arrow(start: Point, end: Point, width: u32) -> [Point; 5] {
    let delta_x = f64::from(end.x - start.x);
    let delta_y = f64::from(end.y - start.y);
    let length = delta_x.hypot(delta_y);
    if length < 1.0 {
        return [start; 5];
    }
    let direction_x = delta_x / length;
    let direction_y = delta_y / length;
    let head = (length * 0.24).min((f64::from(width) * 3.5).max(9.0));
    let center_x = f64::from(end.x) - direction_x * head;
    let center_y = f64::from(end.y) - direction_y * head;
    let spread = head * 0.55;
    let wing = |sign: f64| Point {
        x: (center_x + sign * direction_y * spread).round() as i32,
        y: (center_y - sign * direction_x * spread).round() as i32,
    };
    [start, end, wing(1.0_f64), end, wing(-1.0_f64)]
}

fn text_extent(image: &RgbaImage, position: Point, text: &str, size: u32) -> (u32, u32) {
    let lines = text.split('\n');
    let widest = lines
        .clone()
        .map(|line| line.encode_utf16().count())
        .max()
        .unwrap_or(1) as u32;
    let rows = lines.count() as u32;
    (
        (image.width() - position.x as u32).min(widest.max(1) * size * 2 + size),
        (image.height() - position.y as u32).min(rows.max(1) * size * 2),
    )
}

fn check_mosaic_block_size(size: u32) -> Result<(), CommandError> {
    if !(2..=128).contains(&size) {
        return Err(CommandError::invalid("马赛克块必须在 2 到 128 像素之间。"));
    }
    Ok(())
}

fn stroke_padding(radius: f64) -> (i32, i32) {
    let outer = radius + 0.5;
    (
        outer.ceil() as i32,
        (outer * std::f64::consts::SQRT_2).ceil() as i32,
    )
}

fn stroke_bounds(image: &RgbaImage, points: &[Point], margin: i32) -> Option<(i32, i32, i32, i32)> {
    let first = points.first()?;
    let (left, top, right, bottom) =
        points
            .iter()
            .fold((first.x, first.y, first.x, first.y), |bounds, point| {
                (
                    bounds.0.min(point.x),
                    bounds.1.min(point.y),
                    bounds.2.max(point.x),
                    bounds.3.max(point.y),
                )
            });
    Some((
        (left - margin).max(0),
        (top - margin).max(0),
        (right + margin + 1).min(image.width() as i32),
        (bottom + margin + 1).min(image.height() as i32),
    ))
}

struct Mask {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    coverage: Vec<u8>,
}

impl Mask {
    fn stroke(image: &RgbaImage, points: &[Point], width: u32) -> Option<Self> {
        let radius = f64::from(width) / 2.0;
        let (margin, band) = stroke_padding(radius);
        let (left, top, right, bottom) = stroke_bounds(image, points, margin)?;
        let mut mask = Self {
            left,
            top,
            right,
            bottom,
            coverage: vec![0; (right - left) as usize * (bottom - top) as usize],
        };
        if let [point] = points {
            mask.line(*point, *point, radius, margin, band);
        }
        for pair in points.windows(2) {
            mask.line(pair[0], pair[1], radius, margin, band);
        }
        Some(mask)
    }

    fn width(&self) -> usize {
        (self.right - self.left) as usize
    }

    fn mark(&mut self, column: i32, row: i32, alpha: u8) {
        let index = (row - self.top) as usize * self.width() + (column - self.left) as usize;
        self.coverage[index] = self.coverage[index].max(alpha);
    }

    fn line(&mut self, start: Point, end: Point, radius: f64, margin: i32, band: i32) {
        let horizontal = start.x.abs_diff(end.x) >= start.y.abs_diff(end.y);
        let (
            start_major,
            start_minor,
            end_major,
            end_minor,
            min_major,
            max_major,
            min_minor,
            max_minor,
        ) = if horizontal {
            (
                start.x,
                start.y,
                end.x,
                end.y,
                self.left,
                self.right,
                self.top,
                self.bottom,
            )
        } else {
            (
                start.y,
                start.x,
                end.y,
                end.x,
                self.top,
                self.bottom,
                self.left,
                self.right,
            )
        };
        let delta_major = f64::from(end_major - start_major);
        let delta_minor = f64::from(end_minor - start_minor);
        let length_squared = delta_major * delta_major + delta_minor * delta_minor;
        for major in min_major.max(start_major.min(end_major) - margin)
            ..max_major.min(start_major.max(end_major) + margin + 1)
        {
            let offset_major = f64::from(major - start_major);
            let fraction = if delta_major == 0.0 {
                0.0
            } else {
                (offset_major / delta_major).clamp(0.0, 1.0)
            };
            let center = start_minor + (delta_minor * fraction).round() as i32;
            for minor in min_minor.max(center - band)..max_minor.min(center + band + 1) {
                let offset_minor = f64::from(minor - start_minor);
                let nearest = if length_squared == 0.0 {
                    0.0
                } else {
                    ((offset_major * delta_major + offset_minor * delta_minor) / length_squared)
                        .clamp(0.0, 1.0)
                };
                let distance = (offset_major - nearest * delta_major)
                    .hypot(offset_minor - nearest * delta_minor);
                let alpha = ((radius + 0.5 - distance).clamp(0.0, 1.0) * 255.0).round() as u8;
                if horizontal {
                    self.mark(major, minor, alpha);
                } else {
                    self.mark(minor, major, alpha);
                }
            }
        }
    }
}

fn paint_stroke(
    image: &mut RgbaImage,
    points: &[Point],
    stroke: &Stroke,
) -> Result<(), CommandError> {
    let fill = color(&stroke.color)?;
    if fill[3] == 0 {
        return Ok(());
    }
    let Some(mask) = Mask::stroke(image, points, stroke.width_px) else {
        return Ok(());
    };
    let left = mask.left as u32;
    let top = mask.top as u32;
    let width = mask.width() as u32;
    for (index, alpha) in mask.coverage.into_iter().enumerate() {
        if alpha != 0 {
            paint_pixel(
                image,
                left + index as u32 % width,
                top + index as u32 / width,
                fill,
                alpha,
            );
        }
    }
    Ok(())
}

fn paint_pixel(image: &mut RgbaImage, column: u32, row: u32, mut fill: Rgba<u8>, coverage: u8) {
    fill[3] = ((u16::from(fill[3]) * u16::from(coverage) + 127) / 255) as u8;
    image.get_pixel_mut(column, row).blend(&fill);
}

fn mosaic(image: &mut RgbaImage, bounds: ImageRect, size: u32) -> Result<(), CommandError> {
    let (left, top, width, height) = bounds.check(image)?;
    let right = left + width;
    let bottom = top + height;
    for row in (top..bottom).step_by(size as usize) {
        for column in (left..right).step_by(size as usize) {
            let block_right = (column + size).min(right);
            let block_bottom = (row + size).min(bottom);
            let mean = block_color(image, column, row, block_right, block_bottom);
            for pixel_row in row..block_bottom {
                for pixel_column in column..block_right {
                    image.put_pixel(pixel_column, pixel_row, mean);
                }
            }
        }
    }
    Ok(())
}

fn block_color(image: &RgbaImage, left: u32, top: u32, right: u32, bottom: u32) -> Rgba<u8> {
    let mut channels = [0_u64; 4];
    for row in top..bottom {
        for column in left..right {
            let pixel = image.get_pixel(column, row);
            let alpha = u64::from(pixel[3]);
            for channel in 0..3 {
                channels[channel] += u64::from(pixel[channel]) * alpha;
            }
            channels[3] += alpha;
        }
    }
    let area = u64::from(right - left) * u64::from(bottom - top);
    if channels[3] == 0 {
        Rgba([0; 4])
    } else {
        Rgba([
            (channels[0] / channels[3]) as u8,
            (channels[1] / channels[3]) as u8,
            (channels[2] / channels[3]) as u8,
            (channels[3] / area) as u8,
        ])
    }
}

fn mosaic_brush_work(image: &RgbaImage, points: &[Point], width: u32, size: u32) -> u64 {
    let (margin, band) = stroke_padding(f64::from(width) / 2.0);
    let Some((left, top, right, bottom)) = stroke_bounds(image, points, margin) else {
        return 0;
    };
    let mask_area = (right - left) as u64 * (bottom - top) as u64;
    let aligned_span = |start: i32, end: i32, limit: u32| {
        u64::from(((end as u32).div_ceil(size) * size).min(limit) - start as u32 / size * size)
    };
    let block_area =
        aligned_span(left, right, image.width()) * aligned_span(top, bottom, image.height());
    let padding = (margin * 2 + 1) as u64;
    let band_width = (band * 2 + 1) as u64;
    let samples = if points.len() == 1 {
        padding * band_width
    } else {
        points
            .windows(2)
            .map(|pair| {
                (u64::from(
                    pair[0]
                        .x
                        .abs_diff(pair[1].x)
                        .max(pair[0].y.abs_diff(pair[1].y)),
                ) + padding)
                    * band_width
            })
            .sum::<u64>()
    };
    samples + mask_area * 3 + block_area
}

fn mosaic_brush(image: &mut RgbaImage, points: &[Point], width: u32, size: u32) {
    let Some(mask) = Mask::stroke(image, points, width) else {
        return;
    };
    let left = mask.left as u32;
    let top = mask.top as u32;
    let right = mask.right as u32;
    let bottom = mask.bottom as u32;
    let mask_width = mask.width();
    for row in (top / size * size..bottom).step_by(size as usize) {
        let block_bottom = (row + size).min(image.height());
        for column in (left / size * size..right).step_by(size as usize) {
            let block_right = (column + size).min(image.width());
            let mut mean = None;
            for pixel_row in row.max(top)..block_bottom.min(bottom) {
                let row_offset = (pixel_row - top) as usize * mask_width;
                for pixel_column in column.max(left)..block_right.min(right) {
                    if mask.coverage[row_offset + (pixel_column - left) as usize] == 0 {
                        continue;
                    }
                    let fill = *mean.get_or_insert_with(|| {
                        block_color(image, column, row, block_right, block_bottom)
                    });
                    image.put_pixel(pixel_column, pixel_row, fill);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_and_clips_a_translucent_outline_without_darkening_corners() {
        let base = RgbaImage::from_pixel(8, 6, Rgba([255, 255, 255, 255]));
        let operation = Operation::Rectangle {
            bounds: ImageRect {
                x: 0,
                y: 0,
                width: 8,
                height: 6,
            },
            stroke: Stroke {
                color: "#00000080".into(),
                width_px: 1,
            },
        };
        operation.validate(&base).unwrap();
        let result = render(&base, &[operation]).unwrap();
        assert_eq!(result.get_pixel(0, 0), result.get_pixel(5, 0));
        assert_eq!(result.get_pixel(4, 3), base.get_pixel(4, 3));
        assert_ne!(result.get_pixel(0, 0), base.get_pixel(0, 0));
    }

    #[test]
    fn pixelates_only_the_requested_region() {
        let mut base = RgbaImage::from_pixel(3, 2, Rgba([0, 0, 0, 255]));
        base.put_pixel(0, 0, Rgba([252, 120, 40, 255]));
        let operation = Operation::Mosaic {
            bounds: ImageRect {
                x: 0,
                y: 0,
                width: 2,
                height: 2,
            },
            block_size_px: 2,
        };
        let result = render(&base, &[operation]).unwrap();
        assert_eq!(result.get_pixel(0, 0).0, [63, 30, 10, 255]);
        assert_eq!(result.get_pixel(1, 1), result.get_pixel(0, 0));
        assert_eq!(result.get_pixel(2, 1), base.get_pixel(2, 1));
    }
}
