//! BIFF8 column widths expressed in units of the Normal font's widest digit.
use crate::{Result, model::Sheet};
fn word(data: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        data.get(at..at + 2)
            .ok_or("xls 列幅レコードが短すぎます")?
            .try_into()
            .unwrap(),
    ))
}

pub(super) fn colinfo_range(data: &[u8]) -> Result<std::ops::RangeInclusive<u32>> {
    if data.len() != 12 {
        return Err("xls 列レコードの長さが不正です".into());
    }
    let first = word(data, 0)?;
    let last = word(data, 2)?;
    if first > last || first > 255 || last > 256 {
        return Err("xls 列範囲が不正です".into());
    }
    // Some files use 256 as the trailing zero-based endpoint. IV is column 255.
    Ok(u32::from(first) + 1..=u32::from(last.min(255)) + 1)
}
fn points(units: u16, digit_width: f64) -> f32 {
    if units == 0 {
        0.
    } else {
        ((f64::from(units) / 256. * digit_width + 5.) * 0.75) as f32
    }
}
fn units(points: f32, digit_width: f64) -> Result<u16> {
    if points == 0. {
        return Ok(0);
    }
    let width = ((f64::from(points) / 0.75 - 5.) / digit_width * 256.).round();
    if !width.is_finite() || !(0. ..=65535.).contains(&width) {
        return Err("xls 列幅が範囲外です".into());
    }
    Ok((width as u16).max(1))
}
pub(super) struct WidthRecords {
    digit_width: f64,
    standard: Option<f32>,
    unmarked: std::collections::BTreeSet<u32>,
}

impl WidthRecords {
    pub(super) fn new(digit_width: f64) -> Self {
        Self {
            digit_width,
            standard: None,
            unmarked: Default::default(),
        }
    }

    pub(super) fn read(&mut self, id: u16, data: &[u8], sheet: &mut Sheet) -> Result<()> {
        if id == 0x55 {
            if data.len() != 2 {
                return Err("xls 既定列幅の長さが不正です".into());
            }
            let width = word(data, 0)?;
            if width > 255 {
                return Err("xls 既定列幅が範囲外です".into());
            }
            sheet.default_column_width = ((f64::from(width) * self.digit_width + 5.) * 0.75) as f32;
        } else if id == 0x99 {
            if data.len() != 2 {
                return Err("xls 標準列幅の長さが不正です".into());
            }
            self.standard = Some(points(word(data, 0)?, self.digit_width));
        } else {
            let columns = colinfo_range(data)?;
            let width = points(word(data, 4)?, self.digit_width);
            let flags = word(data, 8)?;
            for col in columns {
                sheet.widths.insert(col, width);
                let outline = ((flags >> 8) & 7) as u8;
                if outline == 0 {
                    sheet.column_outline_levels.remove(&col);
                } else {
                    sheet.column_outline_levels.insert(col, outline);
                }
                if flags & 0x1000 != 0 {
                    sheet.collapsed_columns.insert(col);
                } else {
                    sheet.collapsed_columns.remove(&col);
                }
                if flags & 4 != 0 {
                    sheet.automatic_column_widths.insert(col, width);
                } else {
                    sheet.automatic_column_widths.remove(&col);
                }
                if flags & 0x06 == 0 {
                    self.unmarked.insert(col);
                } else {
                    self.unmarked.remove(&col);
                }
                if flags & 1 != 0 {
                    sheet.hidden_columns.insert(col);
                } else {
                    sheet.hidden_columns.remove(&col);
                }
            }
        }
        Ok(())
    }

