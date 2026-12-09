use std::collections::HashSet;
use std::io::Cursor;
use std::sync::Arc;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::{FilterType, overlay, resize};
use image::{GenericImageView, ImageFormat, ImageReader, Rgba, RgbaImage};
use serde::Deserialize;

use super::super::{MAX_IMAGE_PIXELS, MAX_IMAGE_SIDE};
use super::{CommandError, MAX_COLLAGE_ASSETS};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Layer {
    pub(super) id: String,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

#[derive(Deserialize)]
pub(super) struct Canvas {
    width: u32,
    height: u32,
    pub(super) background: Option<String>,
    pub(super) layers: Vec<Layer>,
}

impl Canvas {
    pub(super) fn validate(&self) -> Result<Rgba<u8>, CommandError> {
        if self.width == 0 || self.height == 0 || self.layers.is_empty() {
            return Err(CommandError::invalid("请先向拼图画布添加图片。"));
        }
        if self.width > MAX_IMAGE_SIDE
            || self.height > MAX_IMAGE_SIDE
            || u64::from(self.width) * u64::from(self.height) > MAX_IMAGE_PIXELS
        {
            return Err(CommandError::limit(format!(
                "当前成品 {} × {} 像素，超过单边 16,384 像素或总计 2,000 万像素的上限。",
                self.width, self.height
            )));
        }
        if self.layers.len() > MAX_COLLAGE_ASSETS {
            return Err(CommandError::limit("拼图素材数量超过上限。"));
        }
        let mut seen = HashSet::new();
        if !self.layers.iter().all(|layer| {
            seen.insert(&layer.id)
                && layer.width > 0
                && layer.height > 0
                && layer
                    .x
                    .checked_add(layer.width)
                    .is_some_and(|x| x <= self.width)
                && layer
                    .y
                    .checked_add(layer.height)
                    .is_some_and(|y| y <= self.height)
        }) {
            return Err(CommandError::invalid("拼图包含重复素材或超出画布的图层。"));
        }
        match self.background.as_deref() {
            None => Ok(Rgba([0, 0, 0, 0])),
            Some(color) => parse_color(color),
        }
    }

    pub(super) fn compose(
        &self,
        background: Rgba<u8>,
        mut load: impl FnMut(&str) -> Result<Arc<RgbaImage>, CommandError>,
    ) -> Result<RgbaImage, CommandError> {
        let mut output = RgbaImage::from_pixel(self.width, self.height, background);
        for layer in &self.layers {
            let image = load(&layer.id)?;
            let (x, y) = (i64::from(layer.x), i64::from(layer.y));
            if image.dimensions() == (layer.width, layer.height) {
                overlay(&mut output, image.as_ref(), x, y);
            } else {
                // The image library resizes vertically first. Bound its temporary
                // width × height even if a malformed layer requests extreme scaling.
                let intermediate = u64::from(image.width()) * u64::from(layer.height);
                if intermediate > MAX_IMAGE_PIXELS + 2 * u64::from(MAX_IMAGE_SIDE) {
                    return Err(CommandError::limit("拼图图层缩放范围过大。"));
                }
                let scaled = resize_layer(&image, layer.width, layer.height);
                overlay(&mut output, &scaled, x, y);
            }
        }
        Ok(output)
    }
}

fn parse_color(color: &str) -> Result<Rgba<u8>, CommandError> {
    let invalid = || CommandError::invalid("画布背景色必须使用 #RRGGBB 格式。");
    let hex = color.strip_prefix('#').ok_or_else(invalid)?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(invalid());
    }
    let value = u32::from_str_radix(hex, 16).map_err(|_| invalid())?;
    Ok(Rgba([
        (value >> 16) as u8,
        (value >> 8) as u8,
        value as u8,
        255,
    ]))
}

struct Premultiplied<'a>(&'a RgbaImage);

impl GenericImageView for Premultiplied<'_> {
    type Pixel = Rgba<f32>;

    fn dimensions(&self) -> (u32, u32) {
        self.0.dimensions()
    }

    fn get_pixel(&self, x: u32, y: u32) -> Self::Pixel {
        let [red, green, blue, alpha] = self
            .0
            .get_pixel(x, y)
            .0
            .map(|channel| f32::from(channel) / 255.0);
        Rgba([red * alpha, green * alpha, blue * alpha, alpha])
    }
}

