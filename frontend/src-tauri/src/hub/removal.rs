use super::*;
use std::os::windows::fs::MetadataExt;

// A successful install may merely have verified an existing external file.
// Only publication of a new file creates a receipt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Receipt {
    path: PathBuf,
    created: u64,
    modified: u64,
    size: u64,
}

impl Receipt {
    fn read(path: &Path) -> Result<Self> {
        let meta = path.symlink_metadata()?;
        ensure!(
            meta.is_file()
                && meta.file_attributes() & winapi::um::winnt::FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "不是普通文件：{}",
            path.display()
        );
        Ok(Self {
            path: path.canonicalize()?,
            created: meta.creation_time(),
            modified: meta.last_write_time(),
            size: meta.len(),
        })
    }
    fn location(&self, root: &Path) -> PathBuf {
        let key = Sha256::digest(self.path.as_os_str().as_encoded_bytes());
        root.join(format!("{key:x}.json"))
    }
}

fn receipts() -> Result<PathBuf> {
    Ok(Library::path()?.with_extension("receipts"))
}

pub fn record(path: &Path) -> Result<()> {
    let receipt = Receipt::read(path)?;
    save_json(receipt.location(&receipts()?), &receipt).context("下载已完成，但未能记录文件归属")
}

fn owned(root: &Path, path: &Path) -> Result<Option<Receipt>> {
    if !path.try_exists()? || path.with_added_extension("aria2").try_exists()? {
        return Ok(None);
    }
    let current = Receipt::read(path)?;
    let file = current.location(root);
    if !file.try_exists()? {
        return Ok(None);
    }
    let saved: Receipt = serde_json::from_slice(&fs::read(file)?)?;
    Ok((current == saved).then_some(current))
}

