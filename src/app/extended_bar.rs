use super::*;

pub(super) fn rule_order(sheet: &Sheet) -> Vec<(usize, &ConditionalRule)> {
    let mut rules = sheet
        .conditional_rules
        .iter()
        .chain(&sheet.extended_bar_rules)
        .enumerate()
        .collect::<Vec<_>>();
    if sheet.has_extended_conditional() {
        rules.sort_by_key(|(_, rule)| rule.priority);
    }
    rules
}

pub(super) struct Draft {
    pub colors: [String; 5],
    pub axis: DataBarAxis,
    pub direction: Option<bool>,
    pub gradient: bool,
    pub show_value: bool,
    pub limits: [ConditionalThreshold; 2],
    pub lengths: [String; 2],
}

impl Draft {
    pub fn from_config(config: &ExtendedDataBar) -> Self {
        let colors = [
            Some(config.bar.color),
            Some(config.negative_color),
            config.border,
            config.negative_border,
            Some(config.axis_color),
        ]
        .map(|color| {
            color.map_or_else(
                || "なし".into(),
                |[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}"),
            )
        });
        Self {
            colors,
            axis: config.axis,
            direction: config.right_to_left,
            gradient: config.gradient,
            show_value: config.bar.show_value,
            limits: [config.bar.minimum.clone(), config.bar.maximum.clone()],
            lengths: [
                config.bar.min_length.to_string(),
                config.bar.max_length.to_string(),
            ],
        }
    }

    fn apply(&self, mut config: ExtendedDataBar) -> crate::Result<ExtendedDataBar> {
        let parse = |i: usize| {
            parse_shape_color(&self.colors[i])
                .ok_or("データバーの色は #RRGGBB または なし で指定してください")
        };
        config.bar.color = parse(0)?.ok_or("正のバーの色を指定してください")?;
        config.negative_color = parse(1)?.ok_or("負のバーの色を指定してください")?;
        config.border = parse(2)?;
        let negative_border = parse(3)?;
        config.negative_border = config.border.map(|color| negative_border.unwrap_or(color));
        config.axis = self.axis;
        config.axis_color = if self.axis == DataBarAxis::None {
            [0; 3]
        } else {
            parse(4)?.ok_or("軸の色を指定してください")?
        };
        config.right_to_left = self.direction;
        config.gradient = self.gradient;
        config.bar.show_value = self.show_value;
        let length = |i: usize| {
            self.lengths[i]
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|&n| n <= 100)
                .ok_or("バーの長さは0〜100で指定してください")
        };
        config.bar.min_length = length(0)?;
        config.bar.max_length = length(1)?;
        if config.bar.min_length > config.bar.max_length {
            return Err("最短の長さは最長の長さ以下にしてください".into());
        }
        let [minimum, maximum] = self.limits.clone().map(|mut threshold| {
            let value = threshold.value.trim();
            threshold.value = match threshold.kind.as_str() {
                "min" | "max" | "autoMin" | "autoMax" => "0",
                "formula" => value.strip_prefix('=').unwrap_or(value).trim(),
                _ => value,
            }
            .into();
            threshold
        });
        for (i, threshold) in [&minimum, &maximum].into_iter().enumerate() {
            match (i, threshold.kind.as_str()) {
                (0, "autoMin") | (1, "autoMax") => {}
                (0, "max" | "autoMax") | (1, "min" | "autoMin") => {
                    return Err("最短と最長に対応するしきい値の種類を指定してください".into());
                }
                _ => threshold.validate()?,
            }
        }
        if minimum.kind == maximum.kind
            && matches!(minimum.kind.as_str(), "num" | "percent" | "percentile")
            && minimum.value.parse::<f64>().unwrap() > maximum.value.parse::<f64>().unwrap()
        {
            return Err("最短側のしきい値は最長側以下にしてください".into());
        }
        config.bar.minimum = minimum;
        config.bar.maximum = maximum;
        Ok(config)
    }
}

