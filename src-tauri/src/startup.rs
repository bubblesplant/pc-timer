use std::{
    env,
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::null_mut,
};

use serde::{Deserialize, Serialize};
use tauri::{Manager, WebviewWindow};
use windows_sys::{
    Win32::{
        Foundation::{
            ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS,
            ERROR_UNSUPPORTED_TYPE, WIN32_ERROR,
        },
        System::Registry::{
            HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW,
            RegGetValueW, RegSetKeyValueW,
        },
    },
    core::{PCWSTR, w},
};

use crate::toolbox_error::CommandError;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const APPROVAL_KEY: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
const MAX_COMMAND_UNITS: usize = 260;
const QUOTE: u16 = b'"' as u16;

#[derive(Debug, PartialEq, Eq)]
enum Approval {
    Allowed,
    Disabled,
    Unrecognized,
}

enum RunValue {
    Missing,
    Command(Vec<u16>),
    Unrecognized,
}

#[derive(Serialize)]
pub(crate) struct StartupState {
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StartupRequest {
    enabled: bool,
}

fn registry_error(message: &str, status: WIN32_ERROR) -> CommandError {
    CommandError::io(format!("{message}（Windows 错误 {status}）。"))
}

fn run_command(path: &Path) -> Result<Vec<u16>, CommandError> {
    let mut command = vec![QUOTE];
    command.extend(path.as_os_str().encode_wide());
    if !path.is_absolute() || command[1..].iter().any(|unit| matches!(*unit, 0 | QUOTE)) {
        return Err(CommandError::unavailable("无法取得有效的应用程序路径。"));
    }
    command.push(QUOTE);
    if command.len() > MAX_COMMAND_UNITS {
        return Err(CommandError::limit(
            "应用路径过长，请移到较短的路径后再开启开机启动。",
        ));
    }
    command.push(0);
    Ok(command)
}

fn registered_path(command: &[u16]) -> Option<PathBuf> {
    let [QUOTE, path @ .., QUOTE, 0] = command else {
        return None;
    };
    if path.iter().any(|unit| matches!(*unit, 0 | QUOTE)) {
        return None;
    }
    let path = PathBuf::from(OsString::from_wide(path));
    path.is_absolute().then_some(path)
}

fn decode_approval(data: &[u8]) -> Approval {
    // Explorer stores a little-endian status followed by an eight-byte timestamp.
    match data {
        [2 | 6, 0, 0, 0, timestamp @ ..] if timestamp.len() == 8 => Approval::Allowed,
        [3 | 7, 0, 0, 0, timestamp @ ..] if timestamp.len() == 8 => Approval::Disabled,
        _ => Approval::Unrecognized,
    }
}

fn remove_value(key: PCWSTR, name: &[u16]) -> Result<(), WIN32_ERROR> {
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, name.as_ptr()) } {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
        status => Err(status),
    }
}

struct StartupEntry<'a> {
    name: &'a str,
    value_name: Vec<u16>,
    run_key: PCWSTR,
    approval_key: PCWSTR,
}

impl<'a> StartupEntry<'a> {
    fn new(name: &'a str, run_key: PCWSTR, approval_key: PCWSTR) -> Self {
        Self {
            name,
            value_name: name.encode_utf16().chain([0]).collect(),
            run_key,
            approval_key,
        }
    }

    fn from_window(window: &'a WebviewWindow) -> Result<Self, CommandError> {
        if window.label() != "main" {
            return Err(CommandError::denied("只有主窗口可以操作启动设置。"));
        }
        // Tauri's NSIS installer removes this named value on uninstall and preserves it on update.
        let name = &window.app_handle().package_info().name;
        Ok(Self::new(name, RUN_KEY, APPROVAL_KEY))
    }

    fn windows_settings(&self) -> CommandError {
        CommandError::denied(format!(
            "请在 Windows 设置 → 应用 → 启动中开启「{}」。",
            self.name
        ))
    }

    fn read_run(&self) -> Result<RunValue, CommandError> {
        let mut command = [0_u16; MAX_COMMAND_UNITS + 1];
        let mut bytes = size_of_val(&command) as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                self.run_key,
                self.value_name.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                command.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        match status {
            ERROR_SUCCESS if (bytes as usize).is_multiple_of(size_of::<u16>()) => Ok(
                RunValue::Command(command[..bytes as usize / size_of::<u16>()].to_vec()),
            ),
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(RunValue::Missing),
            ERROR_SUCCESS | ERROR_MORE_DATA | ERROR_UNSUPPORTED_TYPE => Ok(RunValue::Unrecognized),
            _ => Err(registry_error("无法读取开机启动设置", status)),
        }
    }