    pub(super) fn finish(self, sheet: &mut Sheet) {
        if let Some(standard) = self.standard {
            sheet.default_column_width = standard;
        }
        let default = sheet.default_column_width;
        sheet
            .widths
            .retain(|column, width| *width != default || !self.unmarked.contains(column));
    }
}
pub(super) fn write(
    sheet: &Sheet,
    out: &mut Vec<u8>,
    fonts: &mut super::xls_fonts::Writer,
) -> Result<()> {
    fn record(out: &mut Vec<u8>, id: u16, data: &[u8]) {
        out.extend(id.to_le_bytes());
        out.extend((data.len() as u16).to_le_bytes());
        out.extend(data);
    }
    if sheet
        .widths
        .keys()
        .chain(&sheet.hidden_columns)
        .chain(sheet.column_styles.keys())
        .chain(sheet.column_outline_levels.keys())
        .chain(&sheet.collapsed_columns)
        .any(|c| *c == 0 || *c > 256)
    {
        return Err("xls 列位置が範囲外です".into());
    }
    let digit_width = fonts.digit_width();
    let default = units(sheet.default_column_width, digit_width)?;
    record(
        out,
        0x55,
        &((default as f32 / 256.).round().min(255.) as u16).to_le_bytes(),
    );
    let mut runs = Vec::<(u16, u16, u16, u16, u16)>::new();
    for col in 1..=256 {
        let width = sheet.widths.get(&col).copied();
        let hidden = sheet.hidden_columns.contains(&col);
        let outline = sheet.column_outline_levels.get(&col).copied().unwrap_or(0);
        let collapsed = sheet.collapsed_columns.contains(&col);
        if width.is_none()
            && !hidden
            && outline == 0
            && !collapsed
            && !sheet.column_styles.contains_key(&col)
        {
            continue;
        }
        let best_fit = width.is_some() && width == sheet.automatic_column_widths.get(&col).copied();
        let flags = u16::from(hidden)
            | (u16::from(width.is_some()) << 1)
            | (u16::from(best_fit) << 2)
            | (u16::from(outline) << 8)
            | (u16::from(collapsed) << 12);
        let width = width
            .map(|width| units(width, digit_width))
            .transpose()?
            .unwrap_or(default);
        let style = sheet
            .column_styles
            .get(&col)
            .cloned()
            .unwrap_or_else(|| crate::model::Cell::default().style);
        let index = fonts.intern(&style)?;
        if let Some(last) = runs.last_mut()
            && last.1 + 1 == col as u16 - 1
            && last.2 == width
            && last.3 == flags
            && last.4 == index
        {
            last.1 = col as u16 - 1;
        } else {
            runs.push((col as u16 - 1, col as u16 - 1, width, flags, index));
        }
    }
    if runs.len() > 255 {
        return Err("xls では異なる列書式を255範囲まで保存できます。すべての列書式を保持するには xlsx 形式で保存してください。".into());
    }
    for (first, last, width, flags, index) in runs {
        let mut b = vec![];
        for v in [first, last, width, index, flags, 0] {
            b.extend(v.to_le_bytes());
        }
        record(out, 0x7d, &b);
    }
    // Keep DefColWidth followed by its contiguous ColInfo collection.
    record(out, 0x99, &default.to_le_bytes());
    Ok(())
}

#[test]
fn xls_resave_and_xlsx_conversion_preserve_normal_font_and_column_geometry() {
    use crate::model::{Content, Document, Kind, Style};

    let mut doc = Document::new(Kind::Spreadsheet);
    let font = Style {
        font: "Fira Sans".into(),
        size: 30.,
        ..Style::default()
    };
    let digit = super::xls_fonts::normal_digit_width(&font);
    assert!(digit > 14.);
    doc.workbook_normal_font = Some(font);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let default = ((10. * digit + 5.) * 0.75) as f32;
    let custom = ((8. * digit + 5.) * 0.75) as f32;
    sheets[0].default_column_width = default;
    sheets[0].widths.insert(1, custom);
    sheets[0].automatic_column_widths.insert(1, custom);
    sheets[0].print.range = "A1:I1".into();
    sheets[0].print.fit_width = false;
    for column in 1..=9 {
        sheets[0].ensure_cell(1, column).input = format!("見積 {column}");
    }
    let path =
        std::env::temp_dir().join(format!("wxele-xls-normal-font-{}.xls", std::process::id()));
    let xlsx_path = path.with_extension("xlsx");
    let roundtrip = (|| -> Result<()> {
        for _ in 0..2 {
            super::legacy::write_xls(&mut doc, &path)?;
            doc = super::legacy::read_xls(&path)?;
            let normal = doc.workbook_normal_font.as_ref().unwrap();
            assert_eq!((normal.font.as_str(), normal.size), ("Fira Sans", 30.));
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            assert_eq!(sheets[0].default_column_width, default);
            assert_eq!(sheets[0].stored_column_width(1), custom);
            assert_eq!(sheets[0].automatic_column_widths[&1], custom);
        }
        let mut engine = crate::layout::TextEngine::default();
        let pages_before = crate::layout::pages(&doc, &mut engine)?;
        assert!(pages_before.len() > 1);
        super::save(&mut doc, &xlsx_path)?;
        let mut converted = super::open(&xlsx_path)?;
        for extension in ["xlsx", "xls"] {
            let normal = converted.workbook_normal_font.as_ref().unwrap();
            assert_eq!((normal.font.as_str(), normal.size), ("Fira Sans", 30.));
            let Content::Sheets(sheets) = &converted.content else {
                unreachable!()
            };
            assert_eq!(sheets[0].default_column_width, default);
            assert_eq!(sheets[0].stored_column_width(1), custom);
            assert_eq!(sheets[0].automatic_column_widths[&1], custom);
            let pages = crate::layout::pages(&converted, &mut engine)?;
            assert_eq!(pages.len(), pages_before.len());
            if extension == "xlsx" {
                super::save(&mut converted, &path)?;
                converted = super::open(&path)?;
            }
        }
        Ok(())
    })();
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(xlsx_path);
    roundtrip.unwrap();
}

