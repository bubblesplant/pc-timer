use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, WebviewWindow};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

use super::jobs::{JobControl, JobKind, JobResult, JobSnapshot, start_job};
use super::{CommandError, ImageRect, ImageRef, ImageTools};

const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TSV_BYTES: u64 = 4 * 1024 * 1024;
const MAX_WORDS: usize = 20_000;
const OCR_TIMEOUT: Duration = Duration::from_secs(90);
const ENGINE_HASH: Option<&str> = option_env!("PC_TIMER_OCR_ENGINE_SHA256");
const ENGLISH_HASH: Option<&str> = option_env!("PC_TIMER_OCR_ENG_SHA256");
const CHINESE_HASH: Option<&str> = option_env!("PC_TIMER_OCR_CHI_SIM_SHA256");
static AVAILABLE_LANGUAGES: OnceLock<Vec<&'static str>> = OnceLock::new();

struct Resources {
    directory: PathBuf,
    binary: PathBuf,
}

impl Resources {
    fn find(app: &AppHandle) -> Option<Self> {
        let root = app.path().resource_dir().ok()?.canonicalize().ok()?;
        let directory = root.join("ocr").canonicalize().ok()?;
        if !directory.starts_with(&root) {
            return None;
        }
        let binary = verified_file(&directory, "tesseract.exe", ENGINE_HASH?)?;
        Some(Self { directory, binary })
    }

    fn has_english(&self) -> bool {
        ENGLISH_HASH
            .and_then(|hash| verified_file(&self.directory, "tessdata/eng.traineddata", hash))
            .is_some()
    }

    fn has_chinese(&self) -> bool {
        CHINESE_HASH
            .and_then(|hash| verified_file(&self.directory, "tessdata/chi_sim.traineddata", hash))
            .is_some()
    }

    fn supports(&self, language: &str) -> bool {
        match language {
            "eng" => self.has_english(),
            "chi_sim" => self.has_chinese(),
            "eng+chi_sim" => self.has_english() && self.has_chinese(),
            _ => false,
        }
    }
}

fn verified_file(directory: &Path, relative: &str, expected: &str) -> Option<PathBuf> {
    if expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let absolute = directory.join(relative).canonicalize().ok()?;
    if !absolute.starts_with(directory) {
        return None;
    }
    let mut file = File::open(&absolute).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_FILE_BYTES {
        return None;
    }
    let mut hasher = Sha256::new();
    let mut buffer = [0; 32_768];
    let mut length = 0_u64;
    loop {
        let n = file.read(&mut buffer).ok()?;
        if n == 0 {
            break;
        }
        length += n as u64;
        if length > MAX_FILE_BYTES {
            return None;
        }
        hasher.update(&buffer[..n]);
    }
    let actual: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    expected.eq_ignore_ascii_case(&actual).then_some(absolute)
}

pub(crate) fn ocr_languages(app: &AppHandle) -> Vec<&'static str> {
    AVAILABLE_LANGUAGES
        .get_or_init(|| {
            let Some(resources) = Resources::find(app) else {
                return Vec::new();
            };
            let english = resources.has_english();
            let chinese = resources.has_chinese();
            [
                (english, "eng"),
                (chinese, "chi_sim"),
                (english && chinese, "eng+chi_sim"),
            ]
            .into_iter()
            .filter_map(|(available, language)| available.then_some(language))
            .collect()
        })
        .clone()
}