    fn executable(&self) -> Result<Option<PathBuf>, CommandError> {
        match self.read_run()? {
            RunValue::Command(command) => Ok(registered_path(&command)),
            RunValue::Missing | RunValue::Unrecognized => Ok(None),
        }
    }

    fn approval(&self) -> Result<Approval, CommandError> {
        let mut data = [0_u8; 12];
        let mut bytes = data.len() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                self.approval_key,
                self.value_name.as_ptr(),
                RRF_RT_REG_BINARY,
                null_mut(),
                data.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        match status {
            ERROR_SUCCESS => Ok(decode_approval(&data[..bytes as usize])),
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(Approval::Allowed),
            ERROR_MORE_DATA | ERROR_UNSUPPORTED_TYPE => Ok(Approval::Unrecognized),
            _ => Err(registry_error("无法读取 Windows 启动状态", status)),
        }
    }

    fn enabled(&self) -> Result<bool, CommandError> {
        if !self.executable()?.is_some_and(|path| path.is_file()) {
            return Ok(false);
        }
        match self.approval()? {
            Approval::Allowed => Ok(true),
            Approval::Disabled => Ok(false),
            Approval::Unrecognized => Err(self.windows_settings()),
        }
    }

    fn write_run(&self, command: &[u16]) -> Result<(), WIN32_ERROR> {
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                self.run_key,
                self.value_name.as_ptr(),
                REG_SZ,
                command.as_ptr().cast(),
                size_of_val(command) as u32,
            )
        };
        match status {
            ERROR_SUCCESS => Ok(()),
            _ => Err(status),
        }
    }

    fn enable(&self, path: &Path) -> Result<(), CommandError> {
        let command = run_command(path)?;
        match self.approval()? {
            Approval::Allowed => self
                .write_run(&command)
                .map_err(|status| registry_error("无法添加开机启动项", status)),
            Approval::Disabled => self.enable_disabled(&command),
            Approval::Unrecognized => Err(self.windows_settings()),
        }
    }

    fn enable_disabled(&self, command: &[u16]) -> Result<(), CommandError> {
        let previous = match self.read_run()? {
            RunValue::Missing => None,
            RunValue::Command(value) => Some(value),
            RunValue::Unrecognized => return Err(self.windows_settings()),
        };
        let changed = previous.as_deref() != Some(command);
        if changed {
            self.write_run(command)
                .map_err(|status| registry_error("无法添加开机启动项", status))?;
        }
        // Explorer allows a Run entry by default when it has no approval record.
        if remove_value(self.approval_key, &self.value_name).is_ok() {
            return Ok(());
        }
        // Leave a different Run value from a concurrent writer alone.
        if changed
            && let Ok(RunValue::Command(current)) = self.read_run()
            && current == command
        {
            let restored = match previous {
                Some(value) => self.write_run(&value),
                None => remove_value(self.run_key, &self.value_name),
            };
            if let Err(status) = restored {
                let error = registry_error("无法恢复原开机启动项", status);
                return Err(CommandError::io(format!(
                    "{}{}",
                    error.message,
                    self.windows_settings().message
                )));
            }
        }
        Err(self.windows_settings())
    }

    fn disable(&self) -> Result<(), CommandError> {
        remove_value(self.run_key, &self.value_name)
            .map_err(|status| registry_error("无法关闭开机启动", status))
    }
}

#[tauri::command]
pub(crate) async fn startup_get(window: WebviewWindow) -> Result<StartupState, CommandError> {
    let entry = StartupEntry::from_window(&window)?;
    Ok(StartupState {
        enabled: entry.enabled()?,
    })
}

