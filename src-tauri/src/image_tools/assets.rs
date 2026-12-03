use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use image::RgbaImage;

use super::annotate::{self, EditChange, Operation};
use super::{CommandError, ImageRef, MAX_IMAGE_PIXELS, MAX_IMAGE_SIDE};

const MAX_IMAGE_BYTES: usize = 512 * 1024 * 1024;
const MAX_ASSETS: usize = 64;
const MAX_VERSIONS: usize = 1_024;
const MAX_OPERATIONS: usize = 96;
const MAX_HISTORY_BYTES: usize = 4 * 1024 * 1024;

pub(super) type Operations = Arc<[Arc<Operation>]>;

struct Version {
    operations: Operations,
    owners: HashSet<String>,
}

struct Asset {
    base: Arc<RgbaImage>,
    rendered: Option<Arc<RgbaImage>>,
    versions: BTreeMap<u64, Version>,
    current: u64,
    saved: Option<u64>,
    timeline: Vec<Operations>,
    cursor: usize,
    history_bytes: usize,
}

pub(super) struct EditPlan {
    base: Arc<RgbaImage>,
    timeline: Vec<Operations>,
    cursor: usize,
    history_bytes: usize,
}

impl EditPlan {
    pub(super) fn render(&self) -> Result<Arc<RgbaImage>, CommandError> {
        let operations = self
            .cursor
            .checked_sub(1)
            .map_or(&[][..], |index| self.timeline[index].as_ref());
        ImageVersion::render(&self.base, operations)
    }
}

pub(super) struct ImageVersion {
    base: Arc<RgbaImage>,
    rendered: Option<Arc<RgbaImage>>,
    operations: Operations,
}

impl ImageVersion {
    pub(super) fn into_operations(self) -> Operations {
        self.operations
    }

    fn render(
        base: &Arc<RgbaImage>,
        operations: &[Arc<Operation>],
    ) -> Result<Arc<RgbaImage>, CommandError> {
        if operations.is_empty() {
            Ok(Arc::clone(base))
        } else {
            annotate::render(base, operations).map(Arc::new)
        }
    }

    pub(super) fn load(self) -> Result<Arc<RgbaImage>, CommandError> {
        match self.rendered {
            Some(rendered) => Ok(rendered),
            None => Self::render(&self.base, &self.operations),
        }
    }

    pub(super) fn load_without(self, index: usize) -> Result<Arc<RgbaImage>, CommandError> {
        if index >= self.operations.len() {
            return Err(CommandError::invalid("要隐藏的标注不存在。"));
        }
        let mut operations = self.operations.to_vec();
        operations.remove(index);
        Self::render(&self.base, &operations)
    }
}

#[derive(Default)]
pub(super) struct Assets {
    next_id: u64,
    entries: HashMap<String, Asset>,
}

impl Asset {
    fn version(&self, reference: &ImageRef, owner: &str) -> Result<&Version, CommandError> {
        let version = self
            .versions
            .get(&reference.revision)
            .filter(|version| version.owners.contains(owner))
            .ok_or_else(|| CommandError::denied("当前窗口无权访问此图片版本。"))?;
        if self.base.dimensions() != (reference.width_px, reference.height_px) {
            return Err(CommandError::invalid("图片尺寸与引用不一致。"));
        }
        Ok(version)
    }

    fn byte_count(&self) -> usize {
        self.base.as_raw().len() + self.rendered_bytes()
    }

    fn rendered_bytes(&self) -> usize {
        self.rendered
            .as_ref()
            .map_or(0, |image| image.as_raw().len())
    }

    fn release_owner(&mut self, owner: &str) -> bool {
        self.versions.retain(|_, version| {
            version.owners.remove(owner);
            !version.owners.is_empty()
        });
        if !self.versions.contains_key(&self.current) {
            self.rendered = None;
            self.timeline = Vec::new();
            self.cursor = 0;
            self.history_bytes = 0;
        }
        !self.versions.is_empty()
    }
}

impl Assets {
    fn ensure_space(&self, incoming: usize, replacing: usize) -> Result<(), CommandError> {
        let current: usize = self.entries.values().map(Asset::byte_count).sum();
        if current.saturating_sub(replacing).saturating_add(incoming) > MAX_IMAGE_BYTES {
            return Err(CommandError::limit(
                "图片缓存已满，请先关闭不用的编辑窗口或贴图。",
            ));
        }
        Ok(())
    }

