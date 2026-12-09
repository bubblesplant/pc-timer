use std::collections::BTreeMap;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, EventTarget, Manager, WebviewWindow, async_runtime};

use crate::translation::TranslationResult;

use super::{
    CommandError, ImageRef, ImageTools, encode_png, require_workspace, verify_png, windows_io,
};

const EVENT: &str = "toolbox-job-changed";
const MAX_RUNNING: usize = 2;
const MAX_RETAINED: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum JobState {
    Queued,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum JobKind {
    Copy,
    Save,
    Ocr,
    Translation,
}

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub(super) enum JobResult {
    Output {
        action: ImageAction,
        format: &'static str,
    },
    Ocr(super::ocr::OcrResult),
    Translation(TranslationResult),
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct JobSnapshot {
    job_id: String,
    revision: u64,
    state: JobState,
    progress: Option<f64>,
    result: Option<JobResult>,
    error: Option<CommandError>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct JobChanged<'a> {
    job_id: &'a str,
    revision: u64,
}

impl JobSnapshot {
    fn change(&self) -> JobChanged<'_> {
        JobChanged {
            job_id: &self.job_id,
            revision: self.revision,
        }
    }
}

struct Entry {
    owner: Option<String>,
    kind: JobKind,
    working: bool,
    committing: bool,
    translation_worker: Option<async_runtime::JoinHandle<()>>,
    snapshot: JobSnapshot,
}

impl Entry {
    fn emit(&self, app: &AppHandle) {
        if let Some(owner) = &self.owner {
            let _ = app.emit_to(
                EventTarget::webview_window(owner),
                EVENT,
                self.snapshot.change(),
            );
        }
    }

    fn cancel(&mut self) {
        if self.working && !self.committing && self.snapshot.state != JobState::Cancelled {
            if let Some(worker) = self.translation_worker.take() {
                worker.abort();
                self.working = false;
            }
            self.snapshot.revision += 1;
            self.snapshot.state = JobState::Cancelled;
            self.snapshot.error = Some(CommandError::cancelled("操作已取消。"));
        }
    }
}

#[derive(Default)]
pub(super) struct Jobs {
    next_id: u64,
    entries: BTreeMap<u64, Entry>,
}

impl ImageTools {
    pub(super) fn jobs(&self) -> Result<std::sync::MutexGuard<'_, Jobs>, CommandError> {
        self.jobs
            .lock()
            .map_err(|_| CommandError::unavailable("图片任务暂不可用。"))
    }
}

impl Jobs {
    pub(super) fn is_working(&self) -> bool {
        self.entries.values().any(|entry| entry.working)
    }

    fn queue(&mut self, owner: String, kind: JobKind) -> Result<(u64, JobSnapshot), CommandError> {
        let active = self.entries.values().filter(|entry| entry.working);
        if kind == JobKind::Translation {
            if active.clone().any(|entry| entry.kind == kind) {
                return Err(CommandError::busy("已有翻译正在处理，请稍后重试。"));
            }
        } else if active
            .clone()
            .filter(|entry| entry.kind != JobKind::Translation)
            .count()
            >= MAX_RUNNING
            || (kind == JobKind::Save && active.clone().any(|entry| entry.kind == kind))
        {
            return Err(CommandError::busy("已有图片任务正在处理，请稍后重试。"));
        }
        while self.entries.len() >= MAX_RETAINED {
            let first_finished = self
                .entries
                .iter()
                .find_map(|(id, entry)| (!entry.working).then_some(*id));
            match first_finished {
                Some(id) => {
                    self.entries.remove(&id);
                }
                None => return Err(CommandError::limit("图片任务数量达到上限。")),
            }
        }
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| CommandError::limit("任务编号用尽。"))?;
        let snapshot = JobSnapshot {
            job_id: self.next_id.to_string(),
            revision: 1,
            state: JobState::Queued,
            progress: None,
            result: None,
            error: None,
        };
        self.entries.insert(
            self.next_id,
            Entry {
                owner: Some(owner),
                kind,
                working: true,
                committing: false,
                translation_worker: None,
                snapshot: snapshot.clone(),
            },
        );
        Ok((self.next_id, snapshot))
    }

    fn owned_entry(&mut self, job_id: &str, owner: &str) -> Result<&mut Entry, CommandError> {
        job_id
            .parse::<u64>()
            .ok()
            .and_then(|id| self.entries.get_mut(&id))
            .filter(|entry| entry.owner.as_deref() == Some(owner))
            .ok_or_else(|| CommandError::denied("此任务已释放或不属于当前窗口。"))
    }
}

pub(super) struct JobControl {
    app: AppHandle,
    id: u64,
}