#[derive(Deserialize)]
pub(crate) struct OcrRequest {
    image: ImageRef,
    region: Option<ImageRect>,
    language: String,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct OcrResult {
    blocks: Vec<Block>,
}

#[derive(Clone, Debug, Serialize)]
struct Block {
    id: String,
    text: String,
    words: Vec<Word>,
}

#[derive(Clone, Debug, Serialize)]
struct Word {
    id: String,
    text: String,
    rect: ImageRect,
}

#[tauri::command]
pub(crate) async fn ocr_start(
    window: WebviewWindow,
    request: OcrRequest,
) -> Result<JobSnapshot, CommandError> {
    let owner = window.label();
    if owner.starts_with("pin-") {
        super::pins::authorize_image(&window, &request.image)?;
    } else {
        super::require_workspace(owner)?;
    }
    if !matches!(request.language.as_str(), "eng" | "chi_sim" | "eng+chi_sim") {
        return Err(CommandError::invalid("不支持此离线识字语言。"));
    }
    let app = window.app_handle().clone();
    let region = request.region.unwrap_or(ImageRect {
        x: 0,
        y: 0,
        width: request.image.width_px,
        height: request.image.height_px,
    });
    let coordinates = region.check_dimensions(request.image.width_px, request.image.height_px)?;
    if !ocr_languages(&app).contains(&request.language.as_str()) {
        return Err(CommandError::unavailable(
            "本机安装包缺少经过验证的离线识字引擎或语言模型。",
        ));
    }
    let image_owner = owner.to_owned();
    start_job(window.app_handle(), owner, JobKind::Ocr, move |control| {
        let image = ImageTools::get(&app)?.get_image(&request.image, &image_owner)?;
        let resources = Resources::find(&app)
            .filter(|resources| resources.supports(&request.language))
            .ok_or_else(|| CommandError::unavailable("离线识字资源缺失或已改变。"))?;
        let image = {
            let tools = ImageTools::get(&app)?;
            let _permit = tools.render_permit()?;
            image.load()?
        };
        let output = run_engine(&resources, &image, coordinates, &request.language, control)?;
        control.check()?;
        parse_tsv(&output, region).map(JobResult::Ocr)
    })
}

fn wait_for_ocr(child: &mut Child, control: &JobControl) -> Result<(), CommandError> {
    let start = Instant::now();
    loop {
        control.check()?;
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err(CommandError::io("离线识字引擎未能处理此图片。")),
            Err(_) => return Err(CommandError::io("无法取得离线识字结果。")),
            Ok(None) if start.elapsed() >= OCR_TIMEOUT => {
                return Err(CommandError::busy("离线识字超时，请缩小选区再试。"));
            }
            Ok(None) => thread::sleep(Duration::from_millis(30)),
        }
    }
}

