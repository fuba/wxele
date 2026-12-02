use super::*;
use crate::Result;
use crate::defined_names::{self, Entry, Key};

const WORKBOOK: &str = "ブック全体";

#[derive(Default)]
pub(super) struct State {
    pub visible: bool,
    tab: String,
    // Bind the draft to its worksheet identity across worksheet reordering.
    selected: Option<(String, Option<String>)>,
    pub choice: Option<String>,
    pub name: String,
    pub scope: String,
    pub formula: String,
    pub hidden: bool,
}

impl App {
    pub(super) fn name_editor_context(&self) -> bool {
        self.name_editor.tab == self.tabs[self.active].id
            && matches!(&self.doc().content, Content::Sheets(_))
    }
    pub(super) fn name_editor_selected(&self) -> bool {
        self.name_editor.selected.is_some()
    }
    pub(super) fn name_scopes(&self) -> Vec<String> {
        let mut choices = vec![WORKBOOK.into()];
        if let Content::Sheets(sheets) = &self.doc().content {
            choices.extend(sheets.iter().map(|s| format!("シート: {}", s.name)));
        }
        choices
    }
    fn name_label(&self, entry: &Entry) -> String {
        let scopes = self.name_scopes();
        format!(
            "{} — {}",
            entry.key.name,
            scopes[entry.key.scope.map_or(0, |i| i + 1)]
        )
    }
    pub(super) fn name_choices(&self) -> Vec<String> {
        defined_names::list(self.doc())
            .unwrap_or_default()
            .iter()
            .map(|entry| self.name_label(entry))
            .collect()
    }
    pub(super) fn name_selection_formula(&self) -> String {
        let Content::Sheets(sheets) = &self.doc().content else {
            return String::new();
        };
        let Some(sheet) = sheets.get(self.sheet) else {
            return String::new();
        };
        format!(
            "='{}'!{}",
            sheet.name.replace('\'', "''"),
            PrintRegion::Cells(self.selected_range()).reference(true)
        )
    }
    pub(super) fn reset_name_editor(&mut self) {
        let visible = self.name_editor.visible;
        self.name_editor = State {
            visible,
            tab: self.tabs[self.active].id.clone(),
            scope: WORKBOOK.into(),
            formula: self.name_selection_formula(),
            ..Default::default()
        };
    }
    pub(super) fn choose_name(&mut self, choice: &str) {
        let result = defined_names::list(self.doc()).and_then(|entries| {
            entries
                .into_iter()
                .find(|entry| self.name_label(entry) == choice)
                .ok_or("選択した名前がありません".into())
        });
        match result {
            Ok(entry) => {
                self.reset_name_editor();
                let scopes = self.name_scopes();
                let owner = match &self.doc().content {
                    Content::Sheets(sheets) => entry.key.scope.map(|i| sheets[i].name.clone()),
                    _ => None,
                };
                self.name_editor.selected = Some((entry.key.name.clone(), owner));
                self.name_editor.choice = Some(choice.into());
                self.name_editor.name = entry.key.name;
                self.name_editor.scope = scopes[entry.key.scope.map_or(0, |i| i + 1)].clone();
                self.name_editor.formula = entry.formula.unwrap_or_default();
                self.name_editor.hidden = entry.hidden;
            }
            Err(error) => self.status = error,
        }
    }
    fn selected_name_key(&self) -> Result<Option<Key>> {
        self.name_editor
            .selected
            .as_ref()
            .map(|(name, owner)| {
                let scope = owner
                    .as_ref()
                    .map(|owner| match &self.doc().content {
                        Content::Sheets(sheets) => {
                            sheets.iter().position(|sheet| sheet.name == *owner).ok_or(
                                "適用先のシートが変更されています。名前を選択し直してください"
                                    .to_owned(),
                            )
                        }
                        _ => Err("表計算ではありません".into()),
                    })
                    .transpose()?;
                Ok(Key {
                    name: name.clone(),
                    scope,
                })
            })
            .transpose()
    }
    pub(super) fn apply_name_editor(&mut self, remove: bool) {
        if !self.name_editor_context() {
            self.status = "文書が変わっています。「名前の管理」を開き直してください".into();
            return;
        }
        if self.doc().read_only {
            self.status = "読み取り専用の文書です".into();
            return;
        }
        self.commit();
        let result = (|| {
            let original = self.selected_name_key()?;
            let mut next = self.doc().clone();
            let entry = if remove {
                None
            } else {
                let scope = self
                    .name_scopes()
                    .iter()
                    .position(|value| value == &self.name_editor.scope)
                    .ok_or("適用範囲を選択し直してください")?;
                Some(Entry {
                    key: Key {
                        name: self.name_editor.name.trim().into(),
                        scope: scope.checked_sub(1),
                    },
                    formula: Some(self.name_editor.formula.clone()),
                    hidden: self.name_editor.hidden,
                })
            };
            let changed = if let Some(entry) = &entry {
                defined_names::apply(&mut next, original.as_ref(), entry.clone())?
            } else {
                defined_names::remove(
                    &mut next,
                    original.as_ref().ok_or("削除する名前を選択してください")?,
                )?
            };
            Ok::<_, String>((next, entry, changed))
        })();
        match result {
            Ok((next, entry, changed)) => {
                if changed {
                    self.checkpoint(false);
                    self.tabs[self.active].doc = next;
                    self.sync_cell();
                    self.persist();
                }
                if let Some(entry) = entry {
                    let choice = self.name_label(&entry);
                    self.choose_name(&choice);
                } else {
                    self.reset_name_editor();
                }
                self.status = if !changed {
                    "変更はありません"
                } else if remove {
                    "名前を削除し、参照を更新しました"
                } else {
                    "名前の定義を適用しました"
                }
                .into();
            }
            Err(error) => self.status = error,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app() -> App {
        App::from_tabs(
            vec![Tab::new(Document::new(Kind::Spreadsheet))],
            0,
            String::new(),
            PathBuf::new(),
            Some(PathBuf::from("isolated-name-test.png")),
        )
    }
    #[test]
    fn name_manager_creates_edits_undoes_and_deletes_from_messages() {
        let mut app = app();
        app.selected = (1, 1);
        app.end = (2, 3);
        let _ = app.update(Message::NamesOpen);
        assert_eq!(app.name_editor.formula, "='Sheet1'!$A$1:$C$2");
        let _ = app.update(Message::NameDraft("税率".into()));
        let _ = app.update(Message::NameFormulaDraft("=0.1".into()));
        let _ = app.update(Message::NameApply);
        assert_eq!(defined_names::list(app.doc()).unwrap()[0].key.name, "税率");
        let _ = app.update(Message::NameDraft("消費税率".into()));
        let _ = app.update(Message::NameHidden(true));
        let _ = app.update(Message::NameApply);
        let names = defined_names::list(app.doc()).unwrap();
        assert_eq!(names[0].key.name, "消費税率");
        assert!(names[0].hidden);
        let _ = app.update(Message::Undo);
        assert_eq!(defined_names::list(app.doc()).unwrap()[0].key.name, "税率");
        let _ = app.update(Message::Redo);
        let _ = app.update(Message::NameChoice("消費税率 — ブック全体".into()));
        let _ = app.update(Message::NameRemove);
        assert!(defined_names::list(app.doc()).unwrap().is_empty());
        let _ = app.update(Message::Undo);
        assert_eq!(defined_names::list(app.doc()).unwrap().len(), 1);
    }
    #[test]
    fn name_manager_rejects_drafts_from_another_tab_and_read_only_changes() {
        let mut app = app();
        let _ = app.update(Message::NamesOpen);
        let _ = app.update(Message::NameDraft("税率".into()));
        let _ = app.update(Message::NameFormulaDraft("=0.1".into()));
        app.tabs.push(Tab::new(Document::new(Kind::Spreadsheet)));
        app.active = 1;
        let _ = app.update(Message::NameApply);
        assert!(defined_names::list(app.doc()).unwrap().is_empty());
        assert!(app.status.contains("文書が変わって"));
        app.active = 0;
        app.doc_mut().read_only = true;
        let _ = app.update(Message::NameApply);
        assert!(defined_names::list(app.doc()).unwrap().is_empty());
    }
    #[test]
    fn name_manager_undo_restores_native_xls_names_and_their_calculation() {
        let mut app = app();
        app.doc_mut().xls_defined_names = vec![XlsDefinedName {
            name: "税率".into(),
            scope: None,
            formula: Some("0.1".into()),
            hidden: false,
        }];
        let Content::Sheets(sheets) = &mut app.doc_mut().content else {
            panic!()
        };
        sheets[0].ensure_cell(1, 1).input = "=税率".into();
        app.doc_mut().recalculate();
        app.sync_cell();
        let _ = app.update(Message::NamesOpen);
        let _ = app.update(Message::NameChoice("税率 — ブック全体".into()));
        let _ = app.update(Message::NameFormulaDraft("=0.2".into()));
        let _ = app.update(Message::NameApply);
        assert!(app.doc().xls_defined_names.is_empty());
        let _ = app.update(Message::Undo);
        assert_eq!(
            app.doc().xls_defined_names[0].formula.as_deref(),
            Some("0.1")
        );
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        assert_eq!(sheets[0].cells["A1"].value, "0.1");
        let _ = app.update(Message::Redo);
        let Content::Sheets(sheets) = &app.doc().content else {
            panic!()
        };
        assert_eq!(sheets[0].cells["A1"].value, "0.2");
    }
}
