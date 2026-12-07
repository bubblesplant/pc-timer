mod annotate;
mod assets;
mod jobs;
mod ocr;
mod pins;
mod windows_io;

use std::io::Cursor;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder, RgbaImage};
use serde::{Deserialize, Serialize, Serializer};
use tauri::ipc::Response;
use tauri::{AppHandle, Manager, WebviewWindow, async_runtime};

use crate::{app_update, toolbox_error::CommandError};
use annotate::EditChange;
use assets::{Assets, ImageVersion, Operations};
use jobs::Jobs;
use pins::Pins;

pub(crate) use jobs::{__cmd__image_output, __cmd__job_cancel, __cmd__job_get};
pub(crate) use jobs::{
    __tauri_command_name_image_output, __tauri_command_name_job_cancel,
    __tauri_command_name_job_get,
};
pub(crate) use jobs::{JobSnapshot, start_translation_job};
pub(crate) use jobs::{image_output, job_cancel, job_get};
pub(crate) use ocr::__tauri_command_name_ocr_start;
pub(crate) use ocr::{__cmd__ocr_start, ocr_languages, ocr_start};
pub(crate) use pins::{__cmd__pin_close, __cmd__pin_create, __cmd__pin_get, __cmd__pin_menu};
pub(crate) use pins::{
    __tauri_command_name_pin_close, __tauri_command_name_pin_create, __tauri_command_name_pin_get,
    __tauri_command_name_pin_menu,
};
pub(crate) use pins::{pin_close, pin_create, pin_get, pin_menu};

pub(crate) const MAX_IMAGE_SIDE: u32 = 16_384;
pub(crate) const MAX_IMAGE_PIXELS: u64 = 20_000_000;
pub(crate) const MAX_PREVIEW_EDGE_PX: u32 = 4_096;
pub(crate) const MAX_TEXT_BYTES: usize = 256 * 1024;

#[derive(Default)]
pub(crate) struct ImageTools {
    images: Mutex<Assets>,
    jobs: Mutex<Jobs>,
    pins: Mutex<Pins>,
    rendering: AtomicUsize,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ImageRef {
    pub(crate) asset_id: String,
    pub(crate) revision: u64,
    pub(crate) width_px: u32,
    pub(crate) height_px: u32,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub(crate) struct ImageRect {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl ImageRect {
    pub(crate) fn check(&self, image: &RgbaImage) -> Result<(u32, u32, u32, u32), CommandError> {
        self.check_dimensions(image.width(), image.height())
    }

    fn check_dimensions(
        &self,
        width: u32,
        height: u32,
    ) -> Result<(u32, u32, u32, u32), CommandError> {
        let x = u32::try_from(self.x).ok();
        let y = u32::try_from(self.y).ok();
        match (x, y) {
            (Some(x), Some(y))
                if self.width > 0
                    && self.height > 0
                    && x.checked_add(self.width).is_some_and(|end| end <= width)
                    && y.checked_add(self.height).is_some_and(|end| end <= height) =>
            {
                Ok((x, y, self.width, self.height))
            }
            _ => Err(CommandError::invalid("区域超出图片范围或为空。")),
        }
    }
}

impl ImageTools {
    fn get(app: &AppHandle) -> Result<tauri::State<'_, Self>, CommandError> {
        app.try_state::<Self>()
            .ok_or_else(|| CommandError::unavailable("图片工具尚未初始化。"))
    }

    fn images(&self) -> Result<std::sync::MutexGuard<'_, Assets>, CommandError> {
        self.images
            .lock()
            .map_err(|_| CommandError::unavailable("图片素材暂不可用。"))
    }

    fn get_image(&self, reference: &ImageRef, owner: &str) -> Result<ImageVersion, CommandError> {
        self.images()?.read(reference, owner)
    }

    fn render_permit(&self) -> Result<RenderPermit<'_>, CommandError> {
        self.rendering
            .try_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active < 2).then(|| active + 1)
            })
            .map_err(|_| CommandError::busy("图片正在处理，请稍后再试。"))?;
        Ok(RenderPermit(&self.rendering))
    }
}

