use super::*;

fn numeric_text(input: &str) -> Option<(String, String)> {
    use std::sync::OnceLock;
    static AMOUNT: OnceLock<regex::Regex> = OnceLock::new();
    let amount = AMOUNT.get_or_init(|| {
        regex::Regex::new(
            r"^([+-]?)([¥$]?)(0|[1-9][0-9]*|[1-9][0-9]{0,2}(?:,[0-9]{3})+)(?:\.([0-9]+))?([%円]?)$",
        )
        .unwrap()
    });
    let text = normalize_numeric_input(input.trim())
        .replace('，', ",")
        .replace('￥', "¥")
        .replace('＄', "$");
    let groups = amount.captures(&text)?;
    let currency = &groups[2];
    let suffix = &groups[5];
    if !currency.is_empty() && !suffix.is_empty() {
        return None;
    }
    let int = groups[3].replace(',', "");
    let fraction = groups.get(4).map_or("", |m| m.as_str());
    if int.len() + fraction.len() > 15 {
        return None;
    }
    let sign = if &groups[1] == "-" { "-" } else { "" };
    let mut digits = format!("{int}{fraction}");
    let mut scale = fraction.len();
    if suffix == "%" {
        scale += 2;
    }
    if scale > 0 {
        if scale >= digits.len() {
            digits.insert_str(0, &"0".repeat(scale + 1 - digits.len()));
        }
        digits.insert(digits.len() - scale, '.');
    }
    let number = format!("{sign}{digits}");
    let grouped = groups[3].contains(',') || !currency.is_empty() || suffix == "円";
    let mut format = if grouped {
        "#,##0".to_owned()
    } else {
        "0".to_owned()
    };
    if !fraction.is_empty() {
        format.push('.');
        format.push_str(&"0".repeat(fraction.len()));
    }
    if !currency.is_empty() {
        format = format!("\"{currency}\"{format}");
    }
    if suffix == "円" {
        format.push_str("\"円\"");
    }
    if suffix == "%" {
        format.push('%');
    }
    if format == "0" {
        format = "General".into();
    }
    Some((number, format))
}

impl App {
    pub(super) fn convert_selected_numbers(&mut self, dates: bool) -> crate::Result<usize> {
        let (top, left, bottom, right) = self.selected_range();
        let Content::Sheets(sheets) = &self.doc().content else {
            return Ok(0);
        };
        let sheet = &sheets[self.sheet];
        let visible = self.filtered_sheet_rows(sheet);
        let mut updates = Vec::new();
        let mut rows = std::collections::BTreeSet::new();
        let mut first = right;
        let mut last = left;
        for (addr, cell) in &sheet.cells {
            if cell.value_type != 2
                || cell.input.starts_with('=')
                || cell.phonetic_text.is_some()
                || !cell.rich_text_runs.is_empty()
            {
                continue;
            }
            let Some((r, c)) = parse_address(addr) else {
                continue;
            };
            if !(top..=bottom).contains(&r)
                || !(left..=right).contains(&c)
                || visible.as_ref().is_some_and(|set| !set.contains(&r))
                || sheet.row_hidden(r)
                || sheet.column_hidden(c)
            {
                continue;
            }
            let raw = cell.input.strip_prefix('\'').unwrap_or(&cell.input);
            let converted = if dates {
                crate::date_format::imported_date(raw, self.doc().date_system)
                    .or_else(|| crate::date_format::parse_time_entry(raw, true))
            } else {
                numeric_text(raw)
            };
            if let Some((input, format)) = converted {
                first = first.min(c);
                last = last.max(c);
                rows.insert(r);
                updates.push((r, c, input, format));
            }
        }
        let count = updates.len();
        if count == 0 {
            return Ok(0);
        }
        if rows.len() as u64 * u64::from(last - first + 1) > crate::sheet_clipboard::MAX_CELLS {
            return Err("変換する範囲を10万セル以内にしてください".into());
        }
        crate::sheet_clipboard::sorting::source_guard(
            self.doc(),
            sheet,
            (*rows.first().unwrap(), first, *rows.last().unwrap(), last),
        )?;
        let mut next = self.doc().clone();
        let Content::Sheets(sheets) = &mut next.content else {
            unreachable!()
        };
        let mut converted = std::collections::BTreeSet::new();
        for (r, c, input, format) in updates {
            converted.insert((r, c));
            let cell = sheets[self.sheet].ensure_cell(r, c);
            cell.set_input(input);
            if dates
                || cell.style.number_format.eq_ignore_ascii_case("General")
                || cell.style.number_format == "@"
            {
                cell.style.number_format = format;
            }
        }
        next.dirty = true;
        next.recalculate();
        self.validate_block(
            self.sheet,
            &next,
            (top, first, bottom, last),
            Some(&rows),
            true,
        )?;
        if let Content::Sheets(sheets) = &mut next.content {
            self.engine
                .with_document_language(next.package.as_deref(), |engine| {
                    crate::cells::grow_converted_columns(
                        &mut sheets[self.sheet],
                        &converted,
                        engine,
                    )
                })?;
        }
        self.checkpoint_sheet_selection();
        self.tabs[self.active].doc = next;
        self.conditional_selected = None;
        self.sync_cell();
        self.persist();
        Ok(count)
    }
}

