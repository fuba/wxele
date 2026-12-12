use super::{App, Document, Tab, formats, new_chart_id, recovery_path};
use std::fs;
use std::path::{Path, PathBuf};

fn location(root: &Path, path: &Path) -> PathBuf {
    // Keep the key independent of the file's contents, mtime and inode.
    let key = path.as_os_str().as_encoded_bytes().iter().fold(
        0xcbf29ce484222325_u64,
        |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3),
    );
    root.join(format!("{key:016x}"))
        .with_extension(path.extension().unwrap_or_default())
}

struct Staged(PathBuf);

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn stage(root: &Path, source: &Path) -> std::io::Result<Staged> {
    let mut input = fs::File::open(source)?;
    if !input.metadata()?.is_file() {
        return Err(std::io::Error::other("通常のファイルではありません"));
    }
    fs::create_dir_all(root)?;
    let path = root.join(format!("{}.tmp", new_chart_id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = options.open(&path)?;
    let staged = Staged(path);
    let result = std::io::copy(&mut input, &mut output).and_then(|_| output.sync_all());
    drop(output);
    result?;
    Ok(staged)
}

pub(super) fn save(
    doc: &mut Document,
    path: &Path,
    warning: &mut Option<String>,
) -> crate::Result<()> {
    save_in(doc, path, &recovery_path().with_file_name("previous"), warning)
}

fn save_in(
    doc: &mut Document,
    path: &Path,
    root: &Path,
    warning: &mut Option<String>,
) -> crate::Result<()> {
    *warning = None;
    if !path.try_exists().map_err(|e| e.to_string())? {
        return formats::save(doc, path);
    }
    let source = path.canonicalize().map_err(|e| e.to_string())?;
    if root.canonicalize().is_ok_and(|dir| source.starts_with(dir)) {
        return Err("前の版は直接変更できません。別名で保存してください。".into());
    }
    // Repeated Save without edits must not discard the last distinct version.
    if !doc.dirty && doc.path.as_deref() == Some(path) && location(root, &source).is_file() {
        return formats::save(doc, path);
    }
    let staged = stage(root, &source)
        .map_err(|e| format!("前の版を退避できません。別名で保存してください（{e}）"))?;
    // A rejected save must never rotate away the last good backup.
    formats::save(doc, path)?;
    if let Err(error) = fs::rename(&staged.0, location(root, &source)) {
        *warning = Some(error.to_string());
    }
    Ok(())
}

impl App {
    pub(super) fn open_previous_version(&mut self) {
        let Some(path) = self.doc().path.as_deref() else { return };
        let root = recovery_path().with_file_name("previous");
        let backup = location(&root, &path.canonicalize().unwrap_or_else(|_| path.into()));
        if !backup.is_file() {
            self.status = "このファイルの前の版はありません".into();
            return;
        }
        let title = format!("前の版 — {}", self.doc().title);
        match formats::open(&backup) {
            Ok(mut doc) => {
                doc.read_only = true;
                doc.title = title;
                // Reload on every request. Another save may have rotated the backup.
                if let Some(index) = self.tab_for_path(&backup) {
                    if self.tabs[index].doc.dirty {
                        self.status = "前の版のタブに未保存の変更があります".into();
                        return;
                    }
                    self.tabs[index] = Tab::new(doc);
                    self.active = index;
                } else {
                    self.tabs.push(Tab::new(doc));
                    self.active = self.tabs.len() - 1;
                }
                self.sync();
                self.status = "前の版を開きました。復元するには別名で保存してください".into();
            }
            Err(error) => self.status = format!("前の版を開けません（{error}）"),
        }
    }
}

#[test]
fn only_successful_overwrites_rotate_the_previous_version() {
    let dir = std::env::temp_dir().join(new_chart_id());
    fs::create_dir(&dir).unwrap();
    let root = dir.join("previous");
    let path = dir.join("帳票.xlsx");
    let mut doc = Document::new(crate::model::Kind::Spreadsheet);
    let mut warning = None;
    save_in(&mut doc, &path, &root, &mut warning).unwrap();
    assert!(!root.exists());
    let original = fs::read(&path).unwrap();
    let crate::model::Content::Sheets(sheets) = &mut doc.content else { unreachable!() };
    sheets[0].ensure_cell(1, 1).input = "編集後".into();
    save_in(&mut doc, &path, &root, &mut warning).unwrap();
    assert!(warning.is_none());
    let backup = location(&root, &path.canonicalize().unwrap());
    assert_eq!(fs::read(&backup).unwrap(), original);
    assert_ne!(fs::read(&path).unwrap(), original);
    fs::write(&path, b"external change").unwrap();
    assert!(save_in(&mut doc, &path, &root, &mut warning).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"external change");
    assert_eq!(fs::read(&backup).unwrap(), original);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    fs::remove_file(&path).unwrap();
    assert!(save_in(&mut doc, &path, &root, &mut warning).is_err());
    assert!(!path.exists());
    let copy = dir.join("recovered.xlsx");
    save_in(&mut doc, &copy, &root, &mut warning).unwrap();
    let recovered = formats::open(&copy).unwrap();
    let crate::model::Content::Sheets(sheets) = &recovered.content else { unreachable!() };
    assert_eq!(sheets[0].cell(1, 1).unwrap().input, "編集後");
    assert!(!path.exists());
    assert_eq!(fs::read(&backup).unwrap(), original);
    fs::remove_file(copy).unwrap();
    fs::remove_file(backup).unwrap();
    fs::remove_dir(root).unwrap();
    fs::remove_dir(dir).unwrap();
}