pub(crate) fn require_idle_for_update(app: &AppHandle) -> Result<(), CommandError> {
    let tools = ImageTools::get(app)?;
    if tools.jobs()?.is_working() {
        return Err(CommandError::busy(
            "请先完成图片处理或翻译任务，再安装更新。",
        ));
    }
    if !tools.pins()?.is_empty() {
        return Err(CommandError::busy("请先保存并关闭桌面贴图，再安装更新。"));
    }
    Ok(())
}

pub(crate) fn has_unsaved_images(app: &AppHandle) -> Result<bool, CommandError> {
    Ok(ImageTools::get(app)?.images()?.has_unsaved("main"))
}

struct RenderPermit<'a>(&'a AtomicUsize);

impl Drop for RenderPermit<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

pub(crate) fn store_image(
    app: &AppHandle,
    image: RgbaImage,
    owners: &[String],
) -> Result<ImageRef, CommandError> {
    ImageTools::get(app)?.images()?.store(image, owners)
}

pub(crate) fn grant_image(
    app: &AppHandle,
    reference: &ImageRef,
    from: &str,
    to: &str,
) -> Result<(), CommandError> {
    ImageTools::get(app)?.images()?.grant(reference, from, to)
}

pub(crate) fn grant_current_image(
    app: &AppHandle,
    reference: &ImageRef,
    from: &str,
    to: &str,
) -> Result<(), CommandError> {
    ImageTools::get(app)?
        .images()?
        .grant_current(reference, from, to)
}

pub(crate) fn release_image_owner(app: &AppHandle, owner: &str) {
    if let Ok(tools) = ImageTools::get(app) {
        if let Ok(mut images) = tools.images() {
            images.release_owner(owner);
        }
        jobs::release_owner(&tools, owner);
        pins::release_window(&tools, owner);
    }
}

pub(crate) fn release_image_owners(app: &AppHandle, reference: &ImageRef, owners: &[String]) {
    if let Ok(tools) = ImageTools::get(app)
        && let Ok(mut images) = tools.images()
    {
        for owner in owners {
            let _ = images.release(reference, owner);
        }
    }
}

fn require_workspace(label: &str) -> Result<(), CommandError> {
    if label == "main" || label.starts_with("capture-") {
        Ok(())
    } else {
        Err(CommandError::denied("当前窗口不能执行此图片操作。"))
    }
}

fn encode_png(image: &RgbaImage) -> Result<Vec<u8>, CommandError> {
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(
            image,
            image.width(),
            image.height(),
            ExtendedColorType::Rgba8,
        )
        .map_err(|_| CommandError::io("无法编码 PNG 图片。"))?;
    Ok(png)
}

