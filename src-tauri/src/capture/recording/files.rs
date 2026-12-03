use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Seek, SeekFrom, Write},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use windows_sys::{
    Win32::{
        Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
        UI::{
            Controls::Dialogs::{
                CommDlgExtendedError, GetSaveFileNameW, OFN_DONTADDTORECENT, OFN_ENABLESIZING,
                OFN_EXPLORER, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT,
                OFN_PATHMUSTEXIST, OPENFILENAMEW,
            },
            WindowsAndMessaging::IsWindow,
        },
    },
    core::w,
};

use crate::toolbox_error::CommandError;

use super::animated_gif;

pub(super) const MAX_CLIP_BYTES: u64 = 512 * 1024 * 1024;
static FILE_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ExportFormat {
    Mp4,
    Gif,
}

impl ExportFormat {
    pub(super) fn parse(format: &str) -> Result<Self, CommandError> {
        match format {
            "mp4" => Ok(Self::Mp4),
            "gif" => Ok(Self::Gif),
            "mp3" => Err(CommandError::new(
                "NO_AUDIO_TRACK",
                "此录屏未采集声音，不能导出 MP3。",
                false,
            )),
            _ => Err(CommandError::invalid("录屏支持保存为 MP4 或 GIF。")),
        }
    }

    fn validate_path(self, path: &Path) -> Result<(), CommandError> {
        let extension = match self {
            Self::Mp4 => "mp4",
            Self::Gif => "gif",
        };
        if path.is_absolute()
            && path
                .extension()
                .is_some_and(|suffix| suffix.eq_ignore_ascii_case(extension))
        {
            Ok(())
        } else {
            Err(CommandError::invalid(format!(
                "请选择以 .{extension} 结尾的保存文件。"
            )))
        }
    }
}

pub(super) struct Clip {
    directory: PathBuf,
    path: PathBuf,
}

impl Clip {
    pub(super) fn create(root: &Path) -> Result<Self, CommandError> {
        let failed = || CommandError::io("无法创建本地录屏缓存目录。");
        fs::create_dir_all(root).map_err(|_| failed())?;
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        for _ in 0..8 {
            let serial = FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let directory = root.join(format!(
                "pc-timer-recording-{}-{timestamp}-{serial}",
                std::process::id()
            ));
            match fs::create_dir(&directory) {
                Ok(()) => {
                    return Ok(Self {
                        path: directory.join("recording.mp4"),
                        directory,
                    });
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(_) => return Err(failed()),
            }
        }
        Err(failed())
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn len(&self) -> u64 {
        fs::metadata(&self.path).map_or(0, |file| file.len())
    }

    pub(super) fn verify(&self) -> Result<(), CommandError> {
        let failed = || CommandError::io("无法校验生成的 MP4 录屏。");
        let mut file = File::open(&self.path).map_err(|_| failed())?;
        let length = file.metadata().map_err(|_| failed())?.len();
        if length > MAX_CLIP_BYTES {
            return Err(CommandError::limit("录屏文件超过大小限制。"));
        }
        let mut offset = 0;
        let (mut media_type, mut media_data, mut movie) = (false, false, false);
        while offset < length {
            let mut header = [0_u8; 8];
            file.read_exact(&mut header).map_err(|_| failed())?;
            let short_size = u32::from_be_bytes(header[..4].try_into().unwrap());
            let (box_size, header_size) = match short_size {
                0 => (length - offset, 8),
                1 => {
                    let mut extended = [0_u8; 8];
                    file.read_exact(&mut extended).map_err(|_| failed())?;
                    (u64::from_be_bytes(extended), 16)
                }
                size => (u64::from(size), 8),
            };
            if box_size < header_size || box_size > length - offset {
                return Err(failed());
            }
            if box_size > header_size {
                match &header[4..] {
                    b"ftyp" => media_type = true,
                    b"mdat" => media_data = true,
                    b"moov" => movie = true,
                    _ => {}
                }
            }
            offset += box_size;
            file.seek(SeekFrom::Start(offset)).map_err(|_| failed())?;
        }
        if media_type && media_data && movie {
            Ok(())
        } else {
            Err(failed())
        }
    }

    pub(super) fn save(
        &self,
        destination: &Path,
        format: ExportFormat,
        check_active: impl Fn() -> Result<(), CommandError>,
    ) -> Result<(), CommandError> {
        let parent = destination
            .parent()
            .ok_or_else(|| CommandError::invalid("录屏保存位置无效。"))?;
        let failed = || CommandError::io("无法写入录屏，请检查目标文件和磁盘空间。");
        if fs::canonicalize(parent).map_err(|_| failed())?
            == fs::canonicalize(&self.directory).map_err(|_| failed())?
        {
            return Err(CommandError::invalid("请将录屏保存到缓存目录之外。"));
        }
        check_active()?;
        let (mut pending, mut file) = PendingFile::create(parent)?;
        match format {
            ExportFormat::Mp4 => self.copy_mp4(&mut file, &check_active)?,
            ExportFormat::Gif => {
                let mut output = std::io::BufWriter::new(&mut file);
                animated_gif::convert(&self.path, &mut output, &check_active)?;
                output.flush().map_err(|_| failed())?;
            }
        }
        file.sync_all().map_err(|_| failed())?;
        drop(file);
        let wide = |path: &Path| {
            path.as_os_str()
                .encode_wide()
                .chain([0])
                .collect::<Vec<_>>()
        };
        let staged = wide(&pending.path);
        let output = wide(destination);
        check_active()?;
        if unsafe {
            MoveFileExW(
                staged.as_ptr(),
                output.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            return Err(failed());
        }
        pending.committed = true;
        Ok(())
    }

    fn copy_mp4(
        &self,
        file: &mut File,
        check_active: impl Fn() -> Result<(), CommandError>,
    ) -> Result<(), CommandError> {
        let failed = || CommandError::io("无法复制 MP4，请检查目标文件和磁盘空间。");
        let mut source = File::open(&self.path).map_err(|_| failed())?;
        let expected = source.metadata().map_err(|_| failed())?.len();
        let mut buffer = vec![0_u8; 128 * 1024];
        let mut written = 0_u64;
        loop {
            check_active()?;
            let count = source.read(&mut buffer).map_err(|_| failed())?;
            if count == 0 {
                break;
            }
            file.write_all(&buffer[..count]).map_err(|_| failed())?;
            written += count as u64;
        }
        if written != expected || file.metadata().map_err(|_| failed())?.len() != expected {
            return Err(failed());
        }
        Ok(())
    }
}

impl Drop for Clip {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_dir(&self.directory);
    }
}

struct PendingFile {
    path: PathBuf,
    committed: bool,
}

impl PendingFile {
    fn create(parent: &Path) -> Result<(Self, File), CommandError> {
        let failed = || CommandError::io("无法在选定目录准备录屏文件。");
        for _ in 0..8 {
            let serial = FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".pc-timer-{}-{serial}.tmp", std::process::id()));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => {
                    return Ok((
                        Self {
                            path,
                            committed: false,
                        },
                        file,
                    ));
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(_) => return Err(failed()),
            }
        }
        Err(failed())
    }
}

