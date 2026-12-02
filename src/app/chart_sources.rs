use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    tab: String,
    sheet: usize,
    frame: (usize, bool),
    identity: String,
    pub(super) series: u32,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) target: Option<Target>,
    pub(super) ranges: [String; 2],
}

pub(super) struct SaveDraft {
    target: Target,
    ranges: [String; 2],
    edited: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Choice {
    pub(super) target: Target,
    pub(super) label: String,
}
impl std::fmt::Display for Choice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.label)
    }
}

fn identity(chart: &Chart) -> String {
    if chart.id.is_empty() {
        chart.source_part.clone().unwrap_or_default()
    } else {
        chart.id.clone()
    }
}

impl Target {
    fn matches(&self, app: &App) -> bool {
        app.tabs[app.active].id == self.tab
            && app.sheet == self.sheet
            && app.selected_chart_print_target() == Some(self.frame)
            && matches!(&app.doc().content, Content::Sheets(sheets)
                if sheets.get(self.sheet).and_then(|sheet| sheet.chart_for_print(self.frame))
                    .is_some_and(|chart| identity(chart) == self.identity))
    }
}

impl App {
    pub(super) fn chart_sources_before_save(&self) -> Option<SaveDraft> {
        let target = self
            .additional_chart_sources
            .target
            .as_ref()
            .filter(|target| target.matches(self))?;
        let Content::Sheets(sheets) = &self.doc().content else {
            return None;
        };
        let chart = sheets.get(target.sheet)?.chart_for_print(target.frame)?;
        let (ranges, _) =
            formats::charts::additional_chart_series_references(chart, target.series).ok()?;
        Some(SaveDraft {
            target: target.clone(),
            edited: ranges != self.additional_chart_sources.ranges,
            ranges: self.additional_chart_sources.ranges.clone(),
        })
    }
    pub(super) fn chart_sources_after_save(&mut self, draft: Option<SaveDraft>) {
        let Some(draft) = draft.filter(|draft| draft.target.matches(self)) else {
            return;
        };
        let Some(target) = self.additional_chart_source_target(draft.target.series) else {
            return;
        };
        self.choose_additional_chart_source(target);
        if draft.edited {
            self.additional_chart_sources.ranges = draft.ranges;
        }
    }

    pub(super) fn additional_chart_source_choices(&self) -> Vec<Choice> {
        let Some(frame) = self.selected_chart_print_target() else {
            return vec![];
        };
        let Content::Sheets(sheets) = &self.doc().content else {
            return vec![];
        };
        let Some(chart) = sheets
            .get(self.sheet)
            .and_then(|sheet| sheet.chart_for_print(frame))
        else {
            return vec![];
        };
        chart
            .shared_axis_series
            .iter()
            .filter_map(|member| {
                Some(Choice {
                    target: Target {
                        tab: self.tabs[self.active].id.clone(),
                        sheet: self.sheet,
                        frame,
                        identity: identity(chart),
                        series: member.source_id?,
                    },
                    label: format!(
                        "{} / {}",
                        member.kind,
                        member.series.name.lines().collect::<Vec<_>>().join(" ")
                    ),
                })
            })
            .collect()
    }

    pub(super) fn additional_chart_source_target(&self, series: u32) -> Option<Target> {
        let frame = self.selected_chart_print_target()?;
        let Content::Sheets(sheets) = &self.doc().content else {
            return None;
        };
        let chart = sheets.get(self.sheet)?.chart_for_print(frame)?;
        chart
            .shared_axis_series
            .iter()
            .any(|member| member.source_id == Some(series))
            .then(|| Target {
                tab: self.tabs[self.active].id.clone(),
                sheet: self.sheet,
                frame,
                identity: identity(chart),
                series,
            })
    }

    pub(super) fn sync_additional_chart_sources(&mut self) {
        let old = self
            .additional_chart_sources
            .target
            .as_ref()
            .filter(|target| target.matches(self))
            .map(|target| target.series);
        let choices = self.additional_chart_source_choices();
        let ids = old
            .into_iter()
            .chain(choices.iter().map(|choice| choice.target.series));
        let next = ids
            .filter_map(|id| self.additional_chart_source_target(id))
            .find_map(|target| {
                let Content::Sheets(sheets) = &self.doc().content else {
                    return None;
                };
                let chart = sheets[target.sheet].chart_for_print(target.frame)?;
                let (ranges, _) =
                    formats::charts::additional_chart_series_references(chart, target.series)
                        .ok()?;
                Some(State {
                    target: Some(target),
                    ranges,
                })
            });
        self.additional_chart_sources = next.unwrap_or_default();
    }

    pub(super) fn choose_additional_chart_source(&mut self, target: Target) {
        if !target.matches(self) {
            return;
        }
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let Some(chart) = sheets[target.sheet].chart_for_print(target.frame) else {
            return;
        };
        match formats::charts::additional_chart_series_references(chart, target.series) {
            Ok((ranges, _)) => {
                self.additional_chart_sources = State {
                    target: Some(target),
                    ranges,
                }
            }
            Err(error) => self.status = error,
        }
    }

    pub(super) fn edit_additional_chart_source(
        &mut self,
        target: Target,
        index: usize,
        value: String,
    ) {
        if self.doc().read_only
            || !target.matches(self)
            || self.additional_chart_sources.target.as_ref() != Some(&target)
        {
            return;
        }
        if let Some(range) = self.additional_chart_sources.ranges.get_mut(index) {
            *range = value;
        }
    }

    pub(super) fn apply_additional_chart_source(&mut self, target: Target) {
        if self.doc().read_only
            || !target.matches(self)
            || self.additional_chart_sources.target.as_ref() != Some(&target)
        {
            return;
        }
        if self.editable_chart_frame_selection() != Some(target.frame) {
            return;
        }
        let input = self.additional_chart_sources.ranges.clone();
        let bindings = self.doc_mut().chart_input_bindings(target.sheet, &input);
        let Content::Sheets(sheets) = &self.doc().content else {
            return;
        };
        let sheet = &sheets[target.sheet];
        let Some(chart) = sheet.chart_for_print(target.frame) else {
            return;
        };
        let (old, hierarchical) =
            match formats::charts::additional_chart_series_references(chart, target.series) {
                Ok(reference) => reference,
                Err(error) => {
                    self.status = error;
                    return;
                }
            };
        let ranges = match formats::charts::chart_series_references_with_names(
            sheet,
            sheets,
            [&input[0], &input[1]],
            hierarchical,
            &bindings,
        ) {
            Ok(ranges) => ranges,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        if formats::charts::chart_series_references_with_names(
            sheet,
            sheets,
            [&old[0], &old[1]],
            hierarchical,
            &bindings,
        )
        .ok()
        .as_ref()
            == Some(&ranges)
        {
            return;
        }
        match formats::charts::edit_additional_chart_series_references(
            self.doc(),
            target.sheet,
            target.frame,
            target.series,
            &ranges,
        ) {
            Ok(next) => {
                self.checkpoint(false);
                self.tabs[self.active].doc = next;
                self.additional_chart_sources.target =
                    self.additional_chart_source_target(target.series);
                self.sync_additional_chart_sources();
                self.preview = false;
                self.status = "追加系列の項目と値の参照を更新しました".into();
                self.persist();
            }
            Err(error) => self.status = error,
        }
    }
}

#[cfg(test)]
mod tests;