pub(crate) fn same(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
        || (a
            .file_name()
            .zip(b.file_name())
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
            && matches!((a.canonicalize(),b.canonicalize()),(Ok(a),Ok(b)) if a==b))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Removal {
    pub model: PathBuf,
    files: Vec<Receipt>,
    pub retained: Option<PathBuf>,
}

impl Removal {
    pub fn keep_projector(&mut self) {
        if let Some(index) = self.files.iter().position(|file| {
            file.path.file_name().is_some_and(|name| {
                name.to_string_lossy()
                    .to_ascii_lowercase()
                    .contains("mmproj")
            })
        }) {
            self.retained = Some(self.files.remove(index).path);
        }
    }

    pub fn hide_only(&self) -> bool {
        self.files.is_empty()
    }

    pub fn description(&self) -> String {
        if self.hide_only() {
            return format!(
                "{}\n文件不是由本应用创建或无法确认归属，将仅移除应用中的模型记录，不删除文件。",
                self.model.display()
            );
        }
        let size = self.files.iter().map(|f| f.size).sum();
        let mut lines = vec![format!(
            "将永久删除 {} 个文件，共 {}，不经过回收站。",
            self.files.len(),
            size_label(size)
        )];
        for file in &self.files {
            lines.push(file.path.display().to_string());
        }
        if let Some(path) = &self.retained {
            lines.push(format!("保留共享或外部视觉组件：{}", path.display()));
        }
        lines.join("\n")
    }

    fn build(
        root: &Path,
        lib: &Library,
        path: &Path,
        vision: Option<PathBuf>,
        other_vision: &[PathBuf],
    ) -> Result<Self> {
        let mut result = Self {
            model: path.into(),
            files: vec![],
            retained: None,
        };
        let plan = lib.find(path);
        let weights = match plan {
            Some(p) => p
                .files
                .iter()
                .filter(|f| !f.vision())
                .map(|f| p.dir().join(&f.name))
                .collect(),
            None => vec![path.to_owned()],
        };
        let referenced = |file: &Path| {
            lib.pending
                .iter()
                .chain(lib.installed.iter().filter(|p| !same(&p.model(), path)))
                .any(|p| p.files.iter().any(|f| same(&p.dir().join(&f.name), file)))
                || lib.profiles.iter().any(|(p, profile)| {
                    !same(p, path) && profile.projector.as_deref().is_some_and(|v| same(v, file))
                })
                || other_vision.iter().any(|v| same(v, file))
        };
        for weight in weights {
            if crate::engine::Engine::Strata.accepts(path) && !same(&weight, path) {
                let mut shared = referenced(&weight);
                for entry in fs::read_dir(weight.parent().context("PLE 组件目录无效")?)? {
                    let other = entry?.path();
                    if crate::engine::Engine::Strata.accepts(&other) && !same(&other, path) {
                        shared = true;
                        break;
                    }
                }
                if shared {
                    continue;
                }
            }
            ensure!(
                !referenced(&weight),
                "该文件仍被其他模型或下载任务使用：{}",
                weight.display()
            );
            let Some(receipt) = owned(root, &weight)? else {
                result.files.clear();
                return Ok(result);
            };
            result.files.push(receipt);
        }
        if let Some(v) = vision
            && v.try_exists()?
        {
            if v.file_name()
                .is_some_and(|s| s.to_string_lossy().to_ascii_lowercase().contains("mmproj"))
                && !referenced(&v)
                && let Some(file) = owned(root, &v)?
            {
                if !result.files.contains(&file) {
                    result.files.push(file);
                }
            } else {
                result.retained = Some(v);
            }
        }
        Ok(result)
    }

    pub fn preview(
        lib: &Library,
        path: &Path,
        settings: &Settings,
        models: &[PathBuf],
        active: Option<&str>,
    ) -> Result<Self> {
        if let Some(active) = active {
            ensure!(
                !same(&path.canonicalize()?, &Path::new(active).canonicalize()?),
                "请先切换正在运行的模型"
            );
        }
        let component = |model: &Path| -> Result<Option<PathBuf>> {
            if crate::engine::Engine::Strata.accepts(model) {
                return Ok(None);
            }
            if lib.overrides_vision(model) {
                return Ok(lib.projector(model));
            }
            let mut s = settings.clone();
            s.model_path = model.display().to_string();
            Ok(s.vision_component()?.map(|(p, _)| p))
        };
        let mut others = vec![];
        for model in models.iter().chain(&lib.hidden) {
            if !same(model, path)
                && let Some(mm) = component(model)?
            {
                others.push(mm);
            }
        }

        Self::build(&receipts()?, lib, path, component(path)?, &others)
    }

    pub fn apply(&self, lib: &mut Library) -> Result<()> {
        self.apply_in(&receipts()?, lib)
    }

    fn apply_in(&self, root: &Path, lib: &mut Library) -> Result<()> {
        if self.hide_only() {
            if !lib.hidden(&self.model) {
                lib.hidden.push(self.model.clone());
            }
            lib.installed.retain(|p| !same(&p.model(), &self.model));
            lib.profiles.retain(|p, _| !same(p, &self.model));
            return Ok(());
        }
        for file in &self.files {
            ensure!(
                owned(root, &file.path)?.as_ref() == Some(file),
                "文件已变化，取消删除：{}",
                file.path.display()
            );
        }
        let plans: Vec<_> = lib
            .installed
            .iter()
            .map(Plan::model)
            .filter(|p| same(p, &self.model))
            .collect();
        let profiles: Vec<_> = lib
            .profiles
            .keys()
            .filter(|p| same(p, &self.model))
            .cloned()
            .collect();
        // Keep the entry shard visible if another file cannot be removed.
        for file in self.files.iter().rev() {
            fs::remove_file(&file.path)
                .with_context(|| format!("删除未完成：{}", file.path.display()))?;
        }
        lib.installed.retain(|p| !plans.contains(&p.model()));
        lib.profiles.retain(|p, _| !profiles.contains(p));
        for file in &self.files {
            fs::remove_file(file.location(root)).context("文件已删除，但下载记录清理失败")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn downloaded(root: &Path, path: &Path) -> Result<()> {
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, b"GGUF")?;
        let file = Receipt::read(path)?;
        save_json(file.location(root), &file)
    }

    #[test]
    fn external_or_replaced_weights_are_never_deleted() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let model = root.join("local.gguf");
        let mm = root.join("mmproj.gguf");
        fs::write(&model, b"GGUF")?;
        downloaded(root, &mm)?;
        let mut lib = Library::default();
        lib.profiles.insert(model.clone(), Profile::default());
        let hide = Removal::build(root, &lib, &model, Some(mm.clone()), &[])?;
        assert!(hide.hide_only());
        hide.apply_in(root, &mut lib)?;
        assert!(lib.hidden(&model) && lib.profiles.is_empty() && model.exists() && mm.exists());
        lib.hidden.clear();
        downloaded(root, &model)?;
        let preview = Removal::build(root, &lib, &model, Some(mm.clone()), &[])?;
        fs::write(&model, b"GGUF replacement")?;
        assert!(preview.apply_in(root, &mut lib).is_err());
        assert!(model.exists() && mm.exists());
        assert!(Removal::build(root, &lib, &model, None, &[])?.hide_only());
        Ok(())
    }

    #[test]
    fn shared_ple_is_not_removed_with_the_first_strata_tier() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let plan = |tier: &str| Plan {
            provider: Provider::ModelScope,
            id: crate::engine::STRATA_REPO.into(),
            revision: "a".repeat(40),
            root: root.into(),
            files: [
                format!("Qwen4-35B-A3B-{tier}.strata"),
                crate::engine::PLE_Q4.into(),
            ]
            .into_iter()
            .map(|name| File {
                name,
                size: 4,
                hash: "a".repeat(64),
            })
            .collect(),
        };
        let first = plan("Compact");
        let second = plan("Balanced");
        let ple = first.dir().join(crate::engine::PLE_Q4);
        for path in [&first.model(), &second.model(), &ple] {
            downloaded(root, path)?;
        }
        let mut library = Library {
            installed: vec![first.clone(), second.clone()],
            ..Default::default()
        };
        Removal::build(root, &library, &first.model(), None, &[])?.apply_in(root, &mut library)?;
        assert!(!first.model().exists() && second.model().exists() && ple.exists());
        Ok(())
    }

    #[test]
    fn removes_all_shards_and_only_last_users_projector() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let file = |name: &str| File {
            name: name.into(),
            size: 4,
            hash: "a".repeat(64),
        };
        let first = Plan {
            provider: Provider::HuggingFace,
            id: "org/model".into(),
            revision: "a".repeat(40),
            root: root.into(),
            files: vec![
                file("Q4-00001-of-00002.gguf"),
                file("Q4-00002-of-00002.gguf"),
                file("mmproj.gguf"),
            ],
        };
        let second = Plan {
            files: vec![file("Q8.gguf"), file("mmproj.gguf")],
            ..first.clone()
        };
        let mm = first.vision().unwrap();
        let shard = first.dir().join(&first.files[1].name);
        for path in [&first.model(), &second.model(), &mm, &shard] {
            downloaded(root, path)?;
        }
        let mut lib = Library {
            installed: vec![first.clone(), second.clone()],
            ..Default::default()
        };
        assert!(lib.find(&first.model().canonicalize()?).is_some());
        let active = first.model().display().to_string();
        assert!(
            Removal::preview(
                &lib,
                &first.model(),
                &Settings::default(),
                &[],
                Some(&active)
            )
            .is_err()
        );
        let remove = Removal::build(
            root,
            &lib,
            &first.model().canonicalize()?,
            first.vision(),
            &[],
        )?;
        assert_eq!(remove.retained.as_ref(), Some(&mm));
        remove.apply_in(root, &mut lib)?;
        assert!(
            !first.model().exists() && !shard.exists() && second.model().exists() && mm.exists()
        );
        assert_eq!(lib.installed.len(), 1);
        lib.pending.push(first.clone());
        assert!(
            Removal::build(root, &lib, &second.model(), second.vision(), &[])?
                .retained
                .is_some()
        );
        lib.pending.clear();
        lib.profiles.insert(
            root.join("external.gguf"),
            Profile {
                projector: Some(mm.clone()),
                ..Default::default()
            },
        );
        assert!(
            Removal::build(root, &lib, &second.model(), second.vision(), &[])?
                .retained
                .is_some()
        );
        lib.profiles.clear();
        Removal::build(root, &lib, &second.model(), second.vision(), &[])?
            .apply_in(root, &mut lib)?;
        assert!(lib.installed.is_empty() && !mm.exists() && !second.model().exists());
        Ok(())
    }

    #[test]
    fn keeps_owned_projector_when_requested() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let model = root.join("model.gguf");
        let projector = root.join("mmproj.gguf");
        downloaded(root, &model)?;
        downloaded(root, &projector)?;
        let mut library = Library::default();
        let mut removal = Removal::build(root, &library, &model, Some(projector.clone()), &[])?;
        removal.keep_projector();
        assert_eq!(removal.retained.as_ref(), Some(&projector.canonicalize()?));
        removal.apply_in(root, &mut library)?;
        assert!(!model.exists() && projector.exists());
        Ok(())
    }
}