fn run_engine(
    resources: &Resources,
    image: &RgbaImage,
    region: (u32, u32, u32, u32),
    language: &str,
    control: &JobControl,
) -> Result<Vec<u8>, CommandError> {
    control.check()?;
    let mut child = Command::new(&resources.binary)
        .current_dir(&resources.directory)
        .env_clear()
        .args([
            "stdin",
            "stdout",
            "--tessdata-dir",
            "tessdata",
            "-l",
            language,
            "--oem",
            "1",
            "--psm",
            "11",
            "-c",
            "tessedit_create_tsv=1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|_| CommandError::unavailable("无法启动随安装包分发的离线识字引擎。"))?;
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(CommandError::io("无法建立离线识字的本机数据通道。"));
    };
    thread::scope(|scope| {
        let writer = scope.spawn(move || ppm_write(input, image, region));
        let reader = scope.spawn(move || {
            let mut tsv = Vec::new();
            output.take(MAX_TSV_BYTES + 1).read_to_end(&mut tsv)?;
            Ok::<_, std::io::Error>(tsv)
        });
        let result = wait_for_ocr(&mut child, control);
        if result.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let written = writer.join().ok().and_then(Result::ok);
        let data = reader.join().ok().and_then(Result::ok);
        result?;
        let data = data
            .filter(|_| written.is_some())
            .ok_or_else(|| CommandError::io("离线识字数据未完整传输。"))?;
        if data.len() as u64 > MAX_TSV_BYTES {
            return Err(CommandError::limit("识字结果过多，请缩小图片选区。"));
        }
        Ok(data)
    })
}

fn ppm_write(
    stream: impl Write,
    image: &RgbaImage,
    (left, top, width, height): (u32, u32, u32, u32),
) -> std::io::Result<()> {
    let mut stream = BufWriter::new(stream);
    write!(stream, "P6\n{width} {height}\n255\n")?;
    let mut row = Vec::with_capacity(width as usize * 3);
    for y in top..top + height {
        row.clear();
        for x in left..left + width {
            let pixel = image.get_pixel(x, y);
            let alpha = u16::from(pixel[3]);
            for channel in &pixel.0[..3] {
                row.push(((u16::from(*channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8);
            }
        }
        stream.write_all(&row)?;
    }
    stream.flush()
}

fn word_value(field: &str) -> Result<u32, CommandError> {
    field
        .parse()
        .map_err(|_| CommandError::io("离线识字返回的词框格式不正确。"))
}

fn chinese(character: char) -> bool {
    matches!(character, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
}

fn parse_tsv(result: &[u8], region: ImageRect) -> Result<OcrResult, CommandError> {
    let data =
        std::str::from_utf8(result).map_err(|_| CommandError::io("离线识字结果不是有效文字。"))?;
    let mut rows = data.trim_start_matches('\u{feff}').lines();
    if !rows.next().is_some_and(|head| head.trim_end_matches('\r') == "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext") {
        return Err(CommandError::io("离线识字未返回预期的词框格式。"));
    }
    let mut blocks = Vec::<Block>::new();
    let mut previous_block = None;
    let mut previous_line = None;
    let mut index = 0;
    for row in rows {
        if !row.starts_with("5\t") {
            continue;
        }
        let fields: Vec<_> = row.splitn(12, '\t').collect();
        let Some(text) = fields
            .get(11)
            .copied()
            .map(str::trim)
            .filter(|text| !text.is_empty())
        else {
            continue;
        };
        let block_key = (word_value(fields[1])?, word_value(fields[2])?);
        let line_key = (word_value(fields[3])?, word_value(fields[4])?);
        let left = word_value(fields[6])?;
        let top = word_value(fields[7])?;
        let width = word_value(fields[8])?.min(region.width.saturating_sub(left));
        let height = word_value(fields[9])?.min(region.height.saturating_sub(top));
        if width == 0 || height == 0 {
            continue;
        }
        if index >= MAX_WORDS {
            return Err(CommandError::limit("识字词框超过上限，请缩小选区再试。"));
        }
        index += 1;
        if previous_block != Some(block_key) {
            blocks.push(Block {
                id: format!("block-{}", blocks.len() + 1),
                text: String::new(),
                words: Vec::new(),
            });
            previous_block = Some(block_key);
            previous_line = None;
        }
        let block = blocks
            .last_mut()
            .ok_or_else(|| CommandError::io("离线识字分段无效。"))?;
        if !block.text.is_empty() {
            if previous_line != Some(line_key) {
                block.text.push('\n');
            } else if !(block.text.chars().last().is_some_and(chinese)
                && text.chars().next().is_some_and(chinese))
            {
                block.text.push(' ');
            }
        }
        previous_line = Some(line_key);
        block.text.push_str(text);
        block.words.push(Word {
            id: format!("word-{index}"),
            text: text.to_string(),
            rect: ImageRect {
                x: region.x + left as i32,
                y: region.y + top as i32,
                width,
                height,
            },
        });
    }
    Ok(OcrResult { blocks })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n";

    #[test]
    fn reads_words_with_original_image_coordinates() {
        let tsv = format!(
            "{HEADER}5\t1\t3\t1\t1\t1\t2\t4\t3\t5\t90\t你\r\n5\t1\t3\t1\t1\t2\t6\t4\t3\t5\t98\t好\n"
        );
        let blocks = parse_tsv(
            tsv.as_bytes(),
            ImageRect {
                x: 50,
                y: 60,
                width: 20,
                height: 15,
            },
        )
        .unwrap()
        .blocks;
        assert_eq!(blocks[0].text, "你好");
        assert_eq!(blocks[0].words[0].rect.x, 52);
        assert_eq!(blocks[0].words[0].rect.y, 64);
        assert_eq!(blocks[0].words[0].rect.width, 3);
    }

    #[test]
    fn recognizes_a_valid_empty_tsv_as_no_words() {
        let blocks = parse_tsv(
            HEADER.as_bytes(),
            ImageRect {
                x: 0,
                y: 0,
                width: 10,
                height: 10,
            },
        )
        .unwrap()
        .blocks;
        assert!(blocks.is_empty());
    }

    #[test]
    fn streams_only_requested_pixels_and_flattens_alpha() {
        let mut pixels = RgbaImage::from_pixel(4, 3, image::Rgba([0, 0, 0, 255]));
        pixels.put_pixel(2, 1, image::Rgba([20, 40, 60, 0]));
        pixels.put_pixel(3, 1, image::Rgba([10, 20, 30, 255]));
        let mut ppm = Vec::new();
        ppm_write(&mut ppm, &pixels, (2, 1, 2, 1)).unwrap();
        assert_eq!(ppm, b"P6\n2 1\n255\n\xff\xff\xff\x0a\x14\x1e");
    }
}
