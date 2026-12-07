use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use reqwest::Url;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, WebviewWindow, async_runtime};
use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

use super::providers::{is_local_model_endpoint, model_endpoint};
use super::{ModelConfig, ProfileId};
use crate::toolbox_error::CommandError;

#[path = "vault.rs"]
mod vault;

const BAIDU_TARGET: &str = "com.pctimer.desktop/translation/baidu";
const GOOGLE_TARGET: &str = "com.pctimer.desktop/translation/google";
const MODEL_METADATA: &str = "translation-model.json";
const MAX_METADATA_BYTES: u64 = 16_384;
static STORE: Mutex<Option<ModelConfig>> = Mutex::new(None);
static TEMP_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Serialize)]
struct PlatformProfile {
    configured: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelProfile {
    configured: bool,
    has_secret: bool,
    base_url: String,
    model: String,
}

#[derive(Serialize)]
pub(crate) struct Profiles {
    baidu: PlatformProfile,
    google: PlatformProfile,
    llm: ModelProfile,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SecretRequest {
    profile_id: ProfileId,
    secret: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RemoveRequest {
    profile_id: ProfileId,
}

fn lock() -> Result<MutexGuard<'static, Option<ModelConfig>>, CommandError> {
    STORE
        .lock()
        .map_err(|_| CommandError::unavailable("翻译设置暂不可用。"))
}

fn validated(config: ModelConfig) -> Result<ModelConfig, CommandError> {
    let base_url = config.base_url.trim();
    let model = config.model.trim();
    if base_url.is_empty() || base_url.len() > 2048 || base_url.chars().any(char::is_control) {
        return Err(CommandError::invalid("请输入有效的大模型接口地址。"));
    }
    if model.is_empty() || model.len() > 256 || model.chars().any(char::is_control) {
        return Err(CommandError::invalid("请输入有效的大模型名称。"));
    }
    model_endpoint(base_url)?;
    Ok(ModelConfig {
        base_url: base_url.to_owned(),
        model: model.to_owned(),
    })
}

fn metadata_path(app: &AppHandle) -> Result<PathBuf, CommandError> {
    app.path()
        .app_config_dir()
        .map(|config| config.join(MODEL_METADATA))
        .map_err(|_| CommandError::io("找不到本机翻译设置目录。"))
}

fn read_model(path: &Path) -> Result<ModelConfig, CommandError> {
    let failed = || CommandError::io("无法读取本机翻译设置。");
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(ModelConfig::default()),
        Err(_) => return Err(failed()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_METADATA_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| failed())?;
    if bytes.len() as u64 > MAX_METADATA_BYTES {
        return Ok(ModelConfig::default());
    }
    Ok(serde_json::from_slice(&bytes)
        .ok()
        .and_then(|config| validated(config).ok())
        .unwrap_or_default())
}

fn active_model(
    app: &AppHandle,
    cache: &mut Option<ModelConfig>,
) -> Result<ModelConfig, CommandError> {
    if let Some(config) = cache {
        return Ok(config.clone());
    }
    let config = read_model(&metadata_path(app)?)?;
    *cache = Some(config.clone());
    Ok(config)
}

struct PendingModel(PathBuf);

impl Drop for PendingModel {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn save_model(path: &Path, config: &ModelConfig) -> Result<(), CommandError> {
    let failed = || CommandError::io("无法保存本机翻译设置。");
    let dir = path.parent().ok_or_else(failed)?;
    fs::create_dir_all(dir).map_err(|_| failed())?;
    let bytes = serde_json::to_vec(config).map_err(|_| failed())?;
    let (staged, mut file) = loop {
        let id = TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let pending = path.with_extension(format!("pending-{}-{id}", std::process::id()));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&pending)
        {
            Ok(file) => break (PendingModel(pending), file),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(failed()),
        }
    };
    let written = file.write_all(&bytes).and_then(|_| file.sync_all());
    drop(file);
    written.map_err(|_| failed())?;
    if unsafe {
        MoveFileExW(
            wide_path(&staged.0).as_ptr(),
            wide_path(path).as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(failed());
    }
    Ok(())
}

fn model_target(endpoint: &Url) -> String {
    let digest: String = Sha256::digest(endpoint.as_str().as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("com.pctimer.desktop/translation/llm/{digest}")
}

fn default_model_error() -> CommandError {
    CommandError::invalid("请先保存大模型的接口地址和模型名。")
}

fn credential_target(profile_id: ProfileId, model: &ModelConfig) -> Result<String, CommandError> {
    match profile_id {
        ProfileId::Baidu => Ok(BAIDU_TARGET.to_owned()),
        ProfileId::Google => Ok(GOOGLE_TARGET.to_owned()),
        ProfileId::Llm if model.base_url.is_empty() => Err(default_model_error()),
        ProfileId::Llm => model_endpoint(&model.base_url).map(|endpoint| model_target(&endpoint)),
    }
}

fn snapshot(
    config: ModelConfig,
    changed: Option<(ProfileId, bool)>,
) -> Result<Profiles, CommandError> {
    let configured = |id, target: &str| match changed {
        Some((profile, configured)) if profile == id => Ok(configured),
        _ => vault::configured(target),
    };
    let (can_translate, has_secret) = if config.base_url.is_empty() {
        (false, false)
    } else {
        let endpoint = model_endpoint(&config.base_url)?;
        let has_secret = configured(ProfileId::Llm, &model_target(&endpoint))?;
        (has_secret || is_local_model_endpoint(&endpoint), has_secret)
    };
    Ok(Profiles {
        baidu: PlatformProfile {
            configured: configured(ProfileId::Baidu, BAIDU_TARGET)?,
        },
        google: PlatformProfile {
            configured: configured(ProfileId::Google, GOOGLE_TARGET)?,
        },
        llm: ModelProfile {
            configured: can_translate,
            has_secret,
            base_url: config.base_url,
            model: config.model,
        },
    })
}

async fn with_store(
    window: WebviewWindow,
    operation: impl FnOnce(&AppHandle, &mut Option<ModelConfig>) -> Result<Profiles, CommandError>
    + Send
    + 'static,
) -> Result<Profiles, CommandError> {
    if window.label() != "main" {
        return Err(CommandError::denied("请在主窗口管理翻译设置。"));
    }
    let app = window.app_handle().clone();
    async_runtime::spawn_blocking(move || operation(&app, &mut *lock()?))
        .await
        .map_err(|_| CommandError::io("无法处理翻译设置。"))?
}

#[tauri::command]
pub(crate) async fn service_profiles_get(window: WebviewWindow) -> Result<Profiles, CommandError> {
    with_store(window, |app, cache| {
        snapshot(active_model(app, cache)?, None)
    })
    .await
}

#[tauri::command]
pub(crate) async fn service_profiles_set(
    window: WebviewWindow,
    request: ModelConfig,
) -> Result<Profiles, CommandError> {
    with_store(window, move |app, cache| {
        let config = validated(request)?;
        let updated = snapshot(config.clone(), None)?;
        save_model(&metadata_path(app)?, &config)?;
        *cache = Some(config);
        Ok(updated)
    })
    .await
}

#[tauri::command]
pub(crate) async fn service_secret_set(
    window: WebviewWindow,
    request: SecretRequest,
) -> Result<Profiles, CommandError> {
    with_store(window, move |app, cache| {
        let config = active_model(app, cache)?;
        let target = credential_target(request.profile_id, &config)?;
        let updated = snapshot(config, Some((request.profile_id, true)))?;
        vault::save(&target, &request.secret)?;
        Ok(updated)
    })
    .await
}

#[tauri::command]
pub(crate) async fn service_secret_remove(
    window: WebviewWindow,
    request: RemoveRequest,
) -> Result<Profiles, CommandError> {
    with_store(window, move |app, cache| {
        let config = active_model(app, cache)?;
        let target = credential_target(request.profile_id, &config)?;
        let updated = snapshot(config, Some((request.profile_id, false)))?;
        vault::remove(&target)?;
        Ok(updated)
    })
    .await
}

pub(super) fn resolve(
    app: &AppHandle,
    id: ProfileId,
) -> Result<(Option<ModelConfig>, Option<String>), CommandError> {
    let mut cache = lock()?;
    let (config, secret, missing) = match id {
        ProfileId::Baidu => (
            None,
            vault::load(BAIDU_TARGET)?,
            "请在设置中填写百度 Access Token。",
        ),
        ProfileId::Google => (
            None,
            vault::load(GOOGLE_TARGET)?,
            "请在设置中填写 Google Cloud API Key。",
        ),
        ProfileId::Llm => {
            let model = active_model(app, &mut cache)?;
            if model.base_url.is_empty() {
                return Err(default_model_error());
            }
            let endpoint = model_endpoint(&model.base_url)?;
            let secret = vault::load(&model_target(&endpoint))?;
            if is_local_model_endpoint(&endpoint) {
                return Ok((Some(model), secret));
            }
            (
                Some(model),
                secret,
                "请在设置中填写该大模型端点的 API Key。",
            )
        }
    };
    if secret.is_none() {
        return Err(CommandError::unavailable(missing));
    }
    Ok((config, secret))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(base_url: &str, model: &str) -> ModelConfig {
        ModelConfig {
            base_url: base_url.to_owned(),
            model: model.to_owned(),
        }
    }

    #[test]
    fn model_secret_is_bound_to_complete_endpoint() {
        let target =
            |base_url| credential_target(ProfileId::Llm, &config(base_url, "example")).unwrap();
        let original = target("https://models.example/v1");
        assert_eq!(
            original,
            target("https://MODELS.example/v1/chat/completions")
        );
        assert_ne!(original, target("https://models.example/alt/v1"));
        assert_ne!(original, target("https://models.other.example/v1"));
        assert_ne!(original, target("https://models.example:8443/v1"));
        assert_ne!(original, BAIDU_TARGET);
        assert_ne!(original, GOOGLE_TARGET);

        let private = target("http://192.168.1.20:4000/v1");
        assert_eq!(
            private,
            target("http://192.168.1.20:4000/v1/chat/completions")
        );
        assert_ne!(private, target("http://192.168.1.21:4000/v1"));
        assert_ne!(private, target("http://192.168.1.20:4001/v1"));
        assert_ne!(private, target("http://192.168.1.20:4000/v2"));
        assert_ne!(private, target("https://192.168.1.20:4000/v1"));
    }

    #[test]
    fn model_metadata_is_validated_and_does_not_include_credentials() {
        assert!(validated(config("http://models.example/v1", "example")).is_err());
        assert!(validated(config("https://models.example/v1", "\n")).is_err());
        let lan_model = validated(config(" http://192.168.1.20:4000/v1 ", "example")).unwrap();
        assert_eq!(lan_model.base_url, "http://192.168.1.20:4000/v1");
        let model = validated(config(" https://models.example/v1 ", " example ")).unwrap();
        assert_eq!(
            serde_json::to_value(model).unwrap(),
            serde_json::json!({
                "baseUrl": "https://models.example/v1",
                "model": "example"
            })
        );
    }
}
