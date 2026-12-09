use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;

use super::super::{encode_png, picture_import, release_image_owner, store_image, verify_png};
use super::{
    CollageAsset, CollageDraft, CollageSource, CommandError, ImageRef, LABEL, MAX_COLLAGE_ASSETS,
    WindowId,
};
use crate::image_tools::{release_image_owners, windows_io};

const DRAFT_VERSION: u32 = 1;
const MAX_MANIFEST_BYTES: usize = 512 * 1024;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AssetInfo {
    id: String,
    name: String,
    source: CollageSource,
    edge_color: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct StoredAsset {
    #[serde(flatten)]
    info: AssetInfo,
    size: (u32, u32),
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    version: u32,
    next_id: u64,
    draft: Option<CollageDraft>,
    pending_ids: Vec<String>,
    assets: Vec<StoredAsset>,
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            version: DRAFT_VERSION,
            next_id: 0,
            draft: None,
            pending_ids: Vec::new(),
            assets: Vec::new(),
        }
    }
}

fn numeric_id(id: &str) -> Option<u64> {
    let number = id.parse::<u64>().ok()?;
    (number > 0 && number.to_string() == id).then_some(number)
}

fn stored_id(filename: &str) -> Option<&str> {
    let id = filename.strip_prefix("asset-")?.strip_suffix(".png")?;
    numeric_id(id).map(|_| id)
}

impl Manifest {
    fn validate(&self) -> Result<(), CommandError> {
        if self.version > DRAFT_VERSION {
            return Err(CommandError::unavailable(
                "本机拼图草稿需要更新版本的工具箱。",
            ));
        }
        let ids: HashSet<_> = self.assets.iter().map(|asset| &asset.info.id).collect();
        let mut used = HashSet::new();
        let valid_ids = ids.len() == self.assets.len()
            && ids
                .iter()
                .all(|id| numeric_id(id).is_some_and(|number| number <= self.next_id))
            && self
                .draft
                .iter()
                .flat_map(|draft| &draft.asset_ids)
                .chain(&self.pending_ids)
                .all(|id| ids.contains(id) && used.insert(id));
        if self.version != DRAFT_VERSION
            || self.assets.len() > MAX_COLLAGE_ASSETS
            || self
                .draft
                .as_ref()
                .is_some_and(|draft| !draft.state.is_object())
            || !valid_ids
            || used.len() != ids.len()
        {
            return Err(CommandError::invalid("本机拼图草稿内容无效。"));
        }
        Ok(())
    }
}

struct DraftFolder {
    path: PathBuf,
    _lock: File,
}

impl DraftFolder {
    fn lock(path: PathBuf) -> Result<Self, CommandError> {
        let failed = || CommandError::io("无法访问本机拼图草稿目录。");
        fs::create_dir_all(&path).map_err(|_| failed())?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(path.join("draft.lock"))
            .map_err(|error| {
                if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) {
                    CommandError::busy("另一实例正在使用本机拼图草稿。")
                } else {
                    failed()
                }
            })?;
        Ok(Self { path, _lock: lock })
    }

    fn asset_path(&self, id: &str) -> PathBuf {
        debug_assert!(numeric_id(id).is_some());
        self.path.join(format!("asset-{id}.png"))
    }

    fn manifest_path(&self) -> PathBuf {
        self.path.join("draft.json")
    }

    fn read_manifest(&self) -> Result<Manifest, CommandError> {
        let failed = || CommandError::io("无法读取本机拼图草稿。");
        let file = match File::open(self.manifest_path()) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Manifest::default()),
            Err(_) => return Err(failed()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_MANIFEST_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| failed())?;
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(CommandError::limit("本机拼图草稿文件超过大小上限。"));
        }
        let manifest: Manifest = serde_json::from_slice(&bytes)
            .map_err(|_| CommandError::invalid("本机拼图草稿内容无效。"))?;
        manifest.validate()?;
        Ok(manifest)
    }

    fn write_manifest(
        &self,
        manifest: &Manifest,
        window: Option<WindowId>,
    ) -> Result<(), CommandError> {
        let bytes =
            serde_json::to_vec(manifest).map_err(|_| CommandError::io("无法编码拼图草稿。"))?;
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(CommandError::limit("拼图草稿数据超过大小上限。"));
        }
        windows_io::save_verified_file(&self.manifest_path(), &bytes, || check_window(window))
    }

    fn remove_obsolete(&self, keep: &HashSet<&str>) {
        let Ok(entries) = fs::read_dir(&self.path) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let id = name.to_str().and_then(stored_id);
            if id.is_some_and(|id| !keep.contains(id))
                && entry.file_type().is_ok_and(|kind| kind.is_file())
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    fn existing_ids(&self) -> Result<Vec<u64>, CommandError> {
        let failed = || CommandError::io("无法读取本机拼图素材目录。");
        let mut ids = Vec::new();
        for entry in fs::read_dir(&self.path).map_err(|_| failed())? {
            let entry = entry.map_err(|_| failed())?;
            let name = entry.file_name();
            let id = name.to_str().and_then(stored_id).and_then(numeric_id);
            if let Some(id) = id
                && entry.file_type().map_err(|_| failed())?.is_file()
            {
                ids.push(id);
            }
        }
        ids.sort_unstable();
        Ok(ids)
    }

    fn read_asset(
        &self,
        asset: &AssetInfo,
        size: Option<(u32, u32)>,
    ) -> Result<Option<RgbaImage>, CommandError> {
        match picture_import::decode_picture_if_present(&self.asset_path(&asset.id)) {
            Ok(image) => {
                Ok(image.filter(|image| size.is_none_or(|size| image.dimensions() == size)))
            }
            Err(error) if matches!(error.code, "INVALID_ARGUMENT" | "LIMIT_EXCEEDED") => Ok(None),
            Err(_) => Err(CommandError::io("暂时无法读取本机拼图素材，请重试。")),
        }
    }
}