fn verify_png(png: &[u8], expected: (u32, u32)) -> Result<(), CommandError> {
    let dimensions = image::ImageReader::with_format(Cursor::new(png), image::ImageFormat::Png)
        .into_dimensions()
        .map_err(|_| CommandError::io("无法验证生成的 PNG 图片。"))?;
    if dimensions != expected {
        return Err(CommandError::io("生成的 PNG 尺寸与成图不一致。"));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ImageReadRequest {
    image: ImageRef,
    variant: ImageVariant,
    max_edge_px: Option<u32>,
    omit_annotation: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum ImageVariant {
    #[serde(alias = "original")]
    Full,
    Preview,
    Thumbnail,
}

#[tauri::command]
pub(crate) async fn image_read(
    window: WebviewWindow,
    request: ImageReadRequest,
) -> Result<Response, CommandError> {
    if request.omit_annotation.is_some() {
        require_workspace(window.label())?;
        if !matches!(request.variant, ImageVariant::Preview) {
            return Err(CommandError::invalid("隐藏标注仅用于编辑预览。"));
        }
    }
    let app = window.app_handle().clone();
    let owner = window.label().to_string();
    let (default_edge, limit) = match request.variant {
        ImageVariant::Full => (MAX_IMAGE_SIDE, MAX_IMAGE_SIDE),
        ImageVariant::Preview => (1_600, MAX_PREVIEW_EDGE_PX),
        ImageVariant::Thumbnail => (320, 1_024),
    };
    let edge = request.max_edge_px.unwrap_or(default_edge).min(limit);
    if edge == 0 {
        return Err(CommandError::invalid("预览尺寸必须大于零。"));
    }
    async_runtime::spawn_blocking(move || {
        let tools = ImageTools::get(&app)?;
        let _permit = tools.render_permit()?;
        let version = tools.get_image(&request.image, &owner)?;
        let image = match request.omit_annotation {
            Some(index) => version.load_without(index)?,
            None => version.load()?,
        };
        let (width, height) = image.dimensions();
        let longest_edge = width.max(height);
        let png = if longest_edge > edge {
            let scaled_width =
                ((u64::from(width) * u64::from(edge)) / u64::from(longest_edge)) as u32;
            let scaled_height =
                ((u64::from(height) * u64::from(edge)) / u64::from(longest_edge)) as u32;
            let resized = image::imageops::resize(
                image.as_ref(),
                scaled_width.max(1),
                scaled_height.max(1),
                image::imageops::FilterType::Triangle,
            );
            encode_png(&resized)?
        } else {
            encode_png(&image)?
        };
        Ok(Response::new(png))
    })
    .await
    .map_err(|_| CommandError::io("图片预览未完成。"))?
}

#[derive(Deserialize)]
pub(crate) struct ImageEditRequest {
    image: ImageRef,
    change: EditChange,
}

#[tauri::command]
pub(crate) async fn image_edit(
    window: WebviewWindow,
    request: ImageEditRequest,
) -> Result<ImageRef, CommandError> {
    require_workspace(window.label())?;
    let owner = window.label().to_string();
    let app = window.app_handle().clone();
    async_runtime::spawn_blocking(move || {
        let _work = app_update::begin_work(&app)?;
        let tools = ImageTools::get(&app)?;
        let _permit = tools.render_permit()?;
        let plan = tools
            .images()?
            .plan_edit(&request.image, &owner, request.change)?;
        let rendered = plan.render()?;
        tools
            .images()?
            .apply_edit(&request.image, &owner, plan, rendered)
    })
    .await
    .map_err(|_| CommandError::io("图片编辑未完成。"))?
}

pub(crate) struct ImageAnnotations(Operations);

impl Serialize for ImageAnnotations {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(std::sync::Arc::as_ref))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImageAnnotationsRequest {
    image: ImageRef,
}

#[tauri::command]
pub(crate) fn image_annotations(
    window: WebviewWindow,
    request: ImageAnnotationsRequest,
) -> Result<ImageAnnotations, CommandError> {
    require_workspace(window.label())?;
    let image = ImageTools::get(window.app_handle())?.get_image(&request.image, window.label())?;
    Ok(ImageAnnotations(image.into_operations()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImageReleaseRequest {
    image: ImageRef,
}

#[derive(Serialize)]
pub(crate) struct ImageReleased {
    released: bool,
}

#[tauri::command]
pub(crate) fn image_release(
    window: WebviewWindow,
    request: ImageReleaseRequest,
) -> Result<ImageReleased, CommandError> {
    if window.label() != "main" {
        return Err(CommandError::denied("只有主窗口可以释放胶片素材。"));
    }
    let tools = ImageTools::get(window.app_handle())?;
    let released = tools.images()?.release(&request.image, window.label())?;
    Ok(ImageReleased { released })
}

#[derive(Deserialize)]
pub(crate) struct TextCopyRequest {
    text: String,
}

#[derive(Serialize)]
pub(crate) struct TextCopyResult {
    status: &'static str,
}

#[tauri::command]
pub(crate) async fn text_copy(
    window: WebviewWindow,
    request: TextCopyRequest,
) -> Result<TextCopyResult, CommandError> {
    let owner = window.label();
    if owner.starts_with("pin-") {
        pins::pin_snapshot(&window)?;
    } else {
        require_workspace(owner)?;
    }
    if request.text.is_empty() || request.text.contains('\0') {
        return Err(CommandError::invalid("请选择有效的文字再复制。"));
    }
    if request.text.len() > MAX_TEXT_BYTES {
        return Err(CommandError::limit("待复制文字超过长度上限。"));
    }
    let window_id = windows_io::owner_window(&window)?;
    async_runtime::spawn_blocking(move || {
        windows_io::copy_text(window_id, &request.text)?;
        Ok(TextCopyResult { status: "copied" })
    })
    .await
    .map_err(|_| CommandError::io("文字复制未完成。"))?
}