impl App {
    pub(super) fn change_extended_rule_order(
        &mut self,
        index: usize,
        up: Option<bool>,
    ) -> crate::Result<()> {
        let Content::Sheets(sheets) = &self.doc().content else {
            return Err("条件付き書式のシートがありません".into());
        };
        let sheet = &sheets[self.sheet];
        let base_count = sheet.conditional_rules.len();
        let source = sheet
            .extended_conditional_xml
            .as_deref()
            .ok_or("拡張条件付き書式がありません")?;
        let rules = rule_order(sheet);
        let position = rules
            .iter()
            .position(|(i, _)| *i == index)
            .ok_or("ルールを選択してください")?;
        let rule = rules[position].1;
        let mut source_edit = None;
        let swap = if let Some(up) = up {
            let other = if up {
                position.checked_sub(1)
            } else {
                position.checked_add(1)
            };
            let Some((other, other_rule)) = other.and_then(|i| rules.get(i)).copied() else {
                return Ok(());
            };
            if rule.priority == other_rule.priority {
                return Err("条件付き書式の優先度が重複しています".into());
            }
            let mut edits = Vec::new();
            if index >= base_count {
                edits.push((rule.priority, other_rule.priority));
            }
            if other >= base_count {
                edits.push((other_rule.priority, rule.priority));
            }
            if !edits.is_empty() {
                source_edit = Some(formats::conditional::reorder_extended_bars(source, &edits)?);
            }
            Some((other, rule.priority, other_rule.priority))
        } else {
            if rule.extended_data_bar.is_some() {
                source_edit = Some(formats::conditional::remove_extended_bar(
                    source,
                    rule,
                    index >= base_count,
                )?);
            }
            None
        };
        self.checkpoint(false);
        let index_sheet = self.sheet;
        if let Content::Sheets(sheets) = &mut self.doc_mut().content {
            let sheet = &mut sheets[index_sheet];
            if let Some((other, old_priority, new_priority)) = swap {
                let mut rules = sheet
                    .conditional_rules
                    .iter_mut()
                    .chain(&mut sheet.extended_bar_rules);
                for (i, rule) in rules.by_ref().enumerate() {
                    if i == index {
                        rule.priority = new_priority;
                    }
                    if i == other {
                        rule.priority = old_priority;
                    }
                }
            } else if index < base_count {
                sheet.conditional_rules.remove(index);
            } else {
                sheet.extended_bar_rules.remove(index - base_count);
            }
            if let Some(xml) = source_edit {
                if xml.is_empty() {
                    sheet.conditional_rules.sort_by_key(|rule| rule.priority);
                }
                sheet.extended_conditional_xml = Some(xml);
            }
        }
        if swap.is_none() {
            self.conditional_selected = None;
            self.extended_bar = None;
        }
        self.doc_mut().recalculate();
        self.preview = false;
        self.persist();
        Ok(())
    }

    pub(super) fn apply_extended_bar(&mut self, updating: bool) -> crate::Result<()> {
        let draft = self
            .extended_bar
            .as_ref()
            .ok_or("拡張データバーを選択してください")?;
        let Content::Sheets(sheets) = &self.doc().content else {
            return Err("条件付き書式のシートがありません".into());
        };
        let sheet = &sheets[self.sheet];
        let base_count = sheet.conditional_rules.len();
        let selected = if updating {
            Some(
                self.conditional_selected
                    .ok_or("拡張データバーを選択してください")?,
            )
        } else {
            None
        };
        let old = if let Some(index) = selected {
            sheet
                .conditional_rules
                .iter()
                .chain(&sheet.extended_bar_rules)
                .nth(index)
                .and_then(|rule| rule.extended_data_bar.clone())
                .ok_or("拡張データバーを選択してください")?
        } else {
            default_config()
        };
        let config = draft.apply(old)?;
        let range = self
            .conditional_range
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if range.is_empty()
            || range
                .split_whitespace()
                .any(|part| crate::model::range(part).is_none())
        {
            return Err("適用範囲は A1:C10 のように指定してください".into());
        }
        enum Edit {
            Linked(usize, Box<ConditionalRule>),
            Standalone(Vec<ConditionalRule>),
        }
        let result = if let Some(index) = selected.filter(|&i| i < base_count) {
            formats::conditional::edit_linked_bar(sheet, index, config, &range)?
                .map(|(rule, xml)| (Edit::Linked(index, Box::new(rule)), xml))
        } else {
            formats::conditional::edit_standalone_bar(
                sheet,
                selected.map(|i| i - base_count),
                config,
                &range,
            )?
            .map(|(rules, xml)| (Edit::Standalone(rules), xml))
        };
        let Some((edit, xml)) = result else {
            return Ok(());
        };
        if !updating && let Edit::Standalone(rules) = &edit {
            self.conditional_selected = Some(base_count + rules.len() - 1);
        }
        self.checkpoint(false);
        let sheet_index = self.sheet;
        if let Content::Sheets(sheets) = &mut self.doc_mut().content {
            let sheet = &mut sheets[sheet_index];
            match edit {
                Edit::Linked(index, rule) => sheet.conditional_rules[index] = *rule,
                Edit::Standalone(rules) => sheet.extended_bar_rules = rules,
            }
            sheet.extended_conditional_xml = Some(xml);
        }
        self.doc_mut().recalculate();
        self.preview = false;
        self.persist();
        self.status = if updating {
            "拡張データバーを更新しました"
        } else {
            "拡張データバーを追加しました"
        }
        .into();
        Ok(())
    }
}

pub(super) fn default_config() -> ExtendedDataBar {
    ExtendedDataBar {
        bar: ConditionalDataBar {
            minimum: ConditionalThreshold {
                kind: "autoMin".into(),
                value: "0".into(),
            },
            maximum: ConditionalThreshold {
                kind: "autoMax".into(),
                value: "0".into(),
            },
            color: [99, 142, 198],
            min_length: 0,
            max_length: 100,
            show_value: true,
        },
        negative_color: [255, 0, 0],
        border: None,
        negative_border: None,
        axis_color: [0; 3],
        axis: DataBarAxis::Automatic,
        right_to_left: None,
        gradient: true,
    }
}