fn check_window(window: Option<WindowId>) -> Result<(), CommandError> {
    if let Some(window) = window {
        window.handle()?;
    }
    Ok(())
}

pub(super) struct Session {
    folder: DraftFolder,
    next_id: u64,
    pub(super) draft: Option<CollageDraft>,
    pub(super) pending_ids: Vec<String>,
    pub(super) assets: Vec<CollageAsset>,
    pub(super) revision: u64,
    pub(super) recovery_warning: Option<String>,
}

impl Session {
    pub(super) fn load(app: &AppHandle) -> Result<Self, CommandError> {
        let path = app
            .path()
            .app_local_data_dir()
            .map_err(|_| CommandError::io("找不到本机拼图草稿目录。"))?
            .join("collage");
        let folder = DraftFolder::lock(path)?;
        let (mut manifest, rebuild) = match folder.read_manifest() {
            Ok(manifest) => (manifest, false),
            Err(error) if matches!(error.code, "INVALID_ARGUMENT" | "LIMIT_EXCEEDED") => {
                (Manifest::default(), true)
            }
            Err(error) => return Err(error),
        };
        let candidates: Vec<_> = if rebuild {
            let ids = folder.existing_ids()?;
            manifest.next_id = ids.last().copied().unwrap_or(0);
            ids.into_iter()
                .take(MAX_COLLAGE_ASSETS)
                .map(|id| {
                    (
                        AssetInfo {
                            id: id.to_string(),
                            name: format!("恢复的图片 {id}"),
                            source: CollageSource::File,
                            edge_color: None,
                        },
                        None,
                    )
                })
                .collect()
        } else {
            manifest
                .assets
                .into_iter()
                .map(|asset| (asset.info, Some(asset.size)))
                .collect()
        };
        let mut assets = Vec::with_capacity(candidates.len());
        let mut missing = HashSet::new();
        let owner = [LABEL.to_string()];
        for (mut info, size) in candidates {
            let pixels = match folder.read_asset(&info, size) {
                Ok(Some(pixels)) => pixels,
                Ok(None) => {
                    missing.insert(info.id);
                    continue;
                }
                Err(error) => {
                    release_image_owner(app, LABEL);
                    return Err(error);
                }
            };
            if rebuild {
                info.edge_color = edge_color(&pixels);
            }
            let image = match store_image(app, pixels, &owner) {
                Ok(image) => image,
                Err(error) => {
                    release_image_owner(app, LABEL);
                    return Err(error);
                }
            };
            assets.push(CollageAsset { image, info });
        }
        let recovery_warning = if rebuild {
            if !assets.is_empty() {
                manifest.draft = Some(CollageDraft {
                    asset_ids: assets.iter().map(|asset| asset.info.id.clone()).collect(),
                    state: serde_json::json!({}),
                });
            }
            Some(format!(
                "拼图草稿的布局记录已损坏，找回了 {} 张图片。",
                assets.len()
            ))
        } else if !missing.is_empty() {
            manifest.pending_ids.retain(|id| !missing.contains(id));
            if let Some(draft) = &mut manifest.draft {
                draft.asset_ids.retain(|id| !missing.contains(id));
            }
            Some(format!(
                "有 {} 张拼图素材无法恢复，其他素材和布局已保留。",
                missing.len()
            ))
        } else {
            None
        };
        let session = Self {
            folder,
            next_id: manifest.next_id,
            draft: manifest.draft,
            pending_ids: manifest.pending_ids,
            assets,
            revision: 0,
            recovery_warning,
        };
        if session.recovery_warning.is_some()
            && let Err(error) = session.persist(
                session.draft.as_ref(),
                &session.pending_ids,
                session.next_id,
                None,
                None,
            )
        {
            release_image_owner(app, LABEL);
            return Err(error);
        }
        session.remove_obsolete();
        Ok(session)
    }