    pub(super) fn store(
        &mut self,
        image: RgbaImage,
        owners: &[String],
    ) -> Result<ImageRef, CommandError> {
        let (width_px, height_px) = image.dimensions();
        if width_px == 0
            || height_px == 0
            || owners.is_empty()
            || owners.iter().any(String::is_empty)
        {
            return Err(CommandError::invalid("无法登记空图片或无归属的图片。"));
        }
        if width_px > MAX_IMAGE_SIDE
            || height_px > MAX_IMAGE_SIDE
            || u64::from(width_px) * u64::from(height_px) > MAX_IMAGE_PIXELS
        {
            return Err(CommandError::limit("图片尺寸超过工具箱上限。"));
        }
        if self.entries.len() >= MAX_ASSETS {
            return Err(CommandError::limit("活动图片数量已达到上限。"));
        }
        self.ensure_space(image.as_raw().len(), 0)?;
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| CommandError::limit("图片编号用尽。"))?;
        let asset_id = self.next_id.to_string();
        self.entries.insert(
            asset_id.clone(),
            Asset {
                base: Arc::new(image),
                rendered: None,
                versions: BTreeMap::from([(
                    1,
                    Version {
                        operations: Arc::default(),
                        owners: owners.iter().cloned().collect(),
                    },
                )]),
                current: 1,
                saved: None,
                timeline: Vec::new(),
                cursor: 0,
                history_bytes: 0,
            },
        );
        Ok(ImageRef {
            asset_id,
            revision: 1,
            width_px,
            height_px,
        })
    }

    pub(super) fn read(
        &self,
        reference: &ImageRef,
        owner: &str,
    ) -> Result<ImageVersion, CommandError> {
        let asset = self
            .entries
            .get(&reference.asset_id)
            .ok_or_else(|| CommandError::denied("图片已释放或当前窗口没有访问权限。"))?;
        let version = asset.version(reference, owner)?;
        Ok(ImageVersion {
            base: Arc::clone(&asset.base),
            rendered: if reference.revision == asset.current {
                asset.rendered.clone()
            } else {
                None
            },
            operations: Arc::clone(&version.operations),
        })
    }

    pub(super) fn has_unsaved(&self, owner: &str) -> bool {
        self.entries.values().any(|asset| {
            asset.saved != Some(asset.current)
                && asset
                    .versions
                    .get(&asset.current)
                    .is_some_and(|version| version.owners.contains(owner))
        })
    }

    pub(super) fn mark_saved(&mut self, reference: &ImageRef) {
        if let Some(asset) = self.entries.get_mut(&reference.asset_id)
            && asset.current == reference.revision
        {
            asset.saved = Some(reference.revision);
        }
    }

    pub(super) fn grant(
        &mut self,
        reference: &ImageRef,
        from: &str,
        to: &str,
    ) -> Result<(), CommandError> {
        let asset = self
            .entries
            .get_mut(&reference.asset_id)
            .ok_or_else(|| CommandError::denied("图片已释放或当前窗口没有访问权限。"))?;
        asset.version(reference, from)?;
        if let Some(version) = asset.versions.get_mut(&reference.revision) {
            version.owners.insert(to.to_string());
        }
        Ok(())
    }

    pub(super) fn grant_current(
        &mut self,
        reference: &ImageRef,
        from: &str,
        to: &str,
    ) -> Result<(), CommandError> {
        let asset = self
            .entries
            .get(&reference.asset_id)
            .ok_or_else(|| CommandError::denied("图片已释放或当前窗口没有访问权限。"))?;
        asset.version(reference, from)?;
        if asset.current != reference.revision {
            return Err(CommandError::stale("只能转交图片的当前修订。"));
        }
        self.grant(reference, from, to)
    }

    pub(super) fn release_owner(&mut self, owner: &str) {
        self.entries.retain(|_, asset| asset.release_owner(owner));
    }

    pub(super) fn release(
        &mut self,
        reference: &ImageRef,
        owner: &str,
    ) -> Result<bool, CommandError> {
        let Some(asset) = self.entries.get_mut(&reference.asset_id) else {
            return Ok(false);
        };
        if !asset
            .versions
            .values()
            .any(|version| version.owners.contains(owner))
        {
            return Ok(false);
        }
        asset.version(reference, owner)?;
        if !asset.release_owner(owner) {
            self.entries.remove(&reference.asset_id);
        }
        Ok(true)
    }

    pub(super) fn plan_edit(
        &self,
        reference: &ImageRef,
        owner: &str,
        change: EditChange,
    ) -> Result<EditPlan, CommandError> {
        let asset = self
            .entries
            .get(&reference.asset_id)
            .ok_or_else(|| CommandError::denied("图片已释放或当前窗口没有访问权限。"))?;
        asset.version(reference, owner)?;
        if reference.revision != asset.current {
            return Err(CommandError::stale("不能编辑旧版本，请使用当前成图。"));
        }
        if asset.versions.len() >= MAX_VERSIONS {
            return Err(CommandError::limit("当前图片的编辑版本数量已到上限。"));
        }
        let mut timeline = asset.timeline.clone();
        let mut cursor = asset.cursor;
        let mut history_bytes = asset.history_bytes;
        let replaced = match &change {
            EditChange::Replace { index, .. } => Some(*index),
            _ => None,
        };
        match change {
            EditChange::Apply { operation } | EditChange::Replace { operation, .. } => {
                let mut operations = cursor
                    .checked_sub(1)
                    .map_or_else(Vec::new, |index| timeline[index].to_vec());
                if replaced.is_none() && operations.len() >= MAX_OPERATIONS {
                    return Err(CommandError::limit("当前图片的标注数量已到上限。"));
                }
                operation.validate(&asset.base)?;
                history_bytes = history_bytes.saturating_add(operation.storage_bytes());
                if history_bytes > MAX_HISTORY_BYTES {
                    return Err(CommandError::limit("图片的标注历史缓存已满。"));
                }
                let operation = Arc::new(operation);
                if let Some(index) = replaced {
                    let existing = operations
                        .get_mut(index)
                        .ok_or_else(|| CommandError::invalid("要修改的标注不存在。"))?;
                    *existing = operation;
                } else {
                    operations.push(operation);
                }
                timeline.truncate(cursor);
                timeline.push(Arc::from(operations));
                cursor += 1;
            }
            EditChange::Undo if cursor > 0 => cursor -= 1,
            EditChange::Redo if cursor < timeline.len() => cursor += 1,
            _ => return Err(CommandError::invalid("没有可撤销或重做的标注。")),
        }
        if cursor > 0 {
            self.ensure_space(asset.base.as_raw().len(), asset.rendered_bytes())?;
        }
        Ok(EditPlan {
            base: Arc::clone(&asset.base),
            timeline,
            cursor,
            history_bytes,
        })
    }

    pub(super) fn apply_edit(
        &mut self,
        reference: &ImageRef,
        owner: &str,
        plan: EditPlan,
        pixels: Arc<RgbaImage>,
    ) -> Result<ImageRef, CommandError> {
        let asset = self
            .entries
            .get(&reference.asset_id)
            .ok_or_else(|| CommandError::denied("图片已释放或当前窗口没有访问权限。"))?;
        asset.version(reference, owner)?;
        if reference.revision != asset.current {
            return Err(CommandError::stale("图片已被编辑，请刷新成图后再试。"));
        }
        let revision = asset
            .current
            .checked_add(1)
            .ok_or_else(|| CommandError::limit("图片版本编号用尽。"))?;
        let incoming = if plan.cursor == 0 {
            0
        } else {
            pixels.as_raw().len()
        };
        self.ensure_space(incoming, asset.rendered_bytes())?;
        let asset = self
            .entries
            .get_mut(&reference.asset_id)
            .ok_or_else(|| CommandError::stale("图片已释放。"))?;
        asset.versions.insert(
            revision,
            Version {
                operations: plan
                    .cursor
                    .checked_sub(1)
                    .map_or_else(Arc::default, |index| Arc::clone(&plan.timeline[index])),
                owners: HashSet::from([owner.to_string()]),
            },
        );
        asset.current = revision;
        asset.rendered = (plan.cursor > 0).then_some(pixels);
        asset.timeline = plan.timeline;
        asset.cursor = plan.cursor;
        asset.history_bytes = plan.history_bytes;
        Ok(ImageRef {
            revision,
            ..reference.clone()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn saving_a_screenshot_only_clears_the_warning_for_its_current_revision() {
        use super::super::ImageRect;

        let mut images = Assets::default();
        let owner = "main";
        let original = images
            .store(RgbaImage::new(2, 2), &[owner.to_string()])
            .unwrap();
        assert!(images.has_unsaved(owner));
        images.mark_saved(&original);
        assert!(!images.has_unsaved(owner));

        let plan = images
            .plan_edit(
                &original,
                owner,
                EditChange::Apply {
                    operation: Operation::Mosaic {
                        bounds: ImageRect {
                            x: 0,
                            y: 0,
                            width: 2,
                            height: 2,
                        },
                        block_size_px: 2,
                    },
                },
            )
            .unwrap();
        let rendered = plan.render().unwrap();
        let edited = images.apply_edit(&original, owner, plan, rendered).unwrap();
        images.mark_saved(&original);
        assert!(images.has_unsaved(owner));
        images.mark_saved(&edited);
        assert!(!images.has_unsaved(owner));
    }

    #[test]
    fn retained_version_is_owned_independently() {
        let mut images = Assets::default();
        let original = images
            .store(
                RgbaImage::from_pixel(3, 2, Rgba([1, 2, 3, 255])),
                &["capture-2".into()],
            )
            .unwrap();
        assert!(images.read(&original, "main").is_err());
        images.grant(&original, "capture-2", "pin-1").unwrap();
        images.release_owner("capture-2");
        assert!(images.read(&original, "capture-2").is_err());
        assert_eq!(
            images
                .read(&original, "pin-1")
                .unwrap()
                .load()
                .unwrap()
                .get_pixel(0, 0)
                .0,
            [1, 2, 3, 255]
        );
        images.release_owner("pin-1");
        assert!(images.entries.is_empty());
    }

    #[test]
    fn releasing_one_chain_preserves_other_images_pins_and_running_jobs() {
        use super::super::ImageRect;

        let mut images = Assets::default();
        let owner = "main";
        let owners = [owner.to_owned()];
        let mut base = RgbaImage::from_pixel(2, 2, Rgba([0, 0, 0, 255]));
        base.put_pixel(0, 0, Rgba([240, 120, 40, 255]));
        let original = images.store(base.clone(), &owners).unwrap();
        let other = images.store(base.clone(), &owners).unwrap();
        images.grant(&original, owner, "pin-1").unwrap();
        let plan = images
            .plan_edit(
                &original,
                owner,
                EditChange::Apply {
                    operation: Operation::Mosaic {
                        bounds: ImageRect {
                            x: 0,
                            y: 0,
                            width: 2,
                            height: 2,
                        },
                        block_size_px: 2,
                    },
                },
            )
            .unwrap();
        let rendered = plan.render().unwrap();
        let edited = images
            .apply_edit(&original, owner, plan, rendered.clone())
            .unwrap();
        let running_job = images.read(&edited, owner).unwrap();
        let wrong_size = ImageRef {
            width_px: 4,
            ..original.clone()
        };

        assert_eq!(
            images.release(&wrong_size, owner).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        assert!(!images.release(&original, "capture-1").unwrap());
        assert!(images.release(&original, owner).unwrap());
        assert!(!images.release(&original, owner).unwrap());
        assert!(images.read(&original, owner).is_err());
        assert!(images.read(&edited, owner).is_err());
        assert!(images.read(&other, owner).is_ok());
        assert_eq!(running_job.load().unwrap(), rendered);
        assert_eq!(
            *images.read(&original, "pin-1").unwrap().load().unwrap(),
            base
        );
        assert!(images.entries[&original.asset_id].timeline.is_empty());

        images.release_owner("pin-1");
        assert!(!images.release(&original, owner).unwrap());
        assert!(!images.entries.contains_key(&original.asset_id));
    }

    #[test]
    fn editing_keeps_one_pixel_cache_and_can_rebuild_immutable_old_versions() {
        use super::super::ImageRect;

        let mut images = Assets::default();
        let mut base = RgbaImage::from_pixel(3, 2, Rgba([0, 0, 0, 255]));
        base.put_pixel(0, 0, Rgba([252, 124, 40, 255]));
        let owner = "main";
        let original = images.store(base.clone(), &[owner.to_string()]).unwrap();
        let plan = images
            .plan_edit(
                &original,
                owner,
                EditChange::Apply {
                    operation: Operation::Mosaic {
                        bounds: ImageRect {
                            x: 0,
                            y: 0,
                            width: 2,
                            height: 2,
                        },
                        block_size_px: 2,
                    },
                },
            )
            .unwrap();
        let rendered = plan.render().unwrap();
        let edited = images
            .apply_edit(&original, owner, plan, Arc::clone(&rendered))
            .unwrap();
        images.grant(&edited, owner, "pin-1").unwrap();
        let plan = images.plan_edit(&edited, owner, EditChange::Undo).unwrap();
        let undo_pixels = plan.render().unwrap();
        let undone = images
            .apply_edit(&edited, owner, plan, undo_pixels)
            .unwrap();
        assert_eq!(
            images.entries[&original.asset_id].byte_count(),
            base.as_raw().len()
        );
        assert_eq!(
            &*images.read(&undone, owner).unwrap().load().unwrap(),
            &base
        );
        assert_eq!(
            images.read(&edited, "pin-1").unwrap().load().unwrap(),
            rendered
        );
        assert_eq!(
            images
                .grant_current(&edited, owner, "capture-1")
                .unwrap_err()
                .code,
            "STALE_REVISION"
        );
        assert!(images.plan_edit(&edited, owner, EditChange::Redo).is_err());
        let plan = images.plan_edit(&undone, owner, EditChange::Redo).unwrap();
        let pixels = plan.render().unwrap();
        assert_eq!(pixels, rendered);
        let redone = images.apply_edit(&undone, owner, plan, pixels).unwrap();
        assert_eq!(redone.revision, 4);
        assert_eq!(
            images.entries[&original.asset_id].byte_count(),
            base.as_raw().len() * 2
        );
    }
}
