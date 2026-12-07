use std::sync::Arc;

use image::{
    ExtendedColorType, ImageEncoder, Rgba, RgbaImage,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};

use super::{Axis, CommandError};

const MAX_EDGE: u32 = 512;

pub(super) struct Committed {
    axis: Axis,
    cross: u32,
    chunks: Vec<(u32, Arc<RgbaImage>)>,
}

impl Committed {
    pub(super) fn new(axis: Axis, first: Arc<RgbaImage>) -> Self {
        let (cross, length) = axis.orient(first.width(), first.height());
        Self {
            axis,
            cross,
            chunks: vec![(length, first)],
        }
    }

    pub(super) fn push(&mut self, chunk: Arc<RgbaImage>) {
        let start = self.chunks.last().map_or(0, |(end, _)| *end);
        let (_, length) = self.axis.orient(chunk.width(), chunk.height());
        self.chunks.push((start + length, chunk));
    }

    pub(super) fn tiles(
        &self,
        after_sections: usize,
        expected_sections: usize,
    ) -> Result<Tiles, CommandError> {
        let chunks = self
            .chunks
            .get(after_sections..expected_sections)
            .filter(|chunks| !chunks.is_empty())
            .ok_or_else(|| CommandError::stale("该范围尚未拼接，请刷新长截图预览。"))?;
        let start = if after_sections == 0 {
            0
        } else {
            self.chunks[after_sections - 1].0
        };
        let (width, height) = self
            .axis
            .orient(self.cross, self.chunks[expected_sections - 1].0 - start);
        Ok(Tiles {
            axis: self.axis,
            width,
            height,
            chunks: chunks.iter().map(|(_, pixels)| pixels.clone()).collect(),
        })
    }
}

pub(super) struct Tiles {
    axis: Axis,
    width: u32,
    height: u32,
    chunks: Vec<Arc<RgbaImage>>,
}

impl Tiles {
    fn dimensions(&self, max_edge: u32) -> (u32, u32) {
        let source_edge = u64::from(self.width.max(self.height));
        let output_edge = u64::from(max_edge.min(MAX_EDGE)).min(source_edge);
        let scale = |length| {
            ((u64::from(length) * output_edge + source_edge / 2) / source_edge).max(1) as u32
        };
        (scale(self.width), scale(self.height))
    }

    fn rasterize(&self, max_edge: u32) -> RgbaImage {
        let (width, height) = self.dimensions(max_edge);
        let (cross, length) = self.axis.orient(width, height);
        let (source_cross, source_length) = self.axis.orient(self.width, self.height);
        let cross_samples = samples(source_cross, cross).collect::<Vec<_>>();
        let mut image = RgbaImage::new(width, height);
        let mut chunks = self.chunks.iter();
        let mut chunk = chunks.next().unwrap().as_ref();
        let mut start = 0;
        let mut end = self.axis.orient(chunk.width(), chunk.height()).1;

        for (line, line_samples) in samples(source_length, length).enumerate() {
            let rows = line_samples.map(|position| {
                while position >= end {
                    chunk = chunks.next().unwrap().as_ref();
                    start = end;
                    end += self.axis.orient(chunk.width(), chunk.height()).1;
                }
                (chunk, position - start)
            });
            for (column, positions) in cross_samples.iter().enumerate() {
                let pixels = rows.map(|(chunk, row)| {
                    positions.map(|position| {
                        let (source_left, source_top) = self.axis.orient(position, row);
                        *chunk.get_pixel(source_left, source_top)
                    })
                });
                let color = Rgba(std::array::from_fn(|channel| {
                    let sum: u16 = pixels
                        .iter()
                        .flatten()
                        .map(|rgba| u16::from(rgba[channel]))
                        .sum();
                    ((sum + 2) / 4) as u8
                }));
                let (left, top) = self.axis.orient(column as u32, line as u32);
                image.put_pixel(left, top, color);
            }
        }
        image
    }

    pub(super) fn encode(&self, max_edge: u32) -> Result<Vec<u8>, CommandError> {
        let image = self.rasterize(max_edge);
        let mut png = Vec::new();
        PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Sub)
            .write_image(
                image.as_raw(),
                image.width(),
                image.height(),
                ExtendedColorType::Rgba8,
            )
            .map_err(|_| CommandError::io("无法编码长截图预览。"))?;
        Ok(png)
    }
}

fn samples(source_length: u32, output_length: u32) -> impl Iterator<Item = [u32; 2]> {
    let denominator = u64::from(output_length) * 4;
    (0..output_length).map(move |position| {
        let base = u64::from(position) * 4;
        [1, 3].map(|delta| ((base + delta) * u64::from(source_length) / denominator) as u32)
    })
}

#[cfg(test)]
mod tests {
    use image::ImageFormat;

    use super::*;

    #[test]
    fn preview_limits_both_axes_without_upscaling() {
        for axis in [Axis::Vertical, Axis::Horizontal] {
            let (width, height) = axis.orient(319, 1200);
            let committed = Committed::new(axis, Arc::new(RgbaImage::new(width, height)));
            let tiles = committed.tiles(0, 1).unwrap();
            assert_eq!(tiles.dimensions(u32::MAX), axis.orient(136, 512));
            assert_eq!(tiles.dimensions(100), axis.orient(27, 100));
            assert_eq!(tiles.dimensions(1), (1, 1));

            let committed = Committed::new(axis, Arc::new(RgbaImage::new(4, 20)));
            assert_eq!(committed.tiles(0, 1).unwrap().dimensions(512), (4, 20));
        }
    }

    #[test]
    fn downscaled_png_samples_across_vertical_and_horizontal_seams() {
        let first = Rgba([100, 0, 0, 255]);
        let second = Rgba([0, 0, 200, 255]);
        let seam = Rgba([50, 0, 100, 255]);
        for axis in [Axis::Vertical, Axis::Horizontal] {
            let (width, height) = axis.orient(4, 8);
            let (first_width, first_height) = axis.orient(4, 3);
            let (second_width, second_height) = axis.orient(4, 5);
            let tiles = Tiles {
                axis,
                width,
                height,
                chunks: vec![
                    Arc::new(RgbaImage::from_pixel(first_width, first_height, first)),
                    Arc::new(RgbaImage::from_pixel(second_width, second_height, second)),
                ],
            };
            let png = tiles.encode(4).unwrap();
            let output = image::load_from_memory_with_format(&png, ImageFormat::Png)
                .unwrap()
                .to_rgba8();
            assert_eq!(output.dimensions(), axis.orient(2, 4));
            for (line, expected) in [first, seam, second, second].into_iter().enumerate() {
                for column in 0..2 {
                    let (left, top) = axis.orient(column, line as u32);
                    assert_eq!(*output.get_pixel(left, top), expected);
                }
            }
        }
    }
}
