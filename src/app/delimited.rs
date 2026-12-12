use super::{App, Content, Message, formats};
use iced::{Task, widget};
use std::path::Path;

impl App {
    pub(super) fn export_table(&mut self, extension: &'static str) -> Task<Message> {
        if let Some(task) = self.rejected_cell_input() {
            return task;
        }
        self.commit();
        let suggested = self.doc().path.as_deref().unwrap_or(Path::new("Sheet"))
            .with_extension(extension);
        match crate::dialogs::choose(true, extension, Some(&suggested)) {
            Ok(Some(mut path)) => {
                if path.extension().is_none() {
                    path.set_extension(extension);
                }
                self.write_table(&path, extension);
            }
            Ok(None) => {}
            Err(crate::dialogs::Unavailable) => {
                self.path = suggested.to_string_lossy().into_owned();
                self.entering_save_path = true;
                self.suggested_save_path = None;
                self.status = format!("新しい .{extension} ファイルの保存先を入力してください");
                return widget::operation::focus("file-path");
            }
        }
        Task::none()
    }

    pub(super) fn write_table(&mut self, path: &Path, extension: &str) {
        let Content::Sheets(sheets) = &self.doc().content else { return };
        if self.on_chart_sheet() || !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case(extension)) {
            self.status = format!("出力先に .{extension} ファイルを指定してください");
            return;
        }
        let sheet = &sheets[self.sheet];
        let visible = self.filtered_sheet_rows(sheet);
        let result = formats::delimited::encode(sheet, extension, visible.as_deref())
            .and_then(|bytes| formats::atomic_write_with_replacement(path, &bytes, false));
        match result {
            Ok(()) => {
                self.entering_save_path = false;
                self.suggested_save_path = None;
                self.path = self.doc().path.as_ref()
                    .map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                let scope = visible.as_ref().map_or_else(
                    || "シート全体".to_owned(),
                    |rows| format!("絞り込み結果の{}行", rows.len()),
                );
                self.status = format!("{scope}を出力しました。ブックは別途保存してください（{}）", path.display());
            }
            Err(_) if path.exists() => {
                self.status = "同名のファイルがあります。新しい名前で出力してください".into();
            }
            Err(error) => self.status = format!("テキスト出力に失敗しました（{error}）"),
        }
    }
}
