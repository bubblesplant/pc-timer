pub(crate) mod profiles;
mod providers;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, WebviewWindow, async_runtime};

use crate::image_tools::{JobSnapshot, start_translation_job};
use crate::toolbox_error::CommandError;

const MAX_TRANSLATION_BYTES: usize = 6_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ProfileId {
    Baidu,
    Google,
    Llm,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ModelConfig {
    base_url: String,
    model: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TranslateRequest {
    profile_id: ProfileId,
    text: String,
    source_language: String,
    target_language: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TranslationResult {
    translated_text: String,
    detected_language: Option<String>,
}

fn require_main(window: &WebviewWindow) -> Result<&AppHandle, CommandError> {
    if window.label() != "main" {
        return Err(CommandError::denied("只能在工具箱主窗口使用翻译。"));
    }
    Ok(window.app_handle())
}

impl TranslateRequest {
    fn validate(&self) -> Result<(), CommandError> {
        if self.text.len() > MAX_TRANSLATION_BYTES {
            return Err(CommandError::limit("文字超过 6,000 字节，请分段翻译。"));
        }
        if self.text.trim().is_empty() || self.text.contains('\0') {
            return Err(CommandError::invalid("请输入有效的待译文字。"));
        }
        providers::validate_languages(self)
    }
}

#[tauri::command]
pub(crate) async fn translate_text(
    window: WebviewWindow,
    request: TranslateRequest,
) -> Result<JobSnapshot, CommandError> {
    let app = require_main(&window)?;
    request.validate()?;
    let worker_app = app.clone();
    start_translation_job(app, async move {
        let profile_id = request.profile_id;
        let (model, secret) =
            async_runtime::spawn_blocking(move || profiles::resolve(&worker_app, profile_id))
                .await
                .map_err(|_| CommandError::io("无法读取翻译服务配置。"))??;
        providers::translate(request, model, secret).await
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_input_before_resolving_service_credentials() {
        let mut request = TranslateRequest {
            profile_id: ProfileId::Baidu,
            text: "字".repeat(2000),
            source_language: "auto".to_string(),
            target_language: "en".to_string(),
        };
        assert!(request.validate().is_ok());
        request.text.push('字');
        assert_eq!(request.validate().unwrap_err().code, "LIMIT_EXCEEDED");
        request.text = "\n ".to_string();
        assert_eq!(request.validate().unwrap_err().code, "INVALID_ARGUMENT");
        request.text = "hello".to_string();
        request.target_language = "auto".to_string();
        assert_eq!(request.validate().unwrap_err().code, "INVALID_ARGUMENT");
    }

    #[test]
    fn translation_ipc_cannot_receive_an_image_or_an_override_url() {
        let request = serde_json::json!({
            "profileId": "llm",
            "text": "hello",
            "sourceLanguage": "auto",
            "targetLanguage": "zh-CN",
            "image": "not accepted",
            "baseUrl": "not accepted"
        });
        assert!(serde_json::from_value::<TranslateRequest>(request).is_err());
    }
}