impl JobControl {
    fn update<T>(
        &self,
        change: impl FnOnce(&mut Entry) -> Result<T, CommandError>,
    ) -> Result<T, CommandError> {
        let tools = ImageTools::get(&self.app)?;
        let mut jobs = tools.jobs()?;
        let entry = jobs
            .entries
            .get_mut(&self.id)
            .ok_or_else(|| CommandError::cancelled("任务已释放。"))?;
        let previous = entry.snapshot.revision;
        let result = change(entry);
        if previous != entry.snapshot.revision {
            entry.emit(&self.app);
        }
        if entry.owner.is_none() && !entry.working {
            jobs.entries.remove(&self.id);
        }
        result
    }

    fn ensure_active(entry: &Entry) -> Result<(), CommandError> {
        if entry.owner.is_none() || entry.snapshot.state == JobState::Cancelled || !entry.working {
            return Err(CommandError::cancelled("任务已取消或操作窗口已经关闭。"));
        }
        Ok(())
    }

    fn begin(&self) -> Result<(), CommandError> {
        self.update(|entry| {
            Self::ensure_active(entry)?;
            entry.snapshot.revision += 1;
            entry.snapshot.state = JobState::Running;
            Ok(())
        })
    }

    pub(super) fn check(&self) -> Result<(), CommandError> {
        self.update(|entry| Self::ensure_active(entry))
    }

    fn start_commit(&self) -> Result<(), CommandError> {
        self.update(|entry| {
            Self::ensure_active(entry)?;
            entry.committing = true;
            Ok(())
        })
    }

    fn finish(&self, result: Result<JobResult, CommandError>) {
        let _ = self.update(|entry| {
            entry.working = false;
            entry.translation_worker = None;
            if entry.snapshot.state != JobState::Cancelled {
                entry.snapshot.revision += 1;
                match result {
                    Ok(result) => {
                        entry.snapshot.state = JobState::Succeeded;
                        entry.snapshot.progress = Some(1.0);
                        entry.snapshot.result = Some(result);
                    }
                    Err(error) => {
                        entry.snapshot.state = if error.code == "CANCELLED" {
                            JobState::Cancelled
                        } else {
                            JobState::Failed
                        };
                        entry.snapshot.error = Some(error);
                    }
                }
            }
            Ok(())
        });
    }
}

pub(super) fn start_job(
    app: &AppHandle,
    owner: &str,
    kind: JobKind,
    run: impl FnOnce(&JobControl) -> Result<JobResult, CommandError> + Send + 'static,
) -> Result<JobSnapshot, CommandError> {
    let _work = crate::app_update::begin_work(app)?;
    let tools = ImageTools::get(app)?;
    let (id, snapshot) = {
        let mut jobs = tools.jobs()?;
        let queued = jobs.queue(owner.to_string(), kind)?;
        jobs.entries[&queued.0].emit(app);
        queued
    };
    let control = JobControl {
        app: app.clone(),
        id,
    };
    async_runtime::spawn_blocking(move || {
        let result = catch_unwind(AssertUnwindSafe(|| {
            control.begin()?;
            run(&control)
        }))
        .unwrap_or_else(|_| Err(CommandError::io("后台图片任务意外终止。")));
        control.finish(result);
    });
    Ok(snapshot)
}

pub(crate) fn start_translation_job(
    app: &AppHandle,
    run: impl Future<Output = Result<TranslationResult, CommandError>> + Send + 'static,
) -> Result<JobSnapshot, CommandError> {
    let _work = crate::app_update::begin_work(app)?;
    let tools = ImageTools::get(app)?;
    let mut jobs = tools.jobs()?;
    let (id, snapshot) = jobs.queue("main".to_string(), JobKind::Translation)?;
    let entry = jobs
        .entries
        .get_mut(&id)
        .expect("translation job just queued");
    entry.emit(app);
    let control = JobControl {
        app: app.clone(),
        id,
    };
    entry.translation_worker = Some(async_runtime::spawn(async move {
        let result = match control.begin() {
            Ok(()) => run.await.map(JobResult::Translation),
            Err(error) => Err(error),
        };
        control.finish(result);
    }));
    Ok(snapshot)
}

