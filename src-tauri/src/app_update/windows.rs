use std::{
    env, fs,
    path::{Path, PathBuf},
    ptr::null_mut,
};

use tauri::{
    AppHandle, WebviewWindow,
    utils::{config::BundleType, platform::bundle_type},
};
use windows_sys::{
    Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY, RegGetValueW},
        UI::{
            Shell::ShellExecuteW,
            WindowsAndMessaging::{
                IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO, MessageBoxW, SW_SHOWNORMAL,
            },
        },
    },
    w,
};

use crate::toolbox_error::CommandError;

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

fn read_install_value(subkey: &[u16], name: &[u16]) -> Option<String> {
    let mut buffer = vec![0_u16; 32_768];
    let mut bytes = size_of_val(buffer.as_slice()) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let value = String::from_utf16(&buffer[..bytes as usize / 2]).ok()?;
    Some(value.trim_end_matches('\0').to_owned())
}

fn registered_executable(location: &str, binary: &str) -> Option<PathBuf> {
    let location = Path::new(location.trim().trim_matches('"'));
    if !location.is_absolute() || !binary.eq_ignore_ascii_case("pc-timer.exe") {
        return None;
    }
    Some(location.join(binary))
}

pub(super) fn is_installed(app: &AppHandle) -> bool {
    if bundle_type() != Some(BundleType::Nsis) {
        return false;
    }
    let Some(product) = app.config().product_name.as_deref() else {
        return false;
    };
    let subkey = wide(&format!(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{product}"
    ));
    let expected = (|| {
        let directory = read_install_value(&subkey, &wide("InstallLocation"))?;
        let binary = read_install_value(&subkey, &wide("MainBinaryName"))?;
        fs::canonicalize(registered_executable(&directory, &binary)?).ok()
    })();
    expected
        .zip(env::current_exe().and_then(fs::canonicalize).ok())
        .is_some_and(|(installed, running)| installed == running)
}

pub(super) fn confirm_unsaved_images(window: &WebviewWindow) -> Result<bool, CommandError> {
    let handle = window
        .hwnd()
        .map_err(|_| CommandError::unavailable("无法确认未保存的截图。"))?;
    let choice = unsafe {
        MessageBoxW(
            handle.0,
            w!(
                "最近截图中还有图片未保存为文件。安装更新会退出工具箱并清空本次截图历史。\n\n要丢弃这些截图并继续安装吗？"
            ),
            w!("安装更新 · 泡泡桌面工具"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        )
    };
    if choice == 0 {
        return Err(CommandError::io("无法显示截图保存确认，未安装更新。"));
    }
    Ok(choice == IDYES)
}

pub(super) fn open_download_page(page: &str) -> Result<(), CommandError> {
    let page = wide(page);
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            w!("open"),
            page.as_ptr(),
            null_mut(),
            null_mut(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize <= 32 {
        return Err(CommandError::io("无法在浏览器中打开官方下载页。"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_record_can_point_to_a_custom_absolute_directory() {
        assert_eq!(
            registered_executable(r#""D:\我的工具\泡泡工具箱""#, "pc-timer.exe"),
            Some(PathBuf::from(r"D:\我的工具\泡泡工具箱\pc-timer.exe"))
        );
        assert!(registered_executable(r"pc-timer", "pc-timer.exe").is_none());
        assert!(registered_executable(r"D:\Apps", r"..\pc-timer.exe").is_none());
    }
}