fn resize_layer(image: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    if image.pixels().all(|pixel| pixel[3] == 255) {
        return resize(image, width, height, FilterType::Triangle);
    }
    let scaled = resize(&Premultiplied(image), width, height, FilterType::Triangle);
    RgbaImage::from_fn(width, height, |x, y| {
        let [red, green, blue, alpha] = scaled.get_pixel(x, y).0;
        let byte = |channel: f32| (255.0 * channel).round() as u8;
        let opacity = byte(alpha);
        if opacity == 0 {
            Rgba([0, 0, 0, 0])
        } else {
            Rgba([
                byte(red / alpha),
                byte(green / alpha),
                byte(blue / alpha),
                opacity,
            ])
        }
    })
}

pub(super) fn encode_jpeg(image: &RgbaImage) -> Result<Vec<u8>, CommandError> {
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, 93)
        .encode_image(image)
        .map_err(|_| CommandError::io("无法编码 JPEG 图片。"))?;
    let dimensions = ImageReader::with_format(Cursor::new(&bytes), ImageFormat::Jpeg)
        .into_dimensions()
        .map_err(|_| CommandError::io("无法验证生成的 JPEG 图片。"))?;
    if dimensions != image.dimensions() {
        return Err(CommandError::io("生成的 JPEG 尺寸与拼图不一致。"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(id: &str, x: u32, y: u32, width: u32, height: u32) -> Layer {
        Layer {
            id: id.into(),
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn composes_the_horizontal_padded_layout_at_its_actual_pixel_size() {
        let canvas = Canvas {
            width: 208,
            height: 76,
            background: None,
            layers: vec![layer("1", 8, 8, 100, 60), layer("2", 120, 8, 80, 40)],
        };
        let red = Rgba([255, 0, 0, 255]);
        let blue = Rgba([0, 0, 255, 255]);
        let output = canvas
            .compose(canvas.validate().unwrap(), |id| {
                let image = if id == "1" {
                    RgbaImage::from_pixel(100, 60, red)
                } else {
                    RgbaImage::from_pixel(80, 40, blue)
                };
                Ok(Arc::new(image))
            })
            .unwrap();
        assert_eq!(output.dimensions(), (208, 76));
        assert_eq!(*output.get_pixel(0, 0), Rgba([0, 0, 0, 0]));
        assert_eq!(output.get_pixel(119, 8)[3], 0);
        assert_eq!(*output.get_pixel(107, 67), red);
        assert_eq!(*output.get_pixel(120, 8), blue);
        assert_eq!(*output.get_pixel(199, 47), blue);
    }

    #[test]
    fn draws_front_layers_last_and_preserves_transparency() {
        let mut canvas = Canvas {
            width: 6,
            height: 5,
            background: None,
            layers: vec![layer("back", 1, 1, 3, 3), layer("front", 2, 2, 3, 3)],
        };
        let red = Rgba([255, 0, 0, 255]);
        let blue = Rgba([0, 0, 255, 255]);
        let render = |canvas: &Canvas| {
            canvas
                .compose(canvas.validate().unwrap(), |id| {
                    let color = if id == "front" { blue } else { red };
                    Ok(Arc::new(RgbaImage::from_pixel(3, 3, color)))
                })
                .unwrap()
        };
        assert_eq!(*render(&canvas).get_pixel(2, 2), blue);
        assert_eq!(render(&canvas).get_pixel(5, 4)[3], 0);
        canvas.layers.reverse();
        assert_eq!(*render(&canvas).get_pixel(2, 2), red);
    }

    #[test]
    fn scales_transparent_pixels_without_pulling_in_invisible_channel_values() {
        let source = RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 0]).unwrap();
        let scaled = resize_layer(&source, 1, 1);
        let pixel = scaled.get_pixel(0, 0);
        assert_eq!(&pixel.0[..3], &[255, 0, 0]);
        assert!((120..=136).contains(&pixel[3]));
    }

    #[test]
    fn refuses_oversized_or_out_of_bounds_output_geometry() {
        let mut canvas = Canvas {
            width: 5_000,
            height: 5_000,
            background: Some("#ffffff".into()),
            layers: vec![layer("1", 0, 0, 1, 1)],
        };
        let error = canvas.validate().unwrap_err();
        assert_eq!(error.code, "LIMIT_EXCEEDED");
        assert!(error.message.contains("5000 × 5000"));
        canvas.width = 10;
        canvas.height = 10;
        canvas.layers[0].width = 11;
        assert_eq!(canvas.validate().unwrap_err().code, "INVALID_ARGUMENT");
    }
}