pub(super) fn release_owner(tools: &ImageTools, owner: &str) {
    if let Ok(mut jobs) = tools.jobs() {
        jobs.entries.retain(|_, entry| {
            if entry.owner.as_deref() != Some(owner) {
                return true;
            }
            entry.cancel();
            entry.owner = None;
            entry.working
        });
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum ImageAction {
    CopyImage,
    SaveImage,
}

#[derive(Deserialize)]
struct ImageOptions {
    format: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct ImageOutputRequest {
    image: ImageRef,
    action: ImageAction,
    options: Option<ImageOptions>,
}

#[tauri::command]
pub(crate) async fn image_output(
    window: WebviewWindow,
    request: ImageOutputRequest,
) -> Result<JobSnapshot, CommandError> {
    let owner = window.label();
    if owner.starts_with("pin-") {
        super::pins::authorize_image(&window, &request.image)?;
    } else {
        require_workspace(owner)?;
    }
    if request
        .options
        .and_then(|options| options.format)
        .is_some_and(|format| format != "png")
    {
        return Err(CommandError::invalid("首批图片输出仅支持 PNG。"));
    }
    start_image_output(&window, owner, request.image, request.action)
}

pub(super) fn start_image_output(
    window: &WebviewWindow,
    image_owner: &str,
    reference: ImageRef,
    action: ImageAction,
) -> Result<JobSnapshot, CommandError> {
    let app = window.app_handle();
    let image = ImageTools::get(app)?.get_image(&reference, image_owner)?;
    let worker_app = app.clone();
    let window_id = windows_io::owner_window(window)?;
    let kind = match action {
        ImageAction::CopyImage => JobKind::Copy,
        ImageAction::SaveImage => JobKind::Save,
    };
    start_job(app, window.label(), kind, move |control| {
        let path = match action {
            ImageAction::CopyImage => None,
            ImageAction::SaveImage => Some(windows_io::choose_png_path(window_id)?),
        };
        control.check()?;
        let tools = ImageTools::get(&worker_app)?;
        let _permit = tools.render_permit()?;
        let image = image.load()?;
        let png = encode_png(&image)?;
        verify_png(&png, image.dimensions())?;
        if let Some(path) = path {
            windows_io::save_png(&path, &png, || control.start_commit())?;
            tools.images()?.mark_saved(&reference);
        } else {
            windows_io::copy_image(window_id, &image, &png, || control.start_commit())?;
        }
        Ok(JobResult::Output {
            action,
            format: "png",
        })
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct JobRequest {
    job_id: String,
}

#[tauri::command]
pub(crate) fn job_get(
    window: WebviewWindow,
    request: JobRequest,
) -> Result<JobSnapshot, CommandError> {
    let tools = ImageTools::get(window.app_handle())?;
    let mut jobs = tools.jobs()?;
    Ok(jobs
        .owned_entry(&request.job_id, window.label())?
        .snapshot
        .clone())
}

#[tauri::command]
pub(crate) fn job_cancel(
    window: WebviewWindow,
    request: JobRequest,
) -> Result<JobSnapshot, CommandError> {
    let tools = ImageTools::get(window.app_handle())?;
    let mut jobs = tools.jobs()?;
    let entry = jobs.owned_entry(&request.job_id, window.label())?;
    let previous = entry.snapshot.revision;
    entry.cancel();
    if previous != entry.snapshot.revision {
        entry.emit(window.app_handle());
    }
    Ok(entry.snapshot.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_change_events_do_not_include_job_contents() {
        let mut jobs = Jobs::default();
        let (_, mut snapshot) = jobs.queue("main".into(), JobKind::Save).unwrap();
        snapshot.state = JobState::Succeeded;
        snapshot.result = Some(JobResult::Output {
            action: ImageAction::SaveImage,
            format: "png",
        });
        snapshot.progress = Some(1.0);
        snapshot.revision = 3;
        assert_eq!(
            serde_json::to_value(snapshot.change()).unwrap(),
            serde_json::json!({ "jobId": "1", "revision": 3 })
        );
    }

    #[test]
    fn tasks_are_bound_to_displaying_window_and_cancel_is_idempotent() {
        let mut jobs = Jobs::default();
        let (_, snapshot) = jobs.queue("capture-1".into(), JobKind::Copy).unwrap();
        assert!(jobs.owned_entry(&snapshot.job_id, "main").is_err());
        let entry = jobs.owned_entry(&snapshot.job_id, "capture-1").unwrap();
        entry.cancel();
        entry.cancel();
        assert_eq!(entry.snapshot.revision, 2);
        assert_eq!(entry.snapshot.state, JobState::Cancelled);
    }

    #[test]
    fn cancellation_does_not_revoke_a_file_or_clipboard_commit() {
        let mut jobs = Jobs::default();
        let (_, snapshot) = jobs.queue("main".into(), JobKind::Save).unwrap();
        let entry = jobs.owned_entry(&snapshot.job_id, "main").unwrap();
        entry.snapshot.state = JobState::Running;
        entry.committing = true;
        entry.cancel();
        assert_eq!(entry.snapshot.state, JobState::Running);
    }

    #[test]
    fn a_translation_job_does_not_use_a_picture_slot_or_allow_other_windows_to_read_it() {
        let mut jobs = Jobs::default();
        let (_, translation) = jobs.queue("main".into(), JobKind::Translation).unwrap();
        assert!(jobs.queue("main".into(), JobKind::Translation).is_err());
        assert!(jobs.queue("main".into(), JobKind::Ocr).is_ok());
        assert!(jobs.queue("main".into(), JobKind::Copy).is_ok());
        assert!(jobs.queue("main".into(), JobKind::Copy).is_err());
        assert!(jobs.owned_entry(&translation.job_id, "capture-1").is_err());
    }
}
