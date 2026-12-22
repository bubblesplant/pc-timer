use std::{
    fs,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    path::PathBuf,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tauri::{WebviewUrl, WebviewWindowBuilder};
use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;

use super::{hide_overlay, present_overlay};

struct TestProfile(PathBuf);

impl TestProfile {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "pc-timer-capture-overlay-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestProfile {
    fn drop(&mut self) {
        let result = (|| -> std::io::Result<()> {
            let parent = self.0.parent().unwrap().canonicalize()?;
            let path = self.0.canonicalize()?;
            if path.parent() != Some(parent.as_path()) || path.file_name() != self.0.file_name() {
                return Err(std::io::Error::other("测试目录已变更"));
            }
            for _ in 0..20 {
                match fs::remove_dir_all(&path) {
                    Ok(()) => return Ok(()),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                    Err(_) => thread::sleep(Duration::from_millis(100)),
                }
            }
            fs::remove_dir_all(&path)
        })();
        if let Err(error) = result {
            eprintln!("未能清理 WebView2 测试目录 {}：{error}", self.0.display());
        }
    }
}

#[test]
#[ignore = "需要交互式 Windows 桌面及 WebView2 Runtime"]
fn hides_and_reuses_a_capture_overlay_shown_without_focus() {
    let profile = TestProfile::new();
    let mut context = tauri::generate_context!();
    context.config_mut().app.windows.clear();
    let app = tauri::Builder::default()
        .any_thread()
        .build(context)
        .unwrap();
    let window = WebviewWindowBuilder::new(
        &app,
        "capture-overlay-test",
        WebviewUrl::External("about:blank".parse().unwrap()),
    )
    .inner_size(32.0, 32.0)
    .position(-30_000.0, -30_000.0)
    .decorations(false)
    .skip_taskbar(true)
    .always_on_top(true)
    .transparent(true)
    .visible(false)
    .focused(false)
    .data_directory(profile.0.clone())
    .build()
    .unwrap();

    let handle = window.hwnd().unwrap().0;
    let is_visible = || unsafe { IsWindowVisible(handle) != 0 };
    let result = catch_unwind(AssertUnwindSafe(|| {
        assert!(!is_visible());
        present_overlay(&window, false).unwrap();
        assert!(is_visible());
        hide_overlay(&window).unwrap();
        assert!(!is_visible());
        present_overlay(&window, false).unwrap();
        assert!(is_visible());
        hide_overlay(&window).unwrap();
        assert!(!is_visible());
    }));

    window.destroy().unwrap();
    assert_eq!(app.run_return(|_, _| {}), 0);
    if let Err(failure) = result {
        resume_unwind(failure);
    }
}