#[test]
fn amount_grammar_preserves_codes_and_rejects_bad_grouping() {
    for raw in [
        "00123",
        "０１２",
        "1234567890123456",
        "1,2",
        "1,2345",
        "=1+2",
        "2027/02/03",
        "1e3",
        "¥100%",
        "+81-3",
        "1.2.3",
    ] {
        assert!(numeric_text(raw).is_none(), "{raw}");
    }
    for (raw, amount) in [
        ("￥１，２３４", "1234"),
        ("  −1,230.20 ", "-1230.20"),
        ("５．２％", "0.052"),
        ("100円", "100"),
        ("0.5%", "0.005"),
    ] {
        assert_eq!(numeric_text(raw).unwrap().0, amount);
    }
}

pub(super) fn typed_date(
    sheet: &Sheet,
    row: u32,
    col: u32,
    input: &str,
    system: crate::date_format::DateSystem,
) -> Option<(String, String)> {
    if input.starts_with(['=', '\'']) {
        return None;
    }
    let time = !input.contains(['/', '-', '年', '.', '．', '／', '－']);
    let (value, mut format) = if time {
        if !input.contains([':', '：']) {
            return None;
        }
        if sheet.cell_style(row, col).is_some_and(|s| crate::date_format::elapsed_format(&s.number_format)) {
            crate::date_format::parse_time_entry(input, true)?
        } else {
            crate::date_format::typed_time(input)?
        }
    } else {
        crate::date_format::imported_date(input, system)?
    };
    if let Some(style) = sheet.cell_style(row, col) {
        let current = &style.number_format;
        if !current.is_empty() && !current.eq_ignore_ascii_case("General") {
            if !(if time {
                crate::date_format::is_time_format(current)
            } else {
                crate::date_format::is_calendar_format(current)
            }) {
                return None;
            }
            format.clone_from(current);
        }
    }
    Some((value, format))
}

impl App {
    pub(super) fn fit_typed_dates(
        &mut self,
        index: usize,
        dates: &std::collections::BTreeSet<(u32, u32)>,
    ) {
        if dates.is_empty() {
            return;
        }
        let doc = &mut self.tabs[self.active].doc;
        if let Content::Sheets(sheets) = &mut doc.content {
            if let Err(error) = self
                .engine
                .with_document_language(doc.package.as_deref(), |engine| {
                    crate::cells::grow_converted_columns(&mut sheets[index], dates, engine)
                })
            {
                self.status = error;
            }
        }
    }
}

impl Cell {
    fn editable_date(&self, system: crate::date_format::DateSystem) -> Option<String> {
        let serial = self.input.parse::<f64>().ok()?;
        if self.value_type == 1 && serial >= 1.
            && crate::date_format::elapsed_format(&self.style.number_format)
        {
            let text = crate::date_format::format_date(serial, "[h]:mm:ss", system)?;
            let (raw, _) = crate::date_format::parse_time_entry(&text, true)?;
            return (raw.parse::<f64>().ok()? == serial).then_some(text);
        }
        if self.value_type == 1 && (0.0..1.0).contains(&serial)
            && crate::date_format::is_time_format(&self.style.number_format)
        {
            for format in ["hh:mm", "hh:mm:ss"] {
                let text = crate::date_format::format_date(serial, format, system)?;
                if crate::date_format::typed_time(&text)?.0.parse::<f64>().ok()? == serial {
                    return Some(text);
                }
            }
            return None;
        }
        if self.value_type != 1
            || !crate::date_format::is_calendar_format(&self.style.number_format)
        {
            return None;
        }
        // Keep the raw number if a whole-second editor would lose precision,
        // or if the workbook date has no Gregorian equivalent (1900/02/29).
        let text = crate::date_format::format_date(
            serial,
            if serial.fract() == 0. {
                "yyyy/mm/dd"
            } else {
                "yyyy/mm/dd hh:mm:ss"
            },
            system,
        )?;
        let (encoded, _) = crate::date_format::imported_date(&text, system)?;
        (encoded.parse::<f64>().ok()? == serial).then_some(text)
    }

    pub(super) fn editor_input(&self, system: crate::date_format::DateSystem) -> String {
        crate::sheet_rename::references::editor_formula(&self.input)
            .or_else(|| self.editable_date(system))
            .unwrap_or_else(|| self.input.clone())
    }

    pub(super) fn matches_editor(
        &self,
        text: &str,
        system: crate::date_format::DateSystem,
    ) -> bool {
        self.has_user_input(text)
            || (text.starts_with('=') && crate::sheet_rename::references::editor_formula(&self.input)
                .as_deref() == Some(text))
            || (text.contains(['/', ':']) && self.editable_date(system).as_deref() == Some(text))
    }
}

#[test]
fn editor_preserves_hidden_times_formulas_and_fractional_seconds() {
    use crate::date_format::DateSystem::Excel1900;
    let mut cell = Cell::default();
    cell.style.number_format = "yyyy-mm-dd".into();
    cell.value_type = 1;
    cell.input = "45351.5".into();
    assert_eq!(cell.editor_input(Excel1900), "2024/02/29 12:00:00");
    for raw in ["=B1+1", "60", "45351.50000001"] {
        cell.input = raw.into();
        assert_eq!(cell.editor_input(Excel1900), raw);
    }
}
