use std::{
    ffi::OsString,
    io,
    os::windows::{ffi::OsStringExt, process::CommandExt},
    path::PathBuf,
    process::Command,
    ptr::null_mut,
};

use serde::Serialize;
use windows_sys::{
    Win32::{
        Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS},
        System::{
            Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
            SystemInformation::GetSystemDirectoryW,
            SystemServices::{TIME_ZONE_ID_DAYLIGHT, TIME_ZONE_ID_STANDARD},
            Threading::CREATE_NO_WINDOW,
            Time::{
                DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation,
                GetDynamicTimeZoneInformation, TIME_ZONE_ID_INVALID,
            },
        },
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::w,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SystemTimeZone {
    id: String,
    offset_minutes: i32,
}

#[derive(Serialize)]
pub(crate) struct TimeZoneChoice {
    id: String,
    label: String,
}

struct AvailableTimeZone {
    id: String,
    info: DYNAMIC_TIME_ZONE_INFORMATION,
}

fn wide_string(buffer: &[u16]) -> String {
    let end = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

fn current_time_zone() -> Result<(DYNAMIC_TIME_ZONE_INFORMATION, u32), String> {
    let mut info = DYNAMIC_TIME_ZONE_INFORMATION::default();
    let state = unsafe { GetDynamicTimeZoneInformation(&mut info) };
    if state == TIME_ZONE_ID_INVALID {
        return Err(format!(
            "无法读取 Windows 时区：{}",
            io::Error::last_os_error()
        ));
    }
    Ok((info, state))
}

fn available_time_zones() -> Result<Vec<AvailableTimeZone>, String> {
    let mut zones = Vec::new();
    for index in 0.. {
        let mut info = DYNAMIC_TIME_ZONE_INFORMATION::default();
        match unsafe { EnumDynamicTimeZoneInformation(index, &mut info) } {
            ERROR_SUCCESS => {
                let id = wide_string(&info.TimeZoneKeyName);
                if !id.is_empty() {
                    zones.push(AvailableTimeZone { id, info });
                }
            }
            ERROR_NO_MORE_ITEMS => break,
            error => {
                return Err(format!(
                    "无法读取 Windows 时区列表：{}",
                    io::Error::from_raw_os_error(error as i32)
                ));
            }
        }
    }
    Ok(zones)
}

fn time_zone_label(id: &str) -> String {
    let registry_path: Vec<u16> =
        format!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Time Zones\\{id}")
            .encode_utf16()
            .chain([0])
            .collect();
    let mut label = [0u16; 256];
    let mut bytes = size_of_val(&label) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            registry_path.as_ptr(),
            w!("Display"),
            RRF_RT_REG_SZ,
            null_mut(),
            label.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if result == ERROR_SUCCESS && label[0] != 0 {
        return wide_string(&label);
    }
    id.to_owned()
}

#[tauri::command]
pub(crate) fn get_system_time_zone() -> Result<SystemTimeZone, String> {
    let (info, state) = current_time_zone()?;
    let mut id = wide_string(&info.TimeZoneKeyName);
    if id.is_empty() {
        id = wide_string(&info.StandardName);
    }
    if id.is_empty() {
        id = "自定义时区".to_owned();
    }
    let extra_bias = match state {
        TIME_ZONE_ID_DAYLIGHT => info.DaylightBias,
        TIME_ZONE_ID_STANDARD => info.StandardBias,
        _ => 0,
    };
    Ok(SystemTimeZone {
        id,
        offset_minutes: -info.Bias - extra_bias,
    })
}

#[tauri::command]
pub(crate) fn list_system_time_zones() -> Result<Vec<TimeZoneChoice>, String> {
    let mut zones = available_time_zones()?;
    zones.sort_unstable_by(|left, right| {
        right
            .info
            .Bias
            .cmp(&left.info.Bias)
            .then_with(|| left.id.cmp(&right.id))
    });
    Ok(zones
        .into_iter()
        .map(|zone| TimeZoneChoice {
            label: time_zone_label(&zone.id),
            id: zone.id,
        })
        .collect())
}

fn supports_daylight_time(info: &DYNAMIC_TIME_ZONE_INFORMATION) -> bool {
    info.StandardDate.wMonth != 0 && info.DaylightDate.wMonth != 0
}

fn system_tzutil() -> Result<PathBuf, String> {
    let mut directory = [0u16; 260];
    let length = unsafe { GetSystemDirectoryW(directory.as_mut_ptr(), directory.len() as u32) };
    if length == 0 || length as usize >= directory.len() {
        return Err("无法找到 Windows 时区工具。请在系统设置中更改时区。".to_owned());
    }
    Ok(PathBuf::from(OsString::from_wide(&directory[..length as usize])).join("tzutil.exe"))
}

fn set_time_zone(id: &str) -> Result<(), String> {
    let zones = available_time_zones()?;
    let target = zones
        .iter()
        .find(|zone| zone.id == id)
        .ok_or_else(|| "这个时区不在 Windows 时区列表中。".to_owned())?;
    let (current, _) = current_time_zone()?;
    let current_id = wide_string(&current.TimeZoneKeyName);
    if current_id == target.id {
        return Ok(());
    }

    let mut setting = target.id.clone();
    if current.DynamicDaylightTimeDisabled
        && supports_daylight_time(&target.info)
        && zones
            .iter()
            .any(|zone| zone.id == current_id && supports_daylight_time(&zone.info))
    {
        setting.push_str("_dstoff");
    }

    let output = Command::new(system_tzutil()?)
        .args(["/s", &setting])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("无法启动 Windows 时区工具：{error}"))?;
    if !output.status.success() {
        return Err("Windows 未能更改时区。请在系统设置中检查自动时区和更改权限。".to_owned());
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn set_system_time_zone(id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || set_time_zone(&id))
        .await
        .map_err(|error| format!("更改 Windows 时区时发生错误：{error}"))?
}

#[tauri::command]
pub(crate) fn open_time_zone_settings() -> Result<(), String> {
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            w!("open"),
            w!("ms-settings:dateandtime"),
            null_mut(),
            null_mut(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize <= 32 {
        return Err(
            "无法打开 Windows 设置。请手动打开「设置 → 时间和语言 → 日期和时间」。".to_owned(),
        );
    }
    Ok(())
}