#[tauri::command]
pub(crate) async fn startup_set(
    window: WebviewWindow,
    request: StartupRequest,
) -> Result<StartupState, CommandError> {
    let entry = StartupEntry::from_window(&window)?;
    if request.enabled {
        let path = env::current_exe()
            .map_err(|_| CommandError::unavailable("无法取得当前应用程序路径。"))?;
        entry.enable(&path)?;
    } else {
        entry.disable()?;
    }
    Ok(StartupState {
        enabled: entry.enabled()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        process,
        time::{SystemTime, UNIX_EPOCH},
    };
    use windows_sys::Win32::System::Registry::{REG_BINARY, RegDeleteTreeW};

    struct TestRegistry(Vec<u16>);

    impl Drop for TestRegistry {
        fn drop(&mut self) {
            let result = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, self.0.as_ptr()) };
            assert!(matches!(result, ERROR_SUCCESS | ERROR_FILE_NOT_FOUND));
        }
    }

    fn write_test_approval(entry: &StartupEntry<'_>, data: &[u8; 12]) {
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                entry.approval_key,
                entry.value_name.as_ptr(),
                REG_BINARY,
                data.as_ptr().cast(),
                data.len() as u32,
            )
        };
        assert_eq!(status, ERROR_SUCCESS);
    }

    #[test]
    fn quotes_a_unicode_path_with_spaces_and_round_trips_it() {
        let path = Path::new(r"C:\泡泡 桌面工具\pc-timer.exe");
        let command = run_command(path).unwrap();
        assert_eq!(
            String::from_utf16(&command).unwrap(),
            "\"C:\\泡泡 桌面工具\\pc-timer.exe\"\0"
        );
        assert_eq!(registered_path(&command).as_deref(), Some(path));
    }

    #[test]
    fn rejects_invalid_and_overlong_run_commands() {
        assert!(run_command(Path::new("pc-timer.exe")).is_err());
        assert!(run_command(Path::new("C:\\tool\"box.exe")).is_err());
        let base = r"C:\pc-timer.exe";
        let path = format!(
            r"C:\{}pc-timer.exe",
            "x".repeat(MAX_COMMAND_UNITS - base.len() - 2)
        );
        assert_eq!(
            run_command(Path::new(&path)).unwrap().len(),
            MAX_COMMAND_UNITS + 1
        );
        assert!(run_command(Path::new(&(path + "x"))).is_err());
        assert!(registered_path(&[QUOTE, QUOTE, 0]).is_none());
    }

    #[test]
    fn recognizes_explorer_approval_variants_and_leaves_unknown_values_alone() {
        let mut record = [0_u8; 12];
        for status in [2, 6] {
            record[0] = status;
            assert_eq!(decode_approval(&record), Approval::Allowed);
        }
        for status in [3, 7] {
            record[0] = status;
            assert_eq!(decode_approval(&record), Approval::Disabled);
        }
        assert_eq!(decode_approval(&record[..4]), Approval::Unrecognized);
        record[0] = 8;
        assert_eq!(decode_approval(&record), Approval::Unrecognized);
    }

    #[test]
    fn changing_startup_updates_only_the_named_entry_in_an_isolated_key() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = format!(r"Software\pc-timer-startup-test-{}-{stamp}", process::id());
        let _registry = TestRegistry(root.encode_utf16().chain([0]).collect());
        let run_key: Vec<_> = format!(r"{root}\Run").encode_utf16().chain([0]).collect();
        let approval_key: Vec<_> = format!(r"{root}\Approved")
            .encode_utf16()
            .chain([0])
            .collect();
        let entry = StartupEntry::new("测试工具", run_key.as_ptr(), approval_key.as_ptr());
        let other = StartupEntry::new("Other entry", run_key.as_ptr(), approval_key.as_ptr());
        let path = env::current_exe().unwrap();

        assert!(!entry.enabled().unwrap());
        entry.disable().unwrap();
        other.enable(&path).unwrap();
        entry.enable(&path).unwrap();
        assert_eq!(entry.executable().unwrap().as_deref(), Some(path.as_path()));
        assert!(entry.enabled().unwrap());

        let mut disabled = [0_u8; 12];
        disabled[0] = 3;
        disabled[11] = 1;
        write_test_approval(&entry, &disabled);
        write_test_approval(&other, &disabled);
        assert!(!entry.enabled().unwrap());
        assert_eq!(entry.approval().unwrap(), Approval::Disabled);

        entry.enable(&path).unwrap();
        assert!(entry.enabled().unwrap());
        assert_eq!(other.approval().unwrap(), Approval::Disabled);

        let missing_path = path.with_file_name(format!("pc-timer-missing-{stamp}.exe"));
        entry
            .write_run(&run_command(&missing_path).unwrap())
            .unwrap();
        assert!(!entry.enabled().unwrap());
        write_test_approval(&entry, &disabled);
        entry.enable(&path).unwrap();
        assert_eq!(entry.executable().unwrap().as_deref(), Some(path.as_path()));
        assert!(entry.enabled().unwrap());

        let mut unrecognized = disabled;
        unrecognized[0] = 8;
        write_test_approval(&entry, &unrecognized);
        assert!(
            entry
                .enable(&path.with_file_name("another-copy.exe"))
                .is_err()
        );
        assert_eq!(entry.executable().unwrap().as_deref(), Some(path.as_path()));
        assert_eq!(entry.approval().unwrap(), Approval::Unrecognized);

        entry.disable().unwrap();
        entry.disable().unwrap();
        assert!(entry.enable(&path).is_err());
        assert!(matches!(entry.read_run().unwrap(), RunValue::Missing));
        assert!(!entry.enabled().unwrap());
        assert!(other.executable().unwrap().is_some());
    }
}