    pub(super) fn image(&self, id: &str) -> Result<&ImageRef, CommandError> {
        self.assets
            .iter()
            .find(|asset| asset.info.id == id)
            .map(|asset| &asset.image)
            .ok_or_else(|| CommandError::stale("拼图素材已移除，请刷新工作台后重试。"))
    }

    pub(super) fn add(
        &mut self,
        app: &AppHandle,
        pixels: RgbaImage,
        source: CollageSource,
        name: String,
        window: Option<WindowId>,
    ) -> Result<(), CommandError> {
        if self.assets.len() >= MAX_COLLAGE_ASSETS {
            return Err(CommandError::limit(
                "拼图素材缓存已满，请保留草稿并重新打开工作台后再导入。",
            ));
        }
        let next_id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| CommandError::limit("拼图素材编号用尽。"))?;
        let id = next_id.to_string();
        let info = AssetInfo {
            id: id.clone(),
            name: name.chars().take(256).collect(),
            source,
            edge_color: edge_color(&pixels),
        };
        let png = encode_png(&pixels)?;
        verify_png(&png, pixels.dimensions())?;
        let asset = CollageAsset {
            image: store_image(app, pixels, &[LABEL.to_string()])?,
            info,
        };
        let mut pending = self.pending_ids.clone();
        pending.push(id.clone());
        let path = self.folder.asset_path(&id);
        let saved =
            windows_io::save_verified_file(&path, &png, || check_window(window)).and_then(|()| {
                self.persist(self.draft.as_ref(), &pending, next_id, Some(&asset), window)
            });
        if let Err(error) = saved {
            release_asset(app, &asset.image);
            let _ = fs::remove_file(path);
            return Err(error);
        }
        self.assets.push(asset);
        self.pending_ids = pending;
        self.next_id = next_id;
        Ok(())
    }

    pub(super) fn save_draft(
        &mut self,
        draft: CollageDraft,
        accepted_ids: Vec<String>,
        window: WindowId,
    ) -> Result<(), CommandError> {
        if !draft.state.is_object()
            || draft.asset_ids.len() > MAX_COLLAGE_ASSETS
            || accepted_ids.len() > MAX_COLLAGE_ASSETS
        {
            return Err(CommandError::invalid("拼图草稿格式无效。"));
        }
        let ids: HashSet<_> = draft.asset_ids.iter().collect();
        if ids.len() != draft.asset_ids.len() {
            return Err(CommandError::invalid("拼图草稿包含重复的素材。"));
        }
        for id in draft.asset_ids.iter().chain(&accepted_ids) {
            self.image(id)?;
        }
        let pending: Vec<_> = self
            .pending_ids
            .iter()
            .filter(|id| !ids.contains(id) && !accepted_ids.contains(id))
            .cloned()
            .collect();
        if self.draft.as_ref() == Some(&draft) && self.pending_ids == pending {
            return Ok(());
        }
        self.persist(Some(&draft), &pending, self.next_id, None, Some(window))?;
        self.draft = Some(draft);
        self.pending_ids = pending;
        self.revision += 1;
        Ok(())
    }

    pub(super) fn discard(
        &mut self,
        app: &AppHandle,
        keep_pending: bool,
        window: WindowId,
    ) -> Result<(), CommandError> {
        let pending = if keep_pending {
            self.pending_ids.as_slice()
        } else {
            &[]
        };
        self.persist(None, pending, self.next_id, None, Some(window))?;
        if !keep_pending {
            self.pending_ids.clear();
        }
        self.draft = None;
        self.revision += 1;
        self.assets.retain(|asset| {
            if self.pending_ids.contains(&asset.info.id) {
                return true;
            }
            release_asset(app, &asset.image);
            false
        });
        self.remove_obsolete();
        Ok(())
    }

    fn retained_ids<'a>(
        draft: Option<&'a CollageDraft>,
        pending: &'a [String],
    ) -> HashSet<&'a str> {
        draft
            .into_iter()
            .flat_map(|draft| &draft.asset_ids)
            .chain(pending)
            .map(String::as_str)
            .collect()
    }

    fn persist(
        &self,
        draft: Option<&CollageDraft>,
        pending: &[String],
        next_id: u64,
        additional: Option<&CollageAsset>,
        window: Option<WindowId>,
    ) -> Result<(), CommandError> {
        let retained = Self::retained_ids(draft, pending);
        let assets: Vec<_> = self
            .assets
            .iter()
            .chain(additional)
            .filter(|asset| retained.contains(asset.info.id.as_str()))
            .map(|asset| StoredAsset {
                info: asset.info.clone(),
                size: (asset.image.width_px, asset.image.height_px),
            })
            .collect();
        if assets.len() > MAX_COLLAGE_ASSETS {
            return Err(CommandError::limit("本机拼图草稿的素材数量已到上限。"));
        }
        let manifest = Manifest {
            version: DRAFT_VERSION,
            next_id,
            draft: draft.cloned(),
            pending_ids: pending.to_vec(),
            assets,
        };
        self.folder.write_manifest(&manifest, window)
    }

    pub(super) fn remove_obsolete(&self) {
        self.folder
            .remove_obsolete(&Self::retained_ids(self.draft.as_ref(), &self.pending_ids));
    }
}