impl Drop for PendingFile {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub(super) fn choose_path(
    owner: usize,
    format: ExportFormat,
) -> Result<Option<PathBuf>, CommandError> {
    let owner = owner as _;
    if unsafe { IsWindow(owner) } == 0 {
        return Err(CommandError::cancelled("录屏操作窗口已关闭。"));
    }
    let (suggested, filter, title, extension) = match format {
        ExportFormat::Mp4 => (
            "录屏.mp4",
            w!("MP4 视频\0*.mp4\0"),
            w!("保存 MP4 录屏"),
            w!("mp4"),
        ),
        ExportFormat::Gif => (
            "录屏.gif",
            w!("GIF 动图\0*.gif\0"),
            w!("保存 GIF 动图"),
            w!("gif"),
        ),
    };
    let mut filename = vec![0_u16; 32_768];
    for (slot, unit) in filename.iter_mut().zip(suggested.encode_utf16()) {
        *slot = unit;
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: filter,
        nFilterIndex: 1,
        lpstrFile: filename.as_mut_ptr(),
        nMaxFile: filename.len() as u32,
        lpstrTitle: title,
        lpstrDefExt: extension,
        Flags: OFN_OVERWRITEPROMPT
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_HIDEREADONLY
            | OFN_EXPLORER
            | OFN_ENABLESIZING
            | OFN_DONTADDTORECENT,
        ..OPENFILENAMEW::default()
    };
    if unsafe { GetSaveFileNameW(&mut dialog) } == 0 {
        return if unsafe { CommDlgExtendedError() } == 0 {
            Ok(None)
        } else {
            Err(CommandError::io("无法打开 Windows 录屏保存窗口。"))
        };
    }
    let end = filename.iter().position(|unit| *unit == 0).unwrap_or(0);
    let path = PathBuf::from(OsString::from_wide(&filename[..end]));
    format.validate_path(&path)?;
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn recording_export_validates_the_requested_format_and_extension() {
        let mp4 = ExportFormat::parse("mp4").unwrap();
        let gif = ExportFormat::parse("gif").unwrap();
        assert_eq!(
            ExportFormat::parse("mp3").unwrap_err().code,
            "NO_AUDIO_TRACK"
        );
        assert!(ExportFormat::parse("webm").is_err());
        assert!(mp4.validate_path(Path::new("C:\\video\\录屏.MP4")).is_ok());
        assert!(gif.validate_path(Path::new("C:\\video\\录屏.GIF")).is_ok());
        assert!(gif.validate_path(Path::new("C:\\video\\录屏.mp4")).is_err());
        assert!(gif.validate_path(Path::new("relative.gif")).is_err());
    }

    #[test]
    fn cancelling_a_copy_removes_its_staging_file_and_preserves_existing_output() {
        let destination = Clip::create(&std::env::temp_dir()).unwrap();
        let clip = Clip::create(&destination.directory).unwrap();
        fs::write(clip.path(), vec![42; 256 * 1024]).unwrap();
        fs::write(destination.path(), b"existing").unwrap();
        let checks = Cell::new(0);
        let result = clip.save(destination.path(), ExportFormat::Mp4, || {
            checks.set(checks.get() + 1);
            if checks.get() < 3 {
                Ok(())
            } else {
                Err(CommandError::cancelled("录屏已取消。"))
            }
        });
        assert_eq!(result.unwrap_err().code, "CANCELLED");
        assert_eq!(fs::read(destination.path()).unwrap(), b"existing");
        assert_eq!(fs::read_dir(&destination.directory).unwrap().count(), 2);

        let cache = clip.directory.clone();
        drop(clip);
        assert!(!cache.exists());
        assert_eq!(fs::read_dir(&destination.directory).unwrap().count(), 1);
    }
}