#[test]
fn zero_default_column_width_survives_xls_xlsx_roundtrip() {
    use crate::model::{Content, Document, Kind};

    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].default_column_width = 0.;
    sheets[0].widths.insert(2, 66.75);
    sheets[0].print.range = "A1:C1".into();
    for (column, text) in [(1, "HIDDEN"), (2, "VISIBLE"), (3, "SKIPPED")] {
        sheets[0].ensure_cell(1, column).input = text.into();
    }
    let path =
        std::env::temp_dir().join(format!("wxele-xls-zero-width-{}.xls", std::process::id()));
    let xlsx_path = path.with_extension("xlsx");
    let roundtrip = (|| -> Result<()> {
        let mut engine = crate::layout::TextEngine::default();
        for destination in [&path, &xlsx_path, &path] {
            super::save(&mut doc, destination)?;
            doc = super::open(destination)?;
            let Content::Sheets(sheets) = &doc.content else {
                unreachable!()
            };
            assert_eq!(sheets[0].column_width(1), 0.);
            assert_eq!(sheets[0].column_width(2), 66.75);
            assert_eq!(sheets[0].column_width(3), 0.);
            let pages = crate::layout::pages(&doc, &mut engine)?;
            assert_eq!(pages.len(), 1);
            let text: String = pages[0]
                .draws
                .iter()
                .filter_map(|draw| match draw {
                    crate::layout::Draw::Glyph(glyph) => Some(glyph.unicode.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(text, "VISIBLE");
        }
        Ok(())
    })();
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(xlsx_path);
    roundtrip.unwrap();
}

#[test]
fn xls_column_format_limit_preserves_the_last_column_and_the_original_file() {
    use crate::model::{Content, Document, Kind};

    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0]
        .widths
        .extend((1..=256).map(|col| (col, if col % 2 == 0 { 60. } else { 30. })));
    // Two adjacent equal columns share a record, so the final column fits within the limit.
    sheets[0].widths.insert(255, 60.);
    let path =
        std::env::temp_dir().join(format!("wxele-xls-column-limit-{}.xls", std::process::id()));
    let check = (|| -> Result<()> {
        super::legacy::write_xls(&mut doc, &path)?;
        let original = std::fs::read(&path).map_err(|e| e.to_string())?;
        let reopened = super::legacy::read_xls(&path)?;
        let Content::Sheets(sheets) = &reopened.content else {
            unreachable!()
        };
        assert!((sheets[0].stored_column_width(256) - 60.).abs() < 0.02);
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        sheets[0].widths.insert(255, 30.);
        let error = super::legacy::write_xls(&mut doc, &path).unwrap_err();
        assert!(error.contains("xlsx"));
        assert_eq!(std::fs::read(&path).map_err(|e| e.to_string())?, original);
        let converted = super::xlsx::read(super::xlsx::write(&doc)?)?;
        let Content::Sheets(sheets) = &converted.content else {
            unreachable!()
        };
        assert_eq!(sheets[0].widths.len(), 256);
        assert_eq!(sheets[0].stored_column_width(255), 30.);
        assert_eq!(sheets[0].stored_column_width(256), 60.);
        Ok(())
    })();
    let _ = std::fs::remove_file(path);
    check.unwrap();
}

#[test]
fn column_outline_and_collapse_survive_xls_resave_and_xlsx_conversion() {
    use crate::model::{Content, Document, Kind};
    let mut book = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut book.content else {
        unreachable!()
    };
    sheets[0].column_outline_levels.extend([(2, 1), (3, 2)]);
    sheets[0].hidden_columns.extend([2, 3]);
    sheets[0].collapsed_columns.insert(4);
    let check = |book: &Document| {
        let Content::Sheets(sheets) = &book.content else {
            unreachable!()
        };
        let sheet = &sheets[0];
        assert_eq!(sheet.column_outline_levels, [(2, 1), (3, 2)].into());
        assert_eq!(sheet.hidden_columns, [2, 3].into());
        assert_eq!(sheet.collapsed_columns, [4].into());
    };
    let path =
        std::env::temp_dir().join(format!("wxele-column-outlines-{}.xls", std::process::id()));
    for _ in 0..2 {
        super::legacy::write_xls(&mut book, &path).unwrap();
        book = super::legacy::read_xls(&path).unwrap();
        check(&book);
    }
    std::fs::remove_file(path).unwrap();
    let converted = super::xlsx::write(&book).unwrap();
    check(&super::xlsx::read(converted).unwrap());
}