fn release_asset(app: &AppHandle, image: &ImageRef) {
    release_image_owners(app, image, &[LABEL.to_string()]);
}

fn edge_color(image: &RgbaImage) -> Option<String> {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    let rows = [0, height - 1]
        .into_iter()
        .flat_map(|y| (0..width).map(move |x| (x, y)));
    let columns = [0, width - 1]
        .into_iter()
        .flat_map(|x| (0..height).map(move |y| (x, y)));
    rows.chain(columns)
        .map(|(x, y)| image.get_pixel(x, y).0)
        .find(|pixel| pixel[3] > 0)
        .map(|[red, green, blue, _]| format!("#{red:02x}{green:02x}{blue:02x}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            for file in ["asset-1.png", "asset-2.png", "draft.lock", "draft.json"] {
                let _ = fs::remove_file(self.0.join(file));
            }
            let _ = fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn reloads_the_manifest_and_png_after_releasing_the_workbench() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let scratch = Scratch(
            std::env::temp_dir().join(format!("pc-timer-collage-{}-{stamp}", std::process::id())),
        );
        let folder = DraftFolder::lock(scratch.0.clone()).unwrap();
        assert_eq!(
            DraftFolder::lock(scratch.0.clone()).err().unwrap().code,
            "BUSY"
        );
        let image = RgbaImage::from_pixel(2, 1, image::Rgba([1, 2, 3, 128]));
        windows_io::save_verified_file(
            &folder.asset_path("1"),
            &encode_png(&image).unwrap(),
            || Ok(()),
        )
        .unwrap();
        windows_io::save_verified_file(&folder.asset_path("2"), b"orphan", || Ok(())).unwrap();
        let manifest = Manifest {
            next_id: 2,
            draft: Some(CollageDraft {
                asset_ids: vec!["1".into()],
                state: serde_json::json!({ "layout": "free" }),
            }),
            assets: vec![StoredAsset {
                info: AssetInfo {
                    id: "1".into(),
                    name: "示例".into(),
                    source: CollageSource::Capture,
                    edge_color: edge_color(&image),
                },
                size: image.dimensions(),
            }],
            ..Manifest::default()
        };
        folder.write_manifest(&manifest, None).unwrap();
        drop(folder);

        let folder = DraftFolder::lock(scratch.0.clone()).unwrap();
        let restored = folder.read_manifest().unwrap();
        assert_eq!(restored.draft, manifest.draft);
        let entry = &restored.assets[0];
        assert_eq!(
            folder.read_asset(&entry.info, Some(entry.size)).unwrap(),
            Some(image)
        );
        assert_eq!(folder.read_asset(&entry.info, Some((1, 1))).unwrap(), None);

        let locked = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(folder.asset_path("1"))
            .unwrap();
        assert_eq!(
            folder
                .read_asset(&entry.info, Some(entry.size))
                .unwrap_err()
                .code,
            "IO_FAILED"
        );
        drop(locked);

        let orphan = AssetInfo {
            id: "2".into(),
            ..entry.info.clone()
        };
        assert_eq!(folder.read_asset(&orphan, None).unwrap(), None);
        folder.remove_obsolete(&HashSet::from(["1"]));
        assert!(folder.asset_path("1").is_file());
        assert!(!folder.asset_path("2").exists());
        assert_eq!(folder.read_asset(&orphan, None).unwrap(), None);
    }
}
