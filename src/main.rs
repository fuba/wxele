#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use std::path::Path;
mod demo_namespaces;
mod demo_pdf_unicode;
mod demo_slide_sizes;
mod demo_word_headers;
use wxele::{
    app::{App, UiScale},
    formats,
    layout::{self, TextEngine},
    model::*,
    pdf,
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().collect::<Vec<_>>();
    if args.get(1).is_some_and(|s| s == "--portable-fonts") {
        args.remove(1);
        wxele::font_assets::use_portable_fonts()?;
    }
    if args.get(1).is_some_and(|s| s == "--demo-dir") {
        let dir = std::path::PathBuf::from(args.get(2).ok_or("--demo-dir requires a directory")?);
        // The debug build keeps many document fixtures live in the demo generator.
        let worker = std::thread::Builder::new()
            .name("wxele-demo".into())
            .stack_size(16 * 1024 * 1024)
            .spawn(move || demos(&dir))?;
        worker
            .join()
            .map_err(|_| std::io::Error::other("Demo generation panicked"))?
            .map_err(std::io::Error::other)?;
        return Ok(());
    }
    if args.get(1).is_some_and(|s| s == "--inspect") {
        let doc = formats::open(Path::new(args.get(2).ok_or("input required")?))
            .map_err(std::io::Error::other)?;
        println!("{}", serde_json::to_string_pretty(&doc)?);
        return Ok(());
    }
    let verify_printer = args.get(1).is_some_and(|s| s == "--verify-printer-pdf");
    #[cfg(not(windows))]
    if verify_printer {
        return Err("--verify-printer-pdf は Windows でのみ使用できます".into());
    }
    let print_cups = args.get(1).is_some_and(|s| s == "--print-cups");
    if args
        .get(1)
        .is_some_and(|s| s == "--export" || s == "--export-print" || s == "--render")
        || verify_printer
        || print_cups
    {
        #[cfg(windows)]
        if print_cups {
            return Err("--print-cups は Linux と macOS で使用できます".into());
        }
        let input = args.get(2).ok_or("input required")?;
        let output = args.get(3).ok_or("output required")?;
        if !print_cups {
            let input_file = same_file::Handle::from_path(input)?;
            match same_file::Handle::from_path(output) {
                Ok(output_file) if input_file == output_file => {
                    return Err("出力先には元の文書と別のファイルを指定してください".into());
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        let mut doc = formats::open(Path::new(input)).map_err(std::io::Error::other)?;
        let mut locale = None;
        let mut sheet: Option<&str> = None;
        let mut included_sheets = Vec::new();
        let mut selection: Option<&str> = None;
        let mut selection_scale: Option<&str> = None;
        let mut repeat_rows: Option<&str> = None;
        let mut repeat_columns: Option<&str> = None;
        let mut chart: Option<(&str, bool)> = None;
        let mut page_range: Option<&str> = None;
        let mut render_page = None;
        let mut copies: Option<&str> = None;
        let mut saved_show = false;
        let mut show_name = None;
        let mut include_hidden_slides = false;
        let mut ignore_print_area = false;
        let mut render_print_layout = false;
        let mut at = 4;
        while at < args.len() {
            if args[at] == "--print-layout" && args[1] == "--render" {
                if std::mem::replace(&mut render_print_layout, true) {
                    return Err("--print-layout を重複指定しています".into());
                }
                at += 1;
                continue;
            }
            if args[at] == "--ignore-print-area" {
                if std::mem::replace(&mut ignore_print_area, true) {
                    return Err("--ignore-print-area を重複指定しています".into());
                }
                at += 1;
                continue;
            }
            if args[at] == "--saved-show" {
                if std::mem::replace(&mut saved_show, true) {
                    return Err("保存済みショーを重複指定しています".into());
                }
                at += 1;
                continue;
            }
            if args[at] == "--include-hidden-slides" {
                if std::mem::replace(&mut include_hidden_slides, true) {
                    return Err("非表示スライドを重複指定しています".into());
                }
                at += 1;
                continue;
            }
            if matches!(args[at].as_str(), "--chart" | "--grouped-chart") {
                let value = args.get(at + 1).ok_or("グラフ番号を指定してください")?;
                if chart
                    .replace((value.as_str(), args[at] == "--grouped-chart"))
                    .is_some()
                {
                    return Err("グラフを重複指定しています".into());
                }
                at += 2;
                continue;
            }
            if args[at] == "--include-sheet" {
                let name = args
                    .get(at + 1)
                    .ok_or("--include-sheet にシート名を指定してください")?
                    .as_str();
                if !included_sheets.contains(&name) {
                    included_sheets.push(name);
                }
                at += 2;
                continue;
            }
            let slot = match args[at].as_str() {
                "--show" => &mut show_name,
                "--copies" if print_cups || verify_printer => &mut copies,
                "--sheet" => &mut sheet,
                "--selection" => &mut selection,
                "--selection-scale" => &mut selection_scale,
                "--selection-repeat-rows" => &mut repeat_rows,
                "--selection-repeat-columns" => &mut repeat_columns,
                "--locale" => &mut locale,
                "--page" if args[1] == "--render" => &mut render_page,
                "--pages"
                    if verify_printer
                        || print_cups
                        || matches!(args[1].as_str(), "--export" | "--export-print") =>
                {
                    &mut page_range
                }
                _ => return Err(format!("未対応の出力オプション: {}", args[at]).into()),
            };
            let value = args.get(at + 1).ok_or("出力オプションの値がありません")?;
            if slot.replace(value.as_str()).is_some() {
                return Err("出力オプションを重複指定しています".into());
            }
            at += 2;
        }
        if saved_show && show_name.is_some() {
            return Err("--saved-show と --show は同時に指定できません".into());
        }
        if selection_scale.is_some() && selection.is_none() {
            return Err("--selection-scale には --selection が必要です".into());
        }
        if selection.is_none() && (repeat_rows.is_some() || repeat_columns.is_some()) {
            return Err("選択範囲の見出し指定には --selection が必要です".into());
        }
        let repeat_count = |input: Option<&str>| {
            input.unwrap_or("0").parse::<u8>().ok().filter(|&n| n <= 5)
                .ok_or("選択範囲の繰り返し行・列は0から5で指定してください")
        };
        let mut sheet_indices = Vec::new();
        let mut selected_areas = Vec::new();
        let scope = if !included_sheets.is_empty() {
            if sheet.is_some() || selection.is_some() || chart.is_some() {
                return Err(
                    "--include-sheet はシート・範囲・グラフの単独指定と併用できません".into(),
                );
            }
            let Content::Sheets(sheets) = &doc.content else {
                return Err("シート指定は表計算にだけ使えます".into());
            };
            for name in included_sheets {
                let index = sheets
                    .iter()
                    .position(|sheet| sheet.name == name)
                    .ok_or_else(|| format!("指定シート「{name}」がありません"))?;
                sheet_indices.push(index);
            }
            layout::PrintScope::Sheets(&sheet_indices)
        } else if sheet.is_some() || selection.is_some() || chart.is_some() {
            let Content::Sheets(sheets) = &doc.content else {
                return Err("シート指定は表計算にだけ使えます".into());
            };
            let index = if let Some(name) = sheet {
                sheets
                    .iter()
                    .position(|s| s.name == name)
                    .ok_or("指定シートがありません")?
            } else {
                0
            };
            if let Some((number, grouped)) = chart {
                if selection.is_some() {
                    return Err("グラフとセル範囲は同時に指定できません".into());
                }
                let chart = wxele::parse_output_index(number, usize::MAX as u64)
                    .map(|index| index as usize - 1)
                    .ok_or("グラフ番号は1以上の整数で指定してください")?;
                if grouped {
                    layout::PrintScope::GroupedChart {
                        sheet: index,
                        chart,
                    }
                } else {
                    layout::PrintScope::Chart {
                        sheet: index,
                        chart,
                    }
                }
            } else if let Some(area) = selection {
                for reference in area.split([',', '，', '、']) {
                    if selected_areas.len() == 128 {
                        return Err("印刷対象は128範囲までです".into());
                    }
                    selected_areas.push(doc.selection_bounds(reference).ok_or("選択範囲が不正です")?);
                }
                layout::PrintScope::Selections {
                    repeat: [repeat_count(repeat_rows)?, repeat_count(repeat_columns)?],
                    scale: match selection_scale {
                        None | Some("sheet") => layout::PreviewScale::Sheet,
                        Some("actual") => layout::PreviewScale::Actual,
                        Some("width") => layout::PreviewScale::Width,
                        Some("page") => layout::PreviewScale::Page,
                        Some(_) => return Err("選択倍率は sheet / actual / width / page で指定してください".into()),
                    },
                    sheet: index,
                    areas: &selected_areas,
                }
            } else {
                layout::PrintScope::Sheet(index)
            }
        } else {
            layout::PrintScope::Workbook
        };
        let mut engine = if let Some(locale) = locale {
            if !TextEngine::valid_locale(locale) {
                return Err("--locale に ja-JP などの言語タグを指定してください".into());
            }
            TextEngine::with_locale(locale.to_owned())
        } else {
            TextEngine::default()
        };
        let physical =
            args[1] == "--export-print" || verify_printer || print_cups || render_print_layout;
        if let Err(error) = formats::refresh_scheduled_pivots_for_output(&mut doc, &mut engine) {
            eprintln!("{error}");
        }
        let pages = if ignore_print_area {
            if saved_show || show_name.is_some() || include_hidden_slides {
                return Err("--ignore-print-area とスライド指定は併用できません".into());
            }
            layout::pages_ignoring_print_area(&doc, &mut engine, scope, physical)
        } else if saved_show || show_name.is_some() || include_hidden_slides {
            layout::slide_output_pages(
                &doc,
                &mut engine,
                physical,
                saved_show,
                show_name,
                include_hidden_slides,
            )
        } else if physical {
            layout::print_pages_for(&doc, &mut engine, scope)
        } else {
            layout::pages_for(&doc, &mut engine, scope)
        }
        .map_err(std::io::Error::other)?;
        let copies = copies
            .map(|value| {
                wxele::parse_output_index(value, 32767)
                    .map(|count| count as u16)
                    .ok_or("印刷部数は1〜32767で指定してください")
            })
            .transpose()?
            .or_else(|| (doc.kind() == Kind::Presentation).then_some(doc.print.copies));
        #[cfg(not(windows))]
        if print_cups {
            let status = wxele::printing::print_to_cups_status(
                &pages,
                &mut engine,
                output,
                copies,
                page_range.unwrap_or(""),
            )
            .map_err(std::io::Error::other)?;
            println!("{status}");
            return Ok(());
        }
        #[cfg(windows)]
        if verify_printer {
            let audit = wxele::printing::verify_virtual_pdf_range_with_copies(
                &pages,
                &mut engine,
                Path::new(output),
                page_range.unwrap_or(""),
                copies,
            )
            .map_err(std::io::Error::other)?;
            println!("{}", serde_json::to_string_pretty(&audit)?);
            return Ok(());
        }
        if args[1] == "--export" || args[1] == "--export-print" {
            let (count, raster) = pdf::export_page_range(
                &pages,
                &mut engine,
                Path::new(output),
                page_range.unwrap_or(""),
            )
            .map_err(std::io::Error::other)?;
            println!("{count} pages, {raster} raster pages")
        } else {
            let page_number =
                wxele::parse_output_index(render_page.unwrap_or("1"), usize::MAX as u64)
                    .ok_or("--page に1から始まるページ番号を指定してください")?
                    as usize;
            let p = pages.get(page_number - 1).ok_or_else(|| {
                format!(
                    "出力ページ {page_number} がありません（全{}ページ）",
                    pages.len()
                )
            })?;
            let (w, h, rgba) = engine.raster(p, 1.5);
            image::save_buffer(output, &rgba, w, h, image::ColorType::Rgba8)?;
        }
        return Ok(());
    }
    // Batch jobs must never fall through to GUI startup or session recovery.
    // Check only after valid commands consumed their own option values.
    if let Some(command) = args.iter().skip(1).find(|arg| matches!(
        arg.as_str(),
        "--export" | "--export-print" | "--render" | "--inspect" | "--demo-dir"
            | "--print-cups" | "--verify-printer-pdf"
    )) {
        return Err(format!(
            "{command} は先頭または --portable-fonts の直後に指定してください"
        ).into());
    }
    #[cfg(target_os = "macos")]
    let _finder_open_handler = wxele::macos_open::install();
    let capture = args.iter().any(|arg| arg == "--capture");
    if !capture && !wxele::font_assets::portable_enabled() && App::portable_preference() {
        // A missing or damaged font folder must not prevent startup.
        let _ = wxele::font_assets::use_portable_fonts();
    }
    let initial_ui_scale = if capture {
        UiScale::default()
    } else {
        UiScale::load()
    };
    // Iced scales the initial window by the application factor as well as
    // system DPI. Only the latter should affect the intended window bounds.
    let scaled_window_size = |width, height| {
        iced::Size::new(
            width / initial_ui_scale.factor(),
            height / initial_ui_scale.factor(),
        )
    };
    let min_window_size = App::MIN_WINDOW_SIZE;
    let window_size = if capture && args.iter().any(|arg| arg == "--capture-min-window") {
        min_window_size
    } else {
        scaled_window_size(1460., 940.)
    };
    let mut application =
        iced::application(move || App::boot(initial_ui_scale), App::update, App::view)
            .title(App::title)
            .scale_factor(App::ui_scale_factor)
            .subscription(App::subscription)
            .theme(iced::Theme::custom(
                "Wxele",
                iced::theme::Palette {
                    background: iced::Color::from_rgb8(242, 244, 247),
                    text: iced::Color::from_rgb8(30, 48, 58),
                    primary: iced::Color::from_rgb8(36, 101, 167),
                    success: iced::Color::from_rgb8(36, 101, 167),
                    danger: iced::Color::from_rgb8(180, 55, 60),
                    warning: iced::Color::from_rgb8(180, 125, 30),
                },
            ))
            .window(iced::window::Settings {
                size: window_size,
                min_size: Some(min_window_size),
                ..Default::default()
            })
            .exit_on_close_request(false);
    for bytes in wxele::font_assets::paths()
        .iter()
        .filter_map(|path| std::fs::read(path).ok())
    {
        application = application.font(bytes);
    }
    application.run()?;
    Ok(())
}
fn demos(dir: &Path) -> wxele::Result<()> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    formats::save(&mut wxele::monthly_sales::create(), &dir.join("売上月報.xlsx"))?;
    let mut book = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut book.content {
        let sheet = &mut s[0];
        sheet.name = "売上集計".into();
        for (r, values) in [
            ["商品", "数量", "単価", "金額"],
            ["日本語 🦀", "3", "1200", "=B2*C2"],
            ["中文 / 한국어", "5", "800", "=B3*C3"],
            ["Tiếng Việt", "2", "2500", "=B4*C4"],
            ["合計", "=SUM(B2:B4)", "", "=SUM(D2:D4)"],
        ]
        .iter()
        .enumerate()
        {
            for (c, value) in values.iter().enumerate() {
                let mut style = Style::default();
                if r == 0 || r == 4 {
                    style.bold = true;
                    style.fill = Some([220, 240, 230]);
                }
                sheet.cells.insert(
                    address(r as u32 + 1, c as u32 + 1),
                    Cell {
                        input: (*value).into(),
                        style,
                        ..Default::default()
                    },
                );
            }
        }
        sheet.widths.insert(1, 160.);
        sheet.widths.insert(2, 70.);
        sheet.widths.insert(3, 90.);
        sheet.widths.insert(4, 100.);
        sheet.print.header = "月次売上集計".into();
    }
    book.recalculate();
    formats::save(&mut book, &dir.join("売上集計.xlsx"))?;
    let mut fit_demo = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut fit_demo.content {
        let s = &mut ss[0];
        s.print.range = "A1:L60".into();
        s.print.headings = true;
        s.default_column_width = 110.;
        s.print.repeat_rows = "1:1".into();
        s.print.repeat_columns = "A:A".into();
        s.print.row_breaks = vec![10];
        s.print.column_breaks = vec![2];
        s.print.scale = 0.25;
        s.print.fit_width = true;
        for r in 1..=60 {
            for c in 1..=12 {
                let input = if r == 1 {
                    format!("項目 {c:02}")
                } else if c == 1 {
                    format!("商品 {:02}", r - 1)
                } else {
                    format!("={}*{c}", r - 1)
                };
                s.cells.insert(
                    address(r, c),
                    Cell {
                        input,
                        style: Style {
                            bold: r == 1,
                            fill: (r == 1).then_some([220, 240, 230]),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                );
            }
        }
    }
    fit_demo.recalculate();
    let mut separate_fit = fit_demo.clone();
    if let Content::Sheets(ss) = &mut separate_fit.content {
        ss[0].print.range = "A1:B5,D1:L60".into();
        ss[0].print.fit_pages = Some([1, 1]);
        ss[0].print.header = "範囲ごとに自動縮小".into();
        ss[0].print.footer = "&P / &N ページ".into();
    }
    formats::save(&mut separate_fit, &dir.join("範囲別の自動縮小.xlsx"))?;
    let mut tail = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut tail.content {
        let s = &mut ss[0];
        s.print.custom_paper = Some([300., 200.]);
        s.print.margins = Some(PageMargins {
            left: 20.,
            right: 20.,
            top: 20.,
            bottom: 20.,
            header: 3.,
            footer: 3.,
        });
        s.print.range = "A1:B9".into();
        s.print.fit_width = true;
        s.print.fit_pages = Some([1, 0]);
        s.default_row_height = 18.;
        s.default_column_width = 100.;
        s.print.header = "末尾の1行だけのページを抑制".into();
        s.print.footer = "&P / &N ページ".into();
        for r in 1..=9 {
            for c in 1..=2 {
                let input = if r == 1 {
                    if c == 1 {
                        "商品".into()
                    } else {
                        "金額".into()
                    }
                } else if c == 1 {
                    format!("商品 {:02}", r - 1)
                } else {
                    format!("={r}*100")
                };
                s.cells.insert(
                    address(r, c),
                    Cell {
                        input,
                        style: Style {
                            bold: r == 1,
                            fill: (r == 1).then_some([220, 240, 230]),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                );
            }
        }
    }
    tail.recalculate();
    formats::save(&mut tail, &dir.join("末尾ページの抑制.xlsx"))?;
    let mut legacy_print = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut legacy_print.content {
        let s = &mut ss[0];
        s.name = "旧形式の印刷".into();
        s.print.paper = "A5".into();
        s.print.landscape = true;
        s.print.margin = 24.;
        s.print.header = "&L旧形式の印刷設定 🦀&R&P/&N".into();
        s.print.footer = "&C日本語 中文 한국어 Tiếng Việt".into();
        s.print.center_horizontal = true;
        s.print.headings = true;
        s.print.first_page_number = Some(7);
        s.print.fit_width = true;
        s.print.fit_pages = Some([1, 1]);
        for (r, text) in ["日本語", "中文", "한국어", "Tiếng Việt", "Unicode 🦀"]
            .iter()
            .enumerate()
        {
            s.cells.insert(
                address(r as u32 + 1, 1),
                Cell {
                    input: text.to_string(),
                    ..Default::default()
                },
            );
            s.cells.insert(
                address(r as u32 + 1, 2),
                Cell {
                    input: ((r + 1) * 100).to_string(),
                    ..Default::default()
                },
            );
        }
    }
    formats::save(&mut legacy_print, &dir.join("旧形式の印刷設定.xls"))?;
    let mut legacy_geometry = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut legacy_geometry.content {
        let s = &mut ss[0];
        s.name = "寸法と結合".into();
        s.default_column_width = 66.75;
        s.default_row_height = 20.;
        s.widths.insert(1, 87.75);
        s.widths.insert(4, 108.75);
        s.heights.insert(1, 32.5);
        s.heights.insert(12, 40.);
        s.hidden_columns.insert(4);
        s.hidden_rows.insert(9);
        s.merges.push("A1:C2".into());
        s.print.paper = "A5".into();
        s.print.landscape = true;
        s.print.margin = 24.;
        s.print.headings = true;
        s.print.fit_width = false;
        s.print.row_breaks = vec![20];
        s.print.column_breaks = vec![4];
        s.print.header = "&L旧形式の寸法・結合・改ページ&R&P/&N".into();
        s.print.footer = "&C日本語 中文 한국어 Tiếng Việt 🦀".into();
        s.cells.insert(
            "A1".into(),
            Cell {
                input: "結合された見出し 🦀".into(),
                ..Default::default()
            },
        );
        for r in 3..=40 {
            for c in 1..=8 {
                s.cells.insert(
                    address(r, c),
                    Cell {
                        input: if c == 1 {
                            format!("項目{r:02}")
                        } else {
                            (r * c).to_string()
                        },
                        ..Default::default()
                    },
                );
            }
        }
    }
    let geometry_path = dir.join("旧形式の寸法と結合.xls");
    formats::save(&mut legacy_geometry, &geometry_path)?;
    let mut converted_geometry = formats::open(&geometry_path)?;
    formats::save(
        &mut converted_geometry,
        &dir.join("旧形式からの変換-寸法と結合.xlsx"),
    )?;
    let mut legacy_values = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut legacy_values.content {
        for (r, text) in [
            (1, "TRUE"),
            (2, "FALSE"),
            (3, "#N/A"),
            (4, "'TRUE"),
            (5, "'00123"),
            (6, "'=SUM(A1:A2)"),
            (7, "''引用符"),
            (8, "'#N/A"),
        ] {
            ss[0].cells.insert(
                address(r, 1),
                Cell {
                    input: text.into(),
                    ..Default::default()
                },
            );
        }
        let long = format!("{}🦀", "文".repeat(32765));
        for r in [10, 11] {
            ss[0].cells.insert(
                address(r, 1),
                Cell {
                    input: long.clone(),
                    ..Default::default()
                },
            );
        }
    }
    formats::save(&mut legacy_values, &dir.join("旧形式の長文とセル型.xls"))?;
    for limits in [[1, 1], [2, 1], [2, 2]] {
        let mut sample = fit_demo.clone();
        if let Content::Sheets(ss) = &mut sample.content {
            ss[0].print.fit_pages = Some(limits);
            ss[0].print.header = format!("最大 横{} × 縦{} ページ", limits[0], limits[1]);
            ss[0].print.footer = "&P / &N ページ".into();
        }
        formats::save(
            &mut sample,
            &dir.join(format!("ページ数指定-{}x{}.xlsx", limits[0], limits[1])),
        )?;
    }
    for paper in ["A5", "Legal", "Tabloid"] {
        let mut sample = book.clone();
        if let Content::Sheets(ss) = &mut sample.content {
            ss[0].print.paper = paper.into();
            ss[0].print.header = format!("{paper} 用紙の確認");
        }
        formats::save(&mut sample, &dir.join(format!("用紙-{paper}.xlsx")))?;
    }
    let mut custom = book.clone();
    if let Content::Sheets(ss) = &mut custom.content {
        ss[0].print.custom_paper = Some([180.5 * 72. / 25.4, 240.25 * 72. / 25.4]);
        ss[0].print.header = "独自用紙 180.5 × 240.25 mm".into();
    }
    formats::save(&mut custom, &dir.join("独自用紙.xlsx"))?;
    let mut error_book = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut error_book.content {
        let s = &mut ss[0];
        s.print.range = "A1:C4".into();
        s.widths.insert(1, 160.);
        s.widths.insert(2, 140.);
        s.widths.insert(3, 150.);
        for (r, values) in [
            ["項目", "数式の結果", "文字列（置換しない）"],
            ["ゼロ除算", "=1/0", "=\"#DIV/0!\""],
            ["該当なし", "=NA()", "=\"#N/A\""],
            ["正常値", "123", "日本語 🦀"],
        ]
        .iter()
        .enumerate()
        {
            for (c, input) in values.iter().enumerate() {
                s.cells.insert(
                    address(r as u32 + 1, c as u32 + 1),
                    Cell {
                        input: (*input).into(),
                        style: Style {
                            color: if c == 1 && r > 0 && r < 3 {
                                [180, 30, 30]
                            } else {
                                [25, 35, 50]
                            },
                            bold: r == 0,
                            fill: (r == 0).then_some([220, 240, 230]),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                );
            }
        }
    }
    error_book.recalculate();
    for (mode, label) in [
        (PrintErrors::Displayed, "そのまま"),
        (PrintErrors::Blank, "空欄"),
        (PrintErrors::Dash, "ダッシュ"),
        (PrintErrors::NotAvailable, "NA"),
    ] {
        let mut sample = error_book.clone();
        if let Content::Sheets(ss) = &mut sample.content {
            ss[0].print.errors = mode;
            ss[0].print.header = format!("印刷時のセルエラー: {mode}");
        }
        formats::save(&mut sample, &dir.join(format!("印刷エラー-{label}.xlsx")))?;
    }
    let mut headings = book.clone();
    if let Content::Sheets(ss) = &mut headings.content {
        let p = &mut ss[0].print;
        p.headings = true;
        p.range = "A1:D5".into();
        p.fit_width = false;
        p.row_breaks = vec![3];
        p.column_breaks = vec![2];
        p.repeat_rows = "1:1".into();
        p.repeat_columns = "A:A".into();
        p.header = "行番号・列記号と繰り返し見出し".into();
        p.footer = "&P / &N ページ".into();
    }
    formats::save(&mut headings, &dir.join("行番号と列記号の印刷.xlsx"))?;
    let mut areas = book.clone();
    if let Content::Sheets(ss) = &mut areas.content {
        ss[0].print.range = "A1:B5,D1:D5".into();
        ss[0].print.repeat_columns = "A:A".into();
        ss[0].print.header = "離れた範囲を別ページへ".into();
        ss[0].print.footer = "&P / &N ページ".into();
    }
    formats::save(&mut areas, &dir.join("複数の印刷範囲.xlsx"))?;
    let mut numbered = book.clone();
    if let Content::Sheets(ss) = &mut numbered.content {
        let first = &mut ss[0];
        first.name = "5ページから".into();
        first.print.first_page_number = Some(5);
        first.print.fit_width = false;
        first.print.range = "A1:D5".into();
        first.print.row_breaks = vec![3];
        first.print.header = "&L&A&R奇数 &P".into();
        first.print.footer = "&C&P / &N ページ".into();
        first.print.header_footer_variants = Some(HeaderFooterVariants {
            different_odd_even: true,
            even_header: "&L&A&R偶数 &P".into(),
            even_footer: "&C&P / &N ページ".into(),
            ..Default::default()
        });
        let mut next = first.clone();
        next.source_part = None;
        next.name = "自動で7ページから".into();
        next.print.first_page_number = None;
        ss.push(next);
    }
    numbered.recalculate();
    formats::save(&mut numbered, &dir.join("先頭ページ番号.xlsx"))?;
    let mut chart_book = book.clone();
    if let Content::Sheets(ss) = &mut chart_book.content {
        ss[0].print.landscape = true;
        ss[0].charts.push({
            let mut chart = Chart::new("商品別売上", "棒", "A2:D4");
            chart.anchor = Some(DrawingAnchor::OneCell {
                from: AnchorPoint {
                    row: 2,
                    column: 6,
                    x_offset: 0.,
                    y_offset: 0.,
                },
                width: 320.,
                height: 220.,
            });
            chart
        });
    }
    formats::save(&mut chart_book, &dir.join("グラフ配置.xlsx"))?;
    let mut image_book = chart_book.clone();
    let mut rgba = Vec::with_capacity(256 * 160 * 4);
    for y in 0i32..160 {
        for x in 0i32..256 {
            let color = if x < 86 {
                [30, 125, 190]
            } else if x < 172 {
                [20, 150, 120]
            } else {
                [240, 165, 50]
            };
            let outside = (x - 128).pow(2) as f32 / 128f32.powi(2)
                + (y - 80).pow(2) as f32 / 80f32.powi(2)
                > 1.;
            rgba.extend([
                color[0],
                color[1],
                color[2],
                if outside {
                    0
                } else if y > 100 {
                    128
                } else {
                    255
                },
            ]);
        }
    }
    let mut png = vec![];
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new(&mut png),
        &rgba,
        256,
        160,
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(dir.join("透過画像.png"), &png).map_err(|e| e.to_string())?;
    if let Content::Sheets(ss) = &mut image_book.content {
        ss[0].pictures.push(Picture {
            name: "透過画像".into(),
            data: png.into(),
            grayscale: None,
            bilevel_thresholds: Vec::new(),
            alpha_multipliers: Vec::new(),
            alpha_effects: Vec::new(),
            color_pipeline: None,
            anchor: DrawingAnchor::OneCell {
                from: AnchorPoint {
                    row: 8,
                    column: 1,
                    x_offset: 0.,
                    y_offset: 0.,
                },
                width: 240.,
                height: 150.,
            },
            rotation: 0.,
            crop: [0.; 4],
            flip_horizontal: false,
            flip_vertical: false,
            source_part: None,
            source_id: None,
            hidden: false,
            skip_print: false,
            z_order: 1,
        });
    }
    formats::save(&mut image_book, &dir.join("画像とグラフ.xlsx"))?;
    let mut rotated_images = image_book.clone();
    if let Content::Sheets(ss) = &mut rotated_images.content {
        ss[0].pictures[0].rotation = 33.;
        let mut second = ss[0].pictures[0].clone();
        second.source_id = None;
        second.rotation = 90.;
        second.flip_horizontal = true;
        second.name = "90度と左右反転".into();
        second.z_order = 2;
        second.anchor = DrawingAnchor::Absolute {
            x: 280.,
            y: 340.,
            width: 180.,
            height: 100.,
        };
        ss[0].pictures.push(second);
    }
    formats::save(&mut rotated_images, &dir.join("画像の回転と反転.xlsx"))?;

    let mut styled_headers = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut styled_headers.content {
        let s = &mut ss[0];
        s.name = "多言語レポート".into();
        s.cells.insert(
            "A1".into(),
            Cell {
                input: "日本語 中文 한국어 Tiếng Việt 😀".into(),
                ..Default::default()
            },
        );
        s.cells.insert(
            "A18".into(),
            Cell {
                input: "2ページ目 / 書式とページ番号".into(),
                ..Default::default()
            },
        );
        s.print.range = "A1:G34".into();
        s.print.row_breaks = vec![17];
        s.print.fit_width = false;
        let mut margins = s.print.page_margins();
        margins.top = 85.;
        margins.bottom = 70.;
        s.print.margins = Some(margins);
        s.print.header="&L&\"sans-serif,Bold\"&16日本語 中文\n&10&K008080Tiếng Việt 😀&C&12&U印刷レポート&U\n&K000000&P / &N&R&10&D &T\n&A".into();
        s.print.footer = "&L&9&K336699&S確認用&S&C&10H&Y2&YO  &X2&X  &IUnicode&I&R&F".into();
    }
    styled_headers.recalculate();
    let mut styled_headers_xls = styled_headers.clone();
    formats::save(
        &mut styled_headers,
        &dir.join("書式付きヘッダーとフッター.xlsx"),
    )?;
    formats::save(
        &mut styled_headers_xls,
        &dir.join("書式付きヘッダーとフッター.xls"),
    )?;
    let mut header_follow = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut header_follow.content {
        ss.clear();
        for (name, scale_with, align, fit) in [
            ("50% 文書追従", true, true, false),
            ("50% 固定文字", false, true, false),
            ("50% 独立余白", false, false, false),
            ("自動倍率に追従", true, true, true),
            ("先頭と偶数", true, true, false),
        ] {
            let mut sheet = Sheet::new(name);
            sheet.default_column_width = 30.;
            sheet.print.grid = true;
            sheet.print.fit_width = fit;
            sheet.print.fit_pages = Some([1, 0]);
            sheet.print.scale = if name == "先頭と偶数" { 0.8 } else { 0.5 };
            sheet.print.range = if fit {
                "A1:T10"
            } else if name == "先頭と偶数" {
                "A1:C10"
            } else {
                "A1:J10"
            }
            .into();
            let mut margins = sheet.print.page_margins();
            margins.left = 90.;
            margins.right = 36.;
            margins.top = 85.;
            margins.bottom = 70.;
            sheet.print.margins = Some(margins);
            sheet.print.header_scale_with_doc = scale_with;
            sheet.print.header_align_with_margins = align;
            sheet.print.header = "&L&20&KAA0000日本語 Tiếng Việt 😀&C&12&A&R&12&P / &N".into();
            sheet.print.footer = "&L&12&Uフッター &P / &N&U".into();
            sheet.cells.insert(
                "A1".into(),
                Cell {
                    input: format!("{name} / 한국어 中文 / 左余白90pt"),
                    ..Default::default()
                },
            );
            if name == "先頭と偶数" {
                sheet.print.column_breaks = vec![1, 2];
                sheet.print.header_footer_variants = Some(HeaderFooterVariants {
                    different_first: true,
                    different_odd_even: true,
                    first_header: "&L&20&K0000AA先頭 日本語 😀 &P / &N".into(),
                    first_footer: "先頭フッター".into(),
                    even_header: "&L&20&K008080偶数 中文 &P / &N".into(),
                    even_footer: "偶数フッター".into(),
                    ..Default::default()
                });
            }
            ss.push(sheet);
        }
    }
    header_follow.recalculate();
    let mut header_follow_xls = header_follow.clone();
    formats::save(&mut header_follow, &dir.join("ヘッダーの拡縮と余白.xlsx"))?;
    formats::save(
        &mut header_follow_xls,
        &dir.join("ヘッダーの拡縮と余白.xls"),
    )?;
    let mut print_colors = Document::new(Kind::Spreadsheet);
    if let (Content::Sheets(source), Content::Sheets(target)) =
        (&image_book.content, &mut print_colors.content)
    {
        target.clear();
        for (name, mono) in [("カラー", false), ("白黒", true), ("カラーに戻る", false)]
        {
            let mut sheet = source[0].clone();
            sheet.name = name.into();
            sheet.source_part = None;
            sheet.source_drawing_count = 0;
            sheet.source_drawings_supported = true;
            for chart in &mut sheet.charts {
                chart.id = new_chart_id();
                chart.source_part = None;
                chart.source_xml = None;
                chart.series.clear();
                chart.edits = Default::default();
            }
            for picture in &mut sheet.pictures {
                picture.source_id = None;
                picture.source_part = None;
                picture.rotation = 15.;
            }
            sheet.print.black_and_white = mono;
            sheet.print.header = "&L&K0000AAカラーと白黒 / &A&R&P / &N".into();
            sheet.print.range = "A1:K30".into();
            sheet.print.landscape = true;
            sheet.print.fit_width = true;
            let mut shape = Shape::new(
                "White text",
                "roundRect",
                DrawingAnchor::Absolute {
                    x: 350.,
                    y: 310.,
                    width: 140.,
                    height: 60.,
                },
                3,
            );
            shape.fill = Some([0, 50, 160, 255]);
            shape.text = vec![Paragraph {
                format: Default::default(),
                page_break_before: false,
                text: "白い文字 😀".into(),
                style: Style {
                    color: [255; 3],
                    size: 16.,
                    ..Default::default()
                },
            }];
            sheet.shapes.push(shape);
            target.push(sheet);
        }
    }
    print_colors.recalculate();
    formats::save(&mut print_colors, &dir.join("カラーと白黒印刷.xlsx"))?;
    let mut legacy_print = Document::new(Kind::Spreadsheet);
    if let (Content::Sheets(source), Content::Sheets(target)) =
        (&print_colors.content, &mut legacy_print.content)
    {
        target.clear();
        for sheet in source {
            let mut sheet = sheet.clone();
            sheet.source_part = None;
            sheet.charts.clear();
            sheet.pictures.clear();
            sheet.shapes.clear();
            sheet.source_drawing_count = 0;
            sheet.print.header_footer_variants = None;
            sheet.print.range = "A1:D8".into();
            target.push(sheet);
        }
    }
    legacy_print.recalculate();
    formats::save(&mut legacy_print, &dir.join("カラーと白黒印刷.xls"))?;
    let mut diagram = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut diagram.content {
        let s = &mut ss[0];
        s.name = "図形".into();
        s.print.landscape = true;
        s.print.grid = false;
        s.print.header = "図形レイアウト検証".into();
        for (i, (kind, x, y, w, h, text)) in [
            ("roundRect", 20., 30., 180., 90., "日本語 / 中文\n한국어"),
            ("rightArrow", 220., 50., 80., 45., ""),
            ("ellipse", 320., 30., 180., 90., "Tiếng Việt\nUnicode"),
            ("diamond", 60., 160., 140., 100., "判定"),
            ("triangle", 280., 160., 160., 100., "例"),
        ]
        .into_iter()
        .enumerate()
        {
            let mut shape = Shape::new(
                &format!("図形{}", i + 1),
                kind,
                DrawingAnchor::Absolute {
                    x,
                    y,
                    width: w,
                    height: h,
                },
                i as u32,
            );
            shape.text[0].text = text.into();
            shape.text[0].style.size = 14.;
            shape.text[0].style.bold = true;
            if i == 2 {
                shape.fill = Some([30, 150, 120, 180]);
            }
            s.shapes.push(shape);
        }
        let mut curve = Shape::new(
            "自由曲線",
            "rect",
            DrawingAnchor::Absolute {
                x: 40.,
                y: 300.,
                width: 440.,
                height: 100.,
            },
            5,
        );
        curve.geometry = ShapeGeometry::Custom(vec![
            PathCommand::Move([0., 1.]),
            PathCommand::Cubic([0., 0., 0.5, 0., 0.5, 0.5]),
            PathCommand::Quad([1., 0., 1., 1.]),
            PathCommand::Close,
        ]);
        curve.fill = Some([240, 165, 50, 100]);
        curve.stroke = Some(ShapeStroke {
            color: [190, 80, 20, 255],
            width: 2.,
            dash: vec![6., 4.],
            style: Default::default(),
        });
        curve.text.clear();
        s.shapes.push(curve);
    }
    formats::save(&mut diagram, &dir.join("図形レイアウト.xlsx"))?;
    let mut structural = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut structural.content {
        let s = &mut ss[0];
        s.name = "行列編集".into();
        s.default_row_height = 18.;
        s.default_column_width = 48.;
        s.widths.extend([(1, 100.), (2, 65.), (3, 65.)]);
        s.print.landscape = true;
        s.print.fit_width = false;
        s.print.range = "A1:L24".into();
        s.print.header = "行列編集：参照・配置・書式を連動".into();
        for (r, values) in [
            (1, ["項目", "売上", "費用"]),
            (2, ["日本語", "120", "80"]),
            (3, ["中文", "160", "90"]),
            (4, ["한국어", "90", "65"]),
            (5, ["Tiếng Việt", "140", "85"]),
        ] {
            for (c, value) in values.into_iter().enumerate() {
                s.cells.insert(
                    address(r, c as u32 + 1),
                    Cell {
                        input: value.into(),
                        style: Style {
                            bold: r == 1,
                            fill: (r == 1).then_some([220, 235, 250]),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                );
            }
        }
        let mut chart: Chart = serde_json::from_value(
            serde_json::json!({"title":"売上と費用", "kind":"棒", "range":"A2:B5"}),
        )
        .map_err(|e| e.to_string())?;
        chart.anchor = Some(DrawingAnchor::OneCell {
            from: AnchorPoint {
                row: 3,
                column: 5,
                x_offset: 0.,
                y_offset: 0.,
            },
            width: 330.,
            height: 200.,
        });
        chart.series = (0..2)
            .map(|i| ChartSeries {
                data_labels: None,
                error_bars: None,
                x_error_bars: None,
                trendlines: Vec::new(),
                smooth: None,
                line_style: Default::default(),
                fill_gradient: None,
                fill_outline: None,
                marker: None,
                point_markers: Default::default(),
                point_gradients: Default::default(),
                negative_fill: None,
                point_outlines: Default::default(),
                point_fills: Default::default(),
                name: ["売上", "費用"][i].into(),
                name_cell: Some(address(1, i as u32 + 2)),
                range: Some(format!("A2:{}", address(5, i as u32 + 2))),
                color: if i == 0 {
                    [20, 130, 120, 255]
                } else {
                    [68, 114, 196, 255]
                },
            })
            .collect();
        s.charts.push(chart);
        if let Content::Sheets(source) = &image_book.content {
            let mut picture = source[0].pictures[0].clone();
            picture.source_id = None;
            picture.source_part = None;
            picture.anchor = DrawingAnchor::OneCell {
                from: AnchorPoint {
                    row: 17,
                    column: 1,
                    x_offset: 0.,
                    y_offset: 0.,
                },
                width: 160.,
                height: 90.,
            };
            s.pictures.push(picture);
        }
        let mut shape = Shape::new(
            "セルに連動する図形",
            "roundRect",
            DrawingAnchor::TwoCell {
                from: AnchorPoint {
                    row: 17,
                    column: 4,
                    x_offset: 0.,
                    y_offset: 0.,
                },
                to: AnchorPoint {
                    row: 22,
                    column: 10,
                    x_offset: 0.,
                    y_offset: 0.,
                },
            },
            2,
        );
        shape.text[0].text = "セルに合わせて移動・伸縮\nUnicode 😀".into();
        s.shapes.push(shape);
    }
    formats::save(&mut structural, &dir.join("行列編集-操作前.xlsx"))?;
    wxele::sheet_edit::apply(
        &mut structural,
        0,
        wxele::sheet_edit::Axis::Row,
        wxele::sheet_edit::Action::Insert,
        3,
        1,
    )?;
    wxele::sheet_edit::apply(
        &mut structural,
        0,
        wxele::sheet_edit::Axis::Column,
        wxele::sheet_edit::Action::Insert,
        2,
        1,
    )?;
    formats::save(&mut structural, &dir.join("行列編集-挿入後.xlsx"))?;
    let mut cell_book = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut cell_book.content {
        let s = &mut ss[0];
        s.name = "セル書式".into();
        s.widths.extend([(1, 125.), (2, 145.), (3, 75.), (4, 90.)]);
        s.print.range = "A1:D9".into();
        s.print.grid = false;
        s.print.header = "セルの配置・折り返し・罫線".into();
        s.merges.push("A1:D1".into());
        for (addr, input) in [
            ("A1", "セル書式 / 日本語・中文・한국어・Tiếng Việt"),
            ("A2", "操作"),
            ("B2", "表示内容"),
            ("C2", "数値"),
            ("D2", "文字の方向"),
            ("A3", "折り返し＋自動行高"),
            (
                "B3",
                "長い文章をセル幅に合わせて折り返して表示します。日本語・中文・한국어・Tiếng Việt。",
            ),
            ("C3", "1234.5"),
            ("D3", "斜め 45度"),
            ("A4", "縮小して全体を表示"),
            ("B4", "幅に合わせて文字サイズを縮小します"),
            ("C4", "-2500.75"),
            ("D4", "逆向き45度"),
            ("A5", "中央・上下中央"),
            ("B5", "中央に配置"),
            ("C5", "0.25"),
            ("D5", "回転90度"),
            ("A6", "右揃え・インデント"),
            ("B6", "右揃え"),
            ("C6", "=SUM(C3:C4)"),
            ("D6", "積み重ね"),
            ("A7", "二重線・破線・斜線"),
            ("B7", "印刷でも罫線を表示"),
            ("C7", "'=文字列"),
        ] {
            s.cells.insert(
                addr.into(),
                Cell {
                    input: input.into(),
                    style: Style {
                        font: "Calibri".into(),
                        wrap: false,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        for c in 1..=4 {
            for r in 1..=2 {
                if let Some(cell) = s.cells.get_mut(&address(r, c)) {
                    cell.style.bold = true;
                    cell.style.fill = Some([224, 235, 248]);
                }
            }
        }
        s.cells.get_mut("A1").unwrap().style.size = 15.;
        s.cells.get_mut("B3").unwrap().style.wrap = true;
        s.cells.get_mut("B4").unwrap().style.shrink_to_fit = true;
        for addr in ["A5", "B5"] {
            let st = &mut s.cells.get_mut(addr).unwrap().style;
            st.horizontal = "center".into();
            st.vertical = "center".into();
        }
        let st = &mut s.cells.get_mut("B6").unwrap().style;
        st.horizontal = "right".into();
        st.indent = 1;
        for addr in ["C3", "C4", "C6"] {
            s.cells.get_mut(addr).unwrap().style.number_format = "#,##0.00".into();
        }
        s.cells.get_mut("C5").unwrap().style.number_format = "0%".into();
        for (addr, rotation) in [("D3", 45), ("D4", 135), ("D5", 90), ("D6", 255)] {
            let st = &mut s.cells.get_mut(addr).unwrap().style;
            st.text_rotation = rotation;
            st.horizontal = "center".into();
            st.vertical = "center".into();
        }
        for (addr, input) in [
            ("A8", "斜体・下線"),
            ("B8", "Italic Rust Tiếng Việt"),
            ("D8", "下線の回転"),
            ("A9", "二重下線・取消線"),
            ("B9", "変更前の文字列"),
        ] {
            s.cells.insert(
                addr.into(),
                Cell {
                    input: input.into(),
                    style: Style {
                        font: "Calibri".into(),
                        wrap: false,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        for addr in ["B8", "D8"] {
            let st = &mut s.cells.get_mut(addr).unwrap().style;
            st.italic = true;
            st.underline = "single".into();
        }
        let st = &mut s.cells.get_mut("B9").unwrap().style;
        st.underline = "double".into();
        st.strike = true;
        s.cells.get_mut("D8").unwrap().style.text_rotation = 45;
        wxele::cells::apply_borders(
            s,
            (1, 1, 9, 4),
            wxele::cells::BorderPreset::All,
            CellBorder {
                style: "thin".into(),
                color: [110, 130, 150],
            },
        )?;
        for c in 1..=4 {
            s.cells
                .get_mut(&address(2, c))
                .unwrap()
                .style
                .borders
                .bottom = Some(CellBorder {
                style: "double".into(),
                color: [30, 75, 120],
            });
        }
        let st = &mut s.cells.get_mut("B7").unwrap().style;
        st.borders.bottom = Some(CellBorder {
            style: "dashed".into(),
            color: [180, 60, 40],
        });
        st.borders.diagonal = Some(CellBorder {
            style: "thin".into(),
            color: [130, 130, 130],
        });
        st.borders.diagonal_up = true;
    }
    cell_book.recalculate();
    if let Content::Sheets(ss) = &mut cell_book.content {
        wxele::cells::autofit_rows(&mut ss[0], 1, 9, &mut TextEngine::default())?;
        ss[0].heights.insert(1, 29.);
        ss[0].heights.insert(5, 70.);
    }
    formats::save(&mut cell_book, &dir.join("セル書式.xlsx"))?;
    let mut conditional_book = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut conditional_book.content {
        let s = &mut ss[0];
        s.name = "条件付き書式".into();
        s.widths.extend([(1, 135.), (2, 90.), (3, 90.), (4, 140.)]);
        s.print.range = "A1:D9".into();
        s.print.grid = false;
        s.print.header = "条件付き書式 / 元の値と書式を保持".into();
        s.merges.push("A1:D1".into());
        for (addr, input) in [
            ("A1", "条件付き書式 — 値を編集すると再評価"),
            ("A2", "商品"),
            ("B2", "金額"),
            ("C2", "基準"),
            ("D2", "説明"),
        ] {
            s.cells.insert(
                addr.into(),
                Cell {
                    input: input.into(),
                    style: Style {
                        bold: true,
                        fill: Some([224, 235, 248]),
                        wrap: false,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        for (i, (name, value)) in [
            ("日本語", 30),
            ("中文", 80),
            ("한국어", 120),
            ("Tiếng Việt", -20),
            ("日本語", 200),
            ("Tiếng Việt", 80),
        ]
        .into_iter()
        .enumerate()
        {
            let r = i as u32 + 3;
            for (c, input) in [
                (1, name.to_string()),
                (2, value.to_string()),
                (3, "100".into()),
                (
                    4,
                    if value < 0 {
                        "負数：行全体を赤"
                    } else if value > 100 {
                        "100超：金額を緑"
                    } else {
                        "交互の背景・重複値"
                    }
                    .into(),
                ),
            ] {
                s.cells.insert(
                    address(r, c),
                    Cell {
                        input,
                        style: Style {
                            wrap: false,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                );
            }
        }
        s.cells.insert(
            "A9".into(),
            Cell {
                input: "B列の金額を変更して、背景・文字色の変化を確認できます。".into(),
                style: Style {
                    size: 10.,
                    wrap: false,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        s.merges.push("A9:D9".into());
        s.conditional_rules = vec![
            ConditionalRule {
                range: "A3:D8".into(),
                kind: "expression".into(),
                formulas: vec!["$B3<0".into()],
                priority: 1,
                stop_if_true: true,
                format: DifferentialStyle {
                    fill: Some([255, 220, 220]),
                    color: Some([160, 20, 20]),
                    ..Default::default()
                },
                ..Default::default()
            },
            ConditionalRule {
                range: "B3:B8".into(),
                formulas: vec!["C3".into()],
                priority: 2,
                format: DifferentialStyle {
                    fill: Some([210, 245, 220]),
                    bold: Some(true),
                    ..Default::default()
                },
                ..Default::default()
            },
            ConditionalRule {
                range: "B3:B8".into(),
                kind: "aboveAverage".into(),
                priority: 3,
                format: DifferentialStyle {
                    color: Some([30, 80, 170]),
                    underline: Some("single".into()),
                    ..Default::default()
                },
                ..Default::default()
            },
            ConditionalRule {
                range: "A3:A8".into(),
                kind: "duplicateValues".into(),
                priority: 4,
                format: DifferentialStyle {
                    bold: Some(true),
                    color: Some([140, 50, 150]),
                    ..Default::default()
                },
                ..Default::default()
            },
            ConditionalRule {
                range: "A3:D8".into(),
                kind: "expression".into(),
                formulas: vec!["MOD(ROW(),2)=1".into()],
                priority: 5,
                format: DifferentialStyle {
                    fill: Some([240, 244, 249]),
                    ..Default::default()
                },
                ..Default::default()
            },
        ];
        wxele::cells::apply_borders(
            s,
            (1, 1, 9, 4),
            wxele::cells::BorderPreset::All,
            CellBorder {
                style: "thin".into(),
                color: [165, 180, 200],
            },
        )?;
        s.heights.insert(1, 30.);
        for r in 3..=8 {
            s.heights.insert(r, 28.);
        }
    }
    formats::save(&mut conditional_book, &dir.join("条件付き書式.xlsx"))?;
    let mut moved_conditional = conditional_book.clone();
    wxele::sheet_edit::apply(
        &mut moved_conditional,
        0,
        wxele::sheet_edit::Axis::Row,
        wxele::sheet_edit::Action::Insert,
        4,
        1,
    )?;
    wxele::sheet_edit::apply(
        &mut moved_conditional,
        0,
        wxele::sheet_edit::Axis::Column,
        wxele::sheet_edit::Action::Insert,
        2,
        1,
    )?;
    if let Content::Sheets(sheets) = &mut moved_conditional.content
        && let Some(cell) = sheets[0].cells.get_mut("A10")
    {
        cell.input = "C列の金額を変更して、背景・文字色の変化を確認できます。".into();
    }
    formats::save(
        &mut moved_conditional,
        &dir.join("条件付き書式-行列挿入後.xlsx"),
    )?;
    let mut visual_book = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut visual_book.content {
        let s = &mut ss[0];
        s.name = "値の可視化".into();
        s.print.range = "A1:E8".into();
        s.print.grid = false;
        s.print.header = "カラースケールとデータバー".into();
        s.widths
            .extend([(1, 95.), (2, 95.), (3, 95.), (4, 100.), (5, 100.)]);
        s.merges.push("A1:E1".into());
        for (addr, input) in [
            ("A1", "値を色と長さで比較 — カラースケール / データバー"),
            ("A2", "項目"),
            ("B2", "2色スケール"),
            ("C2", "3色スケール"),
            ("D2", "バー＋数値"),
            ("E2", "バーのみ"),
        ] {
            s.cells.insert(
                addr.into(),
                Cell {
                    input: input.into(),
                    style: Style {
                        bold: true,
                        fill: Some([224, 235, 248]),
                        wrap: false,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        for (i, value) in [0, 10, 20, 35, 60, 100].into_iter().enumerate() {
            let r = i as u32 + 3;
            s.cells.insert(
                address(r, 1),
                Cell {
                    input: [
                        "日本語",
                        "中文",
                        "한국어",
                        "Tiếng Việt",
                        "比較対象",
                        "最大値",
                    ][i]
                        .into(),
                    ..Default::default()
                },
            );
            for c in 2..=5 {
                s.cells.insert(
                    address(r, c),
                    Cell {
                        input: value.to_string(),
                        ..Default::default()
                    },
                );
            }
            s.heights.insert(r, 32.);
        }
        let threshold = |kind: &str, value: &str| ConditionalThreshold {
            kind: kind.into(),
            value: value.into(),
        };
        s.conditional_rules = vec![
            ConditionalRule {
                kind: "colorScale".into(),
                range: "B3:B8".into(),
                color_scale: Some(ConditionalColorScale {
                    thresholds: vec![threshold("min", "0"), threshold("max", "0")],
                    colors: vec![[248, 105, 107], [99, 190, 123]],
                }),
                ..Default::default()
            },
            ConditionalRule {
                priority: 2,
                kind: "colorScale".into(),
                range: "C3:C8".into(),
                color_scale: Some(ConditionalColorScale {
                    thresholds: vec![
                        threshold("min", "0"),
                        threshold("percentile", "50"),
                        threshold("max", "0"),
                    ],
                    colors: vec![[248, 105, 107], [255, 235, 132], [99, 190, 123]],
                }),
                ..Default::default()
            },
            ConditionalRule {
                priority: 3,
                kind: "dataBar".into(),
                range: "D3:D8".into(),
                data_bar: Some(ConditionalDataBar {
                    minimum: threshold("min", "0"),
                    maximum: threshold("max", "0"),
                    color: [60, 120, 200],
                    min_length: 10,
                    max_length: 90,
                    show_value: true,
                }),
                ..Default::default()
            },
            ConditionalRule {
                priority: 4,
                kind: "dataBar".into(),
                range: "E3:E8".into(),
                data_bar: Some(ConditionalDataBar {
                    minimum: threshold("num", "0"),
                    maximum: threshold("formula", "MAX(D3:D8)"),
                    color: [75, 165, 110],
                    min_length: 0,
                    max_length: 100,
                    show_value: false,
                }),
                ..Default::default()
            },
        ];
        wxele::cells::apply_borders(
            s,
            (1, 1, 8, 5),
            wxele::cells::BorderPreset::All,
            CellBorder {
                style: "thin".into(),
                color: [165, 180, 200],
            },
        )?;
        s.heights.insert(1, 30.);
    }
    formats::save(&mut visual_book, &dir.join("条件付き書式-可視化.xlsx"))?;
    let mut statistics = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut statistics.content {
        let s = &mut ss[0];
        s.name = "統計条件".into();
        s.print.range = "A1:F8".into();
        s.print.grid = false;
        s.print.header = "平均・標準偏差条件と計算精度".into();
        for c in 1..=6 {
            s.widths.insert(c, 82.);
        }
        s.merges.push("A1:F1".into());
        s.cells.insert(
            "A1".into(),
            Cell {
                input: "平均値の境界・標準偏差・指数表記".into(),
                style: Style {
                    bold: true,
                    size: 15.,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        for (i, label) in [
            "項目",
            "元の値",
            "平均以上",
            "平均以下",
            "平均＋1σ",
            "平均−1σ",
        ]
        .into_iter()
        .enumerate()
        {
            s.cells.insert(
                address(2, i as u32 + 1),
                Cell {
                    input: label.into(),
                    style: Style {
                        bold: true,
                        fill: Some([224, 235, 248]),
                        wrap: false,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        for (i, name) in ["日本語", "中文", "한국어", "Tiếng Việt", "比較対象"]
            .into_iter()
            .enumerate()
        {
            let r = i as u32 + 3;
            s.cells.insert(
                address(r, 1),
                Cell {
                    input: name.into(),
                    ..Default::default()
                },
            );
            for c in 2..=6 {
                s.cells.insert(
                    address(r, c),
                    Cell {
                        input: i.to_string(),
                        ..Default::default()
                    },
                );
            }
            s.heights.insert(r, 28.);
        }
        for (priority, column, above, equal, std_dev, color) in [
            (1, 3, true, true, 0, [210, 245, 220]),
            (2, 4, false, true, 0, [220, 235, 250]),
            (3, 5, true, false, 1, [255, 230, 195]),
            (4, 6, false, false, 1, [255, 215, 220]),
        ] {
            s.conditional_rules.push(ConditionalRule {
                priority,
                kind: "aboveAverage".into(),
                range: format!("{}:{}", address(3, column), address(7, column)),
                above_average: above,
                equal_average: equal,
                std_dev,
                formulas: vec![],
                format: DifferentialStyle {
                    fill: Some(color),
                    bold: Some(true),
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        for (addr, input) in [
            ("A8", "計算精度"),
            ("B8", "=1/3"),
            ("C8", "=1e300"),
            ("D8", "=1e-300"),
        ] {
            s.cells.insert(
                addr.into(),
                Cell {
                    input: input.into(),
                    ..Default::default()
                },
            );
        }
        wxele::cells::apply_borders(
            s,
            (1, 1, 8, 6),
            wxele::cells::BorderPreset::All,
            CellBorder {
                style: "thin".into(),
                color: [165, 180, 200],
            },
        )?;
        s.heights.insert(1, 30.);
    }
    formats::save(&mut statistics, &dir.join("統計条件と計算精度.xlsx"))?;
    let mut border_book = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut border_book.content {
        let s = &mut ss[0];
        s.name = "条件付き罫線".into();
        s.print.range = "A1:F7".into();
        s.print.grid = false;
        s.print.header = "条件付き罫線 / 元の書式を保持".into();
        for (c, w) in [(1, 95.), (2, 65.), (3, 80.), (4, 80.), (5, 80.), (6, 80.)] {
            s.widths.insert(c, w);
        }
        s.merges.push("A1:F1".into());
        s.cells.insert(
            "A1".into(),
            Cell {
                input: "条件付き罫線 — 通常の太線より優先".into(),
                style: Style {
                    bold: true,
                    size: 15.,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        for (i, text) in [
            "項目",
            "金額",
            "条件の細線",
            "二重線の色",
            "負数：斜線",
            "負数：削除",
        ]
        .into_iter()
        .enumerate()
        {
            s.cells.insert(
                address(2, i as u32 + 1),
                Cell {
                    input: text.into(),
                    style: Style {
                        bold: true,
                        size: 10.,
                        fill: Some([224, 235, 248]),
                        wrap: false,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        for (i, (name, value)) in [
            ("日本語", 50),
            ("中文", 150),
            ("한국어", -30),
            ("Tiếng Việt", 250),
            ("比較対象", 0),
        ]
        .into_iter()
        .enumerate()
        {
            let r = i as u32 + 3;
            for (c, text) in [
                (1, name.to_string()),
                (2, value.to_string()),
                (3, "100以上".into()),
                (4, value.to_string()),
                (5, "斜線".into()),
                (6, "下罫線".into()),
            ] {
                s.cells.insert(
                    address(r, c),
                    Cell {
                        input: text,
                        style: Style {
                            wrap: false,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                );
            }
            s.heights.insert(r, 32.);
        }
        wxele::cells::apply_borders(
            s,
            (1, 1, 7, 6),
            wxele::cells::BorderPreset::All,
            CellBorder {
                style: "thin".into(),
                color: [165, 180, 200],
            },
        )?;
        for r in 3..=7 {
            s.cells.get_mut(&address(r, 2)).unwrap().style.borders.right = Some(CellBorder {
                style: "thick".into(),
                color: [30, 70, 150],
            });
            s.cells.get_mut(&address(r, 3)).unwrap().style.borders.left = Some(CellBorder {
                style: "thick".into(),
                color: [30, 70, 150],
            });
            s.cells
                .get_mut(&address(r, 4))
                .unwrap()
                .style
                .borders
                .bottom = Some(CellBorder {
                style: "double".into(),
                color: [60; 3],
            });
            s.cells
                .get_mut(&address(r, 6))
                .unwrap()
                .style
                .borders
                .bottom = Some(CellBorder {
                style: "thick".into(),
                color: [60; 3],
            });
        }
        let mut thin = DifferentialBorders::default();
        for edge in thin.sides_mut().into_iter().take(4) {
            edge.style = Some("thin".into());
            edge.color = Some([190, 35, 40]);
        }
        let mut color = DifferentialBorders::default();
        color.bottom.style = Some("double".into());
        color.bottom.color = Some([25, 140, 75]);
        let mut diagonal = DifferentialBorders::default();
        diagonal.diagonal.style = Some("dashed".into());
        diagonal.diagonal.color = Some([155, 40, 145]);
        diagonal.diagonal_up = Some(true);
        diagonal.diagonal_down = Some(true);
        let mut clear = DifferentialBorders::default();
        clear.bottom.style = Some("none".into());
        s.conditional_rules = vec![
            ConditionalRule {
                kind: "expression".into(),
                range: "A3:C7".into(),
                formulas: vec!["$B3>=100".into()],
                format: DifferentialStyle {
                    borders: thin,
                    ..Default::default()
                },
                ..Default::default()
            },
            ConditionalRule {
                priority: 2,
                kind: "expression".into(),
                range: "D3:D7".into(),
                formulas: vec!["$B3>=100".into()],
                format: DifferentialStyle {
                    borders: color,
                    ..Default::default()
                },
                ..Default::default()
            },
            ConditionalRule {
                priority: 3,
                kind: "expression".into(),
                range: "E3:E7".into(),
                formulas: vec!["$B3<0".into()],
                format: DifferentialStyle {
                    borders: diagonal,
                    ..Default::default()
                },
                ..Default::default()
            },
            ConditionalRule {
                priority: 4,
                kind: "expression".into(),
                range: "F3:F7".into(),
                formulas: vec!["$B3<0".into()],
                format: DifferentialStyle {
                    borders: clear,
                    ..Default::default()
                },
                ..Default::default()
            },
        ];
        s.heights.insert(1, 30.);
    }
    formats::save(&mut border_book, &dir.join("条件付き罫線.xlsx"))?;
    let mut overflow = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut overflow.content {
        let s = &mut ss[0];
        s.name = "文字のはみ出し".into();
        s.default_column_width = 64.;
        s.default_row_height = 30.;
        s.print.range = "A1:G12".into();
        s.print.grid = true;
        s.merges.push("A1:G1".into());
        s.cells.insert(
            "A1".into(),
            Cell {
                input: "文字のはみ出し — 画面と印刷の共通描画".into(),
                style: Style {
                    bold: true,
                    size: 16.,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        for (addr, text, align) in [
            (
                "A3",
                "左寄せ：日本語 / 中文 / 한국어 / Tiếng Việt 🦀",
                "left",
            ),
            ("G5", "右寄せ：日本語 / 中文 / 한국어 / Tiếng Việt", "right"),
            (
                "D7",
                "中央寄せ：日本語 / 中文 / 한국어 / Tiếng Việt",
                "center",
            ),
            ("A9", "空文字を返す数式も、はみ出しを止める", "left"),
            ("A11", "折り返しはセル内で表示", "left"),
        ] {
            let mut c = Cell {
                input: text.into(),
                ..Default::default()
            };
            c.style.horizontal = align.into();
            c.style.wrap = addr == "A11";
            s.cells.insert(addr.into(), c);
        }
        s.heights.insert(11, 60.);
        s.cells.insert(
            "C9".into(),
            Cell {
                input: "=\"\"".into(),
                ..Default::default()
            },
        );
        s.cells.insert(
            "E9".into(),
            Cell {
                input: "C9 は数式あり".into(),
                ..Default::default()
            },
        );
    }
    formats::save(&mut overflow, &dir.join("文字のはみ出し.xlsx"))?;
    let mut dates = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut dates.content {
        let s = &mut ss[0];
        s.name = "日付と時刻".into();
        s.widths.insert(1, 205.);
        s.widths.insert(2, 270.);
        s.default_row_height = 27.;
        s.print.range = "A1:B12".into();
        s.print.grid = false;
        for (i, (format, input)) in [
            ("yyyy/mm/dd", "=DATE(2024,1,1)"),
            ("dd/mm/yyyy", "=DATE(2024,2,29)"),
            ("d-mmm-yy", "=DATE(2024,2,29)"),
            ("yyyy\"年\"m\"月\"d\"日\" aaaa", "=DATE(2024,2,29)"),
            ("yyyy-mm-dd hh:mm:ss", "=DATE(2024,1,1)+TIME(13,5,9)"),
            ("h:mm:ss AM/PM", "=TIME(13,5,9)"),
            ("hh:mm:ss.000", "0.5000014236111111"),
            ("[h]:mm:ss", "1.5"),
            ("[mm]:ss", "1.5"),
            ("yyyy-mm-dd ddd", "60"),
        ]
        .into_iter()
        .enumerate()
        {
            let row = i as u32 + 3;
            s.cells.insert(
                address(row, 1),
                Cell {
                    input: format.into(),
                    ..Default::default()
                },
            );
            s.cells.insert(
                address(row, 2),
                Cell {
                    input: input.into(),
                    style: Style {
                        number_format: format.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        s.merges.push("A1:B1".into());
        s.cells.insert(
            "A1".into(),
            Cell {
                input: "日付と時刻 — 数式・保存・共通印刷".into(),
                style: Style {
                    bold: true,
                    size: 16.,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        s.cells.insert(
            "A2".into(),
            Cell {
                input: "表示形式".into(),
                ..Default::default()
            },
        );
        s.cells.insert(
            "B2".into(),
            Cell {
                input: "表示結果（元の数値を保持）".into(),
                ..Default::default()
            },
        );
        for r in 2..=12 {
            for c in 1..=2 {
                let cell = s.cells.get_mut(&address(r, c)).unwrap();
                cell.style.borders.bottom = Some(CellBorder {
                    style: "thin".into(),
                    color: [210, 220, 230],
                });
                if r == 2 {
                    cell.style.bold = true;
                    cell.style.fill = Some([226, 235, 247]);
                }
            }
        }
    }
    formats::save(&mut dates, &dir.join("日付と時刻.xlsx"))?;
    let mut sections = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut sections.content {
        let s = &mut ss[0];
        s.name = "表示形式のセクション".into();
        s.widths.insert(1, 170.);
        s.widths.insert(2, 305.);
        s.default_row_height = 29.;
        s.print.range = "A1:B11".into();
        s.print.grid = false;
        s.merges.push("A1:B1".into());
        s.cells.insert(
            "A1".into(),
            Cell {
                input: "表示形式 — 正数・負数・ゼロ・文字列".into(),
                style: Style {
                    bold: true,
                    size: 16.,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        for (r, label, input, format) in [
            (3, "正数", "1250.5", "#,##0.00;(#,##0.00);\"zero\""),
            (4, "負数", "-1250.5", "#,##0.00;(#,##0.00);\"zero\""),
            (5, "ゼロを記号に", "0", "0;(0);\"—\""),
            (
                6,
                "文字列に接頭辞",
                "日本語 / Tiếng Việt",
                "0;(0);\"zero\";\"項目: \"@",
            ),
            (7, "1000以上をk表示", "12500", "[>=1000]0.0,\"k\";0"),
            (8, "条件の対象外", "25", "[>=1000]0.0,\"k\";0"),
            (9, "単位を表示", "1234567", "0.0,,\" 百万\""),
            (10, "引用符内のセミコロン", "2", "0\"; 件\";(0)"),
            (11, "値123を非表示", "123", ";;;"),
        ] {
            s.cells.insert(
                address(r, 1),
                Cell {
                    input: label.into(),
                    ..Default::default()
                },
            );
            s.cells.insert(
                address(r, 2),
                Cell {
                    input: input.into(),
                    style: Style {
                        number_format: format.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
    }
    formats::save(&mut sections, &dir.join("表示形式のセクション.xlsx"))?;
    let mut colors = Document::new(Kind::Spreadsheet);
    colors.indexed_colors = wxele::number_format::default_palette();
    colors.indexed_colors[10] = [128, 0, 160];
    if let Content::Sheets(ss) = &mut colors.content {
        let s = &mut ss[0];
        s.name = "表示形式の文字色".into();
        s.widths.insert(1, 205.);
        s.widths.insert(2, 270.);
        s.default_row_height = 28.;
        s.print.range = "A1:B13".into();
        s.print.grid = false;
        s.merges.push("A1:B1".into());
        s.cells.insert(
            "A1".into(),
            Cell {
                input: "表示形式の文字色 — セクションとパレット".into(),
                style: Style {
                    bold: true,
                    size: 16.,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        for (r, label, input, format) in [
            (3, "正数：青", "1250", "[Blue]#,##0;[Red](#,##0);[Green]0"),
            (4, "負数：赤", "-1250", "[Blue]#,##0;[Red](#,##0);[Green]0"),
            (5, "ゼロ：緑", "0", "[Blue]#,##0;[Red](#,##0);[Green]0"),
            (6, "条件：100以上は赤", "150", "[Red][>=100]0;[Blue]0"),
            (7, "条件：対象外は青", "50", "[Red][>=100]0;[Blue]0"),
            (8, "色名Redは常に赤", "10", "[Red]0"),
            (9, "条件付き書式の文字色を優先", "-50", "[Red]0"),
            (10, "Color3：独自パレットで紫", "10", "[Color3]0"),
            (
                11,
                "文字列：青",
                "日本語 / Tiếng Việt",
                "0;0;0;[Blue]\"項目: \"@",
            ),
            (12, "日付：マゼンタ", "45292", "[Magenta]yyyy/mm/dd ddd"),
            (13, "白：濃い塗りの上", "123", "[White]0"),
        ] {
            s.cells.insert(
                address(r, 1),
                Cell {
                    input: label.into(),
                    ..Default::default()
                },
            );
            s.cells.insert(
                address(r, 2),
                Cell {
                    input: input.into(),
                    style: Style {
                        number_format: format.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        s.cells.get_mut("B13").unwrap().style.fill = Some([60, 65, 70]);
        s.conditional_rules.push(ConditionalRule {
            kind: "expression".into(),
            range: "B9".into(),
            formulas: vec!["TRUE".into()],
            format: DifferentialStyle {
                color: Some([0, 0, 255]),
                ..Default::default()
            },
            ..Default::default()
        });
    }
    formats::save(&mut colors, &dir.join("表示形式の文字色.xlsx"))?;
    let mut pies = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut pies.content {
        let s = &mut ss[0];
        s.name = "円とドーナツ".into();
        s.print.landscape = true;
        s.print.range = "A1:O28".into();
        s.print.grid = false;
        s.merges.push("A1:O1".into());
        s.heights.insert(1, 30.);
        s.cells.insert(
            "A1".into(),
            Cell {
                input: "円とドーナツ — 共通画面・ベクター印刷".into(),
                style: Style {
                    bold: true,
                    size: 18.,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        for (r, label, value) in [
            (3, "日本語", 40),
            (4, "中文", 30),
            (5, "한국어", 20),
            (6, "Tiếng Việt", 10),
        ] {
            s.cells.insert(
                address(r, 1),
                Cell {
                    input: label.into(),
                    ..Default::default()
                },
            );
            s.cells.insert(
                address(r, 2),
                Cell {
                    input: value.to_string(),
                    ..Default::default()
                },
            );
        }
        for (kind, x, angle, hole) in [("円", 10., 0, 50), ("ドーナツ", 370., 45, 65)] {
            s.charts.push({
                let mut chart = Chart::new(format!("{kind}グラフ"), kind, "A3:B6");
                chart.pie = PieOptions {
                    first_angle: angle,
                    hole_size: hole,
                    ..Default::default()
                };
                chart.z_order = s.next_drawing_order();
                chart.anchor = Some(DrawingAnchor::Absolute {
                    x,
                    y: 140.,
                    width: 340.,
                    height: 240.,
                });
                chart
            });
        }
    }
    formats::save(&mut pies, &dir.join("円とドーナツ.xlsx"))?;
    let mut pie_text = pies.clone();
    if let Content::Sheets(ss) = &mut pie_text.content {
        for c in &mut ss[0].charts {
            c.legend_text = Some(Style {
                font: "Arial".into(),
                size: 14.,
                bold: true,
                italic: true,
                color: [125, 35, 95],
                wrap: false,
                ..Default::default()
            });
            c.edits.legend_text = LegendTextEdits::all();
        }
    }
    formats::save(&mut pie_text, &dir.join("凡例の文字-円とドーナツ.xlsx"))?;
    let mut pie_positions = pies.clone();
    if let Content::Sheets(ss) = &mut pie_positions.content {
        for (i, chart) in ss[0].charts.iter_mut().enumerate() {
            chart.legend_position = if i == 0 {
                LegendPosition::Left
            } else {
                LegendPosition::TopRight
            };
            chart.legend_overlay = i != 0;
            chart.edits.legend_position = true;
            chart.edits.legend_overlay = true;
        }
    }
    formats::save(
        &mut pie_positions,
        &dir.join("凡例の配置-円とドーナツ.xlsx"),
    )?;
    let mut pies_without_legend = pies.clone();
    if let Content::Sheets(ss) = &mut pies_without_legend.content {
        for chart in &mut ss[0].charts {
            chart.series_legend = false;
            chart.edits.legend = true;
        }
    }
    formats::save(
        &mut pies_without_legend,
        &dir.join("凡例なし-円とドーナツ.xlsx"),
    )?;
    let mut edited = pies.clone();
    if let Content::Sheets(ss) = &mut edited.content {
        let s = &mut ss[0];
        s.cells.get_mut("A1").unwrap().input = "グラフ編集 — タイトルと元データ範囲".into();
        for (i, chart) in s.charts.iter_mut().enumerate() {
            chart.title = if i == 0 {
                "更新した円グラフ".into()
            } else {
                "更新したドーナツ\n上位3項目".into()
            };
            chart.range = "A3:B5".into();
            chart.edits = ChartEdits {
                title: true,
                range: true,
                ..Default::default()
            };
        }
    }
    formats::save(&mut edited, &dir.join("グラフ編集.xlsx"))?;
    let mut horizontal = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut horizontal.content {
        let s = &mut ss[0];
        s.name = "横棒グラフ".into();
        s.widths.insert(1, 150.);
        s.cells.insert(
            "A1".into(),
            Cell {
                input: "横棒グラフ — 正負・多言語・ベクター印刷".into(),
                style: Style {
                    size: 18.,
                    bold: true,
                    wrap: false,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        for (i, (label, value)) in [
            ("日本語", "40"),
            ("中文", "-20"),
            ("한국어", "30"),
            ("Tiếng Việt", "-10"),
            ("Unicode 🦀", "0"),
        ]
        .iter()
        .enumerate()
        {
            let r = i as u32 + 3;
            for (c, text) in [(1, *label), (2, *value)] {
                s.cells.insert(
                    address(r, c),
                    Cell {
                        input: text.into(),
                        ..Default::default()
                    },
                );
            }
        }
        s.charts.push({
            let mut chart = Chart::new(
                "正負の横棒\n日本語・CJK・ベトナム語・絵文字",
                "横棒",
                "A3:B7",
            );
            chart.id = new_chart_id();
            chart.z_order = 0;
            chart.anchor = Some(DrawingAnchor::Absolute {
                x: 12.,
                y: 175.,
                width: 600.,
                height: 320.,
            });
            chart
        });
    }
    formats::save(&mut horizontal, &dir.join("横棒グラフ.xlsx"))?;
    let mut axes_demo = horizontal.clone();
    if let Content::Sheets(ss) = &mut axes_demo.content {
        let s = &mut ss[0];
        s.cells.get_mut("A1").unwrap().input = "グラフの軸順序 — 標準と逆順".into();
        let template = s.charts[0].clone();
        s.charts.clear();
        for reversed in [false, true] {
            let mut chart = template.clone();
            chart.id = new_chart_id();
            chart.source_part = None;
            chart.source_xml = None;
            chart.edits = Default::default();
            chart.title = if reversed {
                "項目・数値とも逆順"
            } else {
                "標準の順序"
            }
            .into();
            chart.axes = ChartAxes {
                category_reversed: reversed,
                value_reversed: reversed,
            };
            chart.anchor = Some(DrawingAnchor::Absolute {
                x: if reversed { 335. } else { 12. },
                y: 175.,
                width: 310.,
                height: 270.,
            });
            s.charts.push(chart);
        }
    }
    formats::save(&mut axes_demo, &dir.join("グラフの軸順序.xlsx"))?;
    let mut scale_demo = axes_demo.clone();
    if let Content::Sheets(ss) = &mut scale_demo.content {
        let s = &mut ss[0];
        s.cells.get_mut("A1").unwrap().input = "グラフの数値軸 — 自動と固定範囲".into();
        for (i, chart) in s.charts.iter_mut().enumerate() {
            chart.axes = ChartAxes::default();
            chart.scale = if i == 0 {
                ChartScale::default()
            } else {
                ChartScale {
                    minimum: Some(-10.),
                    maximum: Some(50.),
                    log_base: None,
                }
            };
            chart.title = if i == 0 {
                "自動範囲"
            } else {
                "最小 -10・最大 50\n範囲外を切り取り"
            }
            .into();
            chart.edits.axes = true;
            chart.edits.scale = true;
            chart.edits.title = true;
        }
    }
    formats::save(&mut scale_demo, &dir.join("グラフの数値軸.xlsx"))?;
    let mut log_demo = scale_demo.clone();
    if let Content::Sheets(ss) = &mut log_demo.content {
        let s = &mut ss[0];
        s.cells.get_mut("A1").unwrap().input = "グラフの対数軸 — 線形と底10".into();
        for (i, v) in [1, 10, 100, 1000, 0].iter().enumerate() {
            s.cells.get_mut(&address(i as u32 + 3, 2)).unwrap().input = v.to_string();
        }
        for (i, chart) in s.charts.iter_mut().enumerate() {
            chart.scale = ChartScale {
                minimum: Some(if i == 0 { 0. } else { 1. }),
                maximum: Some(1000.),
                log_base: if i == 0 { None } else { Some(10.) },
            };
            chart.title = if i == 0 {
                "線形軸 0〜1000"
            } else {
                "対数軸 底10\n1・10・100・1000"
            }
            .into();
            chart.edits.scale = true;
            chart.edits.title = true;
        }
    }
    formats::save(&mut log_demo, &dir.join("グラフの対数軸.xlsx"))?;
    let mut legacy_log_demo = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(sheets) = &mut legacy_log_demo.content {
        let sheet = &mut sheets[0];
        sheet.name = "対数軸".into();
        sheet.ensure_cell(1, 1).input = "項目".into();
        sheet.ensure_cell(1, 2).input = "測定値".into();
        for (row, label, value) in [(2, "東京", "2"), (3, "大阪", "4"), (4, "京都", "8")] {
            sheet.ensure_cell(row, 1).input = label.into();
            sheet.ensure_cell(row, 2).input = value.into();
        }
        let mut chart = Chart::new("測定値 — 底2の対数軸", "棒", "A2:B4");
        chart.series_legend = false;
        chart.scale = ChartScale {
            minimum: Some(1.1),
            maximum: Some(11.5),
            log_base: Some(2.),
        };
        chart.axis_display.gridlines = true;
        chart.anchor = Some(DrawingAnchor::Absolute {
            x: 14.,
            y: 92.,
            width: 460.,
            height: 235.,
        });
        sheet.charts.push(chart);
    }
    legacy_log_demo.recalculate();
    formats::save(&mut legacy_log_demo, &dir.join("旧XLSの対数軸.xls"))?;
    let mut ticks_demo = log_demo.clone();
    if let Content::Sheets(ss) = &mut ticks_demo.content {
        let s = &mut ss[0];
        s.cells.get_mut("A1").unwrap().input = "グラフの目盛 — ラベルと主グリッド線".into();
        for (i, chart) in s.charts.iter_mut().enumerate() {
            chart.title = if i == 0 {
                "目盛・主グリッドあり"
            } else {
                "目盛・主グリッドなし"
            }
            .into();
            chart.scale = ChartScale {
                minimum: Some(0.),
                maximum: Some(1000.),
                log_base: None,
            };
            chart.axis_display = ChartAxisDisplay {
                position: AxisLabelPosition::NextTo,
                labels: i == 0,
                label_style: None,
                label_rotation: 0,
                gridlines: i == 0,
                minor_gridlines: false,
                gridline_styles: [None, None],
                title: String::new(),
                title_style: None,
                title_runs: Vec::new(),
                title_position: [None; 2],
                title_overlay: false,
                title_reference: None,
                axis_hidden: false,
                axis_line: None,
                minor_unit: None,
                display_unit: None,
                display_unit_label: None,
                display_unit_label_hidden: false,
                tick_marks: [None; 2],
                number_format: "0.0".into(),
                source_linked: false,
            };
            chart.edits.scale = true;
            chart.edits.axis_display = true;
            chart.edits.title = true;
        }
    }
    formats::save(&mut ticks_demo, &dir.join("グラフの目盛.xlsx"))?;
    let mut units_demo = ticks_demo.clone();
    if let Content::Sheets(ss) = &mut units_demo.content {
        let s = &mut ss[0];
        s.cells.get_mut("A1").unwrap().input = "グラフの主単位 — 間隔100と250".into();
        for (i, chart) in s.charts.iter_mut().enumerate() {
            let unit = if i == 0 { 100. } else { 250. };
            chart.major_unit = Some(unit);
            chart.title = format!("主単位 {unit}");
            chart.axis_display = ChartAxisDisplay::default();
            chart.edits.major_unit = true;
            chart.edits.axis_display = true;
            chart.edits.title = true;
        }
    }
    formats::save(&mut units_demo, &dir.join("グラフの主単位.xlsx"))?;
    let mut positions_demo = units_demo.clone();
    if let Content::Sheets(ss) = &mut positions_demo.content {
        let s = &mut ss[0];
        s.cells.get_mut("A1").unwrap().input = "グラフのラベル位置 — 下側と上側".into();
        for (i, chart) in s.charts.iter_mut().enumerate() {
            chart.title = if i == 0 {
                "下側にラベル"
            } else {
                "上側にラベル"
            }
            .into();
            chart.major_unit = Some(250.);
            chart.axis_display.position = if i == 0 {
                AxisLabelPosition::Low
            } else {
                AxisLabelPosition::High
            };
            chart.edits.major_unit = true;
            chart.edits.axis_display = true;
            chart.edits.title = true;
        }
    }
    formats::save(&mut positions_demo, &dir.join("グラフのラベル位置.xlsx"))?;
    let mut crossing_demo = positions_demo.clone();
    if let Content::Sheets(ss) = &mut crossing_demo.content {
        let s = &mut ss[0];
        s.cells.get_mut("A1").unwrap().input = "グラフの交差位置 — 0と500".into();
        for (i, chart) in s.charts.iter_mut().enumerate() {
            let value = if i == 0 { 0. } else { 500. };
            chart.category_crossing = ChartCrossing::Value(value);
            chart.title = format!("項目軸線の交差 {value}");
            chart.axis_display.position = AxisLabelPosition::Low;
            chart.edits.crossing = true;
            chart.edits.title = true;
            chart.edits.axis_display = true;
        }
    }
    formats::save(&mut crossing_demo, &dir.join("グラフの交差位置.xlsx"))?;
    let mut category_demo = crossing_demo.clone();
    if let Content::Sheets(ss) = &mut category_demo.content {
        let s = &mut ss[0];
        s.cells.get_mut("A1").unwrap().input = "項目ラベル — 外側と軸の隣".into();
        for (i, value) in [50, 100, 150, 200, 0].iter().enumerate() {
            s.cells.get_mut(&address(i as u32 + 3, 2)).unwrap().input = value.to_string();
        }
        for (i, chart) in s.charts.iter_mut().enumerate() {
            chart.title = if i == 0 {
                "外側の項目ラベル"
            } else {
                "軸の隣の項目ラベル"
            }
            .into();
            chart.category_crossing = ChartCrossing::Value(750.);
            chart.category_labels = CategoryLabels {
                visible: true,
                position: if i == 0 {
                    AxisLabelPosition::Low
                } else {
                    AxisLabelPosition::NextTo
                },
                ..Default::default()
            };
            chart.edits.crossing = true;
            chart.edits.category_labels = true;
            chart.edits.title = true;
        }
    }
    formats::save(&mut category_demo, &dir.join("グラフの項目ラベル.xlsx"))?;
    for kind in ["棒", "横棒", "折れ線"] {
        let mut demo = Document::new(Kind::Spreadsheet);
        if let Content::Sheets(ss) = &mut demo.content {
            let s = &mut ss[0];
            s.name = "複数系列".into();
            s.widths.insert(1, 135.);
            for (c, name) in [(2, "売上 🦀"), (3, "費用"), (4, "利益")] {
                s.cells.insert(
                    address(1, c),
                    Cell {
                        input: name.into(),
                        ..Default::default()
                    },
                );
            }
            for (i, label) in ["日本語", "中文", "한국어", "Tiếng Việt"]
                .iter()
                .enumerate()
            {
                s.cells.insert(
                    address(i as u32 + 2, 1),
                    Cell {
                        input: (*label).into(),
                        ..Default::default()
                    },
                );
            }
            for (c, values) in [
                (2, ["4", "8", "-3", "6"]),
                (3, ["1", "", "-1", "3"]),
                (4, ["3", "6", "-2", "3"]),
            ] {
                for (i, value) in values.iter().enumerate() {
                    s.cells.insert(
                        address(i as u32 + 2, c),
                        Cell {
                            input: (*value).into(),
                            ..Default::default()
                        },
                    );
                }
            }
            let mut chart: Chart = serde_json::from_value(serde_json::json!({"kind":kind,"range":"A2:B5","title":format!("複数系列 — {kind}")})).map_err(|e| e.to_string())?;
            chart.id = new_chart_id();
            chart.anchor = Some(DrawingAnchor::Absolute {
                x: 0.,
                y: 130.,
                width: 500.,
                height: 310.,
            });
            chart.series = [[200, 70, 70, 255], [68, 114, 196, 128], [30, 150, 100, 255]]
                .iter()
                .enumerate()
                .map(|(i, color)| ChartSeries {
                    data_labels: None,
                    error_bars: None,
                    x_error_bars: None,
                    trendlines: Vec::new(),
                    smooth: None,
                    line_style: Default::default(),
                    fill_gradient: None,
                    fill_outline: None,
                    marker: None,
                    point_markers: Default::default(),
                    point_gradients: Default::default(),
                    negative_fill: None,
                    point_outlines: Default::default(),
                    point_fills: Default::default(),
                    name: format!("系列{}", i + 1),
                    name_cell: Some(address(1, i as u32 + 2)),
                    range: Some(format!("A2:{}", address(5, i as u32 + 2))),
                    color: *color,
                })
                .collect();
            s.charts.push(chart);
        }
        demo.recalculate();
        formats::save(&mut demo, &dir.join(format!("複数系列-{kind}.xlsx")))?;
        let mut multi_area = demo.clone();
        if let Content::Sheets(ss) = &mut multi_area.content {
            ss[0].print.range = "A1:B20,D1:F20".into();
            ss[0].print.repeat_rows = "1:1".into();
            ss[0].print.repeat_columns = "A:A".into();
        }
        formats::save(
            &mut multi_area,
            &dir.join(format!("複数範囲のグラフ-{kind}.xlsx")),
        )?;
        let mut text_style = demo.clone();
        if let Content::Sheets(ss) = &mut text_style.content {
            let c = &mut ss[0].charts[0];
            c.legend_text = Some(Style {
                font: "Arial".into(),
                size: 16.,
                bold: true,
                italic: true,
                color: [125, 35, 95],
                wrap: false,
                ..Default::default()
            });
            c.edits.legend_text = LegendTextEdits::all();
        }
        formats::save(
            &mut text_style,
            &dir.join(format!("凡例の文字-{kind}.xlsx")),
        )?;
        let mut long_names = text_style.clone();
        if let Content::Sheets(ss) = &mut long_names.content {
            for (i, name) in [
                "国内事業の売上高・日本語 🦀",
                "海外事業の費用・中文 한국어",
                "連結営業利益・Tiếng Việt",
            ]
            .iter()
            .enumerate()
            {
                if let Some(cell) = ss[0].cells.get_mut(&address(1, i as u32 + 2)) {
                    cell.input = (*name).into();
                }
            }
        }
        long_names.recalculate();
        formats::save(&mut long_names, &dir.join(format!("長い凡例-{kind}.xlsx")))?;
        let mut columns = demo.clone();
        if let Content::Sheets(ss) = &mut columns.content {
            let c = &mut ss[0].charts[0];
            let sources = c.series.clone();
            c.series = (0..18)
                .map(|i| {
                    let mut series = sources[i % sources.len()].clone();
                    series.name = format!("部門 {:02}", i + 1);
                    series.name_cell = None;
                    series
                })
                .collect();
            c.title = format!("凡例の複数列 — {kind}");
            c.legend_position = LegendPosition::Right;
            // Rebuild the sample chart with its expanded series list.
            c.source_xml = None;
            c.source_part = None;
        }
        formats::save(&mut columns, &dir.join(format!("凡例の複数列-{kind}.xlsx")))?;
        for (position, overlay) in [
            (LegendPosition::Top, false),
            (LegendPosition::Left, false),
            (LegendPosition::Right, false),
            (LegendPosition::TopRight, true),
        ] {
            let mut placement = demo.clone();
            if let Content::Sheets(ss) = &mut placement.content {
                let c = &mut ss[0].charts[0];
                c.legend_position = position;
                c.legend_overlay = overlay;
                c.edits.legend_position = true;
                c.edits.legend_overlay = true;
            }
            formats::save(
                &mut placement,
                &dir.join(format!("凡例{position}-{kind}.xlsx")),
            )?;
        }
        let mut without_legend = demo.clone();
        if let Content::Sheets(ss) = &mut without_legend.content {
            ss[0].charts[0].series_legend = false;
            ss[0].charts[0].edits.legend = true;
        }
        formats::save(
            &mut without_legend,
            &dir.join(format!("凡例なし-{kind}.xlsx")),
        )?;
        if matches!(kind, "棒" | "横棒") {
            for (label, gap, overlap) in [("棒の間隔", 50, -50), ("棒の重なり", 150, 75)] {
                let mut spacing = demo.clone();
                if let Content::Sheets(ss) = &mut spacing.content {
                    let chart = &mut ss[0].charts[0];
                    chart.bar_layout = BarLayout {
                        gap_width: gap,
                        overlap: Some(overlap),
                    };
                    chart.edits.bar_layout = true;
                    chart.title = format!("間隔{gap}%・重なり{overlap}% — {kind}");
                    chart.edits.title = true;
                }
                formats::save(&mut spacing, &dir.join(format!("{label}-{kind}.xlsx")))?;
            }
        }
        if matches!(kind, "棒" | "横棒") {
            for grouping in [BarGrouping::Stacked, BarGrouping::PercentStacked] {
                let mut stacked = demo.clone();
                if let Content::Sheets(ss) = &mut stacked.content {
                    let chart = &mut ss[0].charts[0];
                    chart.grouping = grouping;
                    chart.edits.grouping = true;
                    chart.title = format!("{grouping} — {kind}");
                    chart.edits.title = true;
                    if grouping == BarGrouping::PercentStacked {
                        chart.axis_display.number_format = "0%".into();
                        chart.edits.axis_display = true;
                    }
                }
                formats::save(&mut stacked, &dir.join(format!("{grouping}-{kind}.xlsx")))?;
            }
        }
        let mut structure = demo.clone();
        if let Content::Sheets(ss) = &mut structure.content {
            let chart = &mut ss[0].charts[0];
            let mut added = chart.series[1].clone();
            added.name = "追加系列 🦀".into();
            added.name_cell = None;
            added.color = [120, 70, 190, 220];
            chart.series = vec![chart.series[2].clone(), chart.series[0].clone(), added];
            chart.range = chart.series[0].range.clone().unwrap();
            chart.edits.series_order = Some(vec![Some(2), Some(0), None]);
            chart.title = format!("系列の構成 — {kind}");
            chart.edits.title = true;
        }
        formats::save(&mut structure, &dir.join(format!("系列構成-{kind}.xlsx")))?;
    }
    let mut doc = Document::new(Kind::Document);
    doc.content=Content::Text(vec![Paragraph{ format: Default::default(), page_break_before: false,text:"Wxele — Rust Office".into(),style:Style{size:24.,bold:true,..Default::default()}},Paragraph{ format: Default::default(), page_break_before: false,text:"日本語・中文・한국어・Tiếng Việt・Unicode 🦀".into(),style:Style{size:14.,..Default::default()}},Paragraph{ format: Default::default(), page_break_before: false,text:"文書・表計算・スライドを、ローカルのネイティブアプリで編集します。\n印刷プレビューと PDF は共通のレイアウトを使用します。".into(),style:Style{size:12.,..Default::default()}}]);
    if let Content::Text(ps) = &mut doc.content {
        ps.push(Paragraph {
            format: Default::default(),
            page_break_before: false,
            text: "Italic Rust / Tiếng Việt — 斜体と下線".into(),
            style: Style {
                italic: true,
                underline: "single".into(),
                ..Default::default()
            },
        });
        ps.push(Paragraph {
            format: Default::default(),
            page_break_before: false,
            text: "二重下線と取り消し線".into(),
            style: Style {
                strike: true,
                underline: "double".into(),
                ..Default::default()
            },
        });
    }
    formats::save(&mut doc, &dir.join("はじめに.docx"))?;
    let mut page_breaks = Document::new(Kind::Document);
    page_breaks.content = Content::Text(vec![
        Paragraph { format: Default::default(), page_break_before: false, text: "改ページと段落".into(), style: Style { size: 24., bold: true, ..Default::default() } },
        Paragraph { format: Default::default(), page_break_before: false, text: "1ページ目：日本語 / 中文 / 한국어 / Tiếng Việt 🦀\nここは段落内の改行です。\u{c}2ページ目：段落内の明示的な改ページで開始します。\n太字・斜体・下線と Unicode を保持します。".into(), style: Style { size: 14., italic: true, underline: "single".into(), ..Default::default() } },
        Paragraph { format: Default::default(), page_break_before: true, text: "3ページ目：段落の前で改ページ".into(), style: Style { size: 20., bold: true, ..Default::default() } },
        Paragraph { format: Default::default(), page_break_before: false, text: "挿入リボンの「改ページ」と「段落の前で改ページ」で編集できます。\nプレビュー・PDF・印刷は共通のページ分割を使います。".into(), style: Style { size: 12., ..Default::default() } },
    ]);
    formats::save(&mut page_breaks, &dir.join("改ページと段落.docx"))?;
    let mut paragraph_demo = Document::new(Kind::Document);
    let mut paragraphs = Vec::new();
    for (text, alignment, before, after, line, size) in [
        (
            "段落の配置と間隔",
            ParagraphAlignment::Center,
            6.,
            18.,
            ParagraphLineSpacing::Multiple(1.),
            22.,
        ),
        (
            "左揃え：日本語 / 中文 / 한국어 / Tiếng Việt 🦀\n段落前 6 pt・段落後 12 pt・標準の行間です。",
            ParagraphAlignment::Left,
            6.,
            12.,
            ParagraphLineSpacing::Multiple(1.),
            12.,
        ),
        (
            "中央揃え\n1.5 倍の行間で配置します。",
            ParagraphAlignment::Center,
            6.,
            12.,
            ParagraphLineSpacing::Multiple(1.5),
            14.,
        ),
        (
            "右揃え\n固定 24 pt の行間です。",
            ParagraphAlignment::Right,
            6.,
            12.,
            ParagraphLineSpacing::Exact(24.),
            14.,
        ),
        (
            "両端揃えでは、折り返した行の左右を本文幅に合わせます。日本語と English words、中文、한국어、Tiếng Việt を混在させ、段落の読み書きと印刷を確認できます。最終行は通常の配置になります。",
            ParagraphAlignment::Justify,
            6.,
            12.,
            ParagraphLineSpacing::AtLeast(26.),
            12.,
        ),
    ] {
        paragraphs.push(Paragraph {
            text: text.into(),
            page_break_before: false,
            format: ParagraphFormat {
                suppress_line_numbers: false,
                table_header: None,
                table_cant_split: None,
                indent: Default::default(),
                pagination: Default::default(),
                alignment,
                before,
                after: Some(after),
                line: Some(line),
                tabs: Vec::new(),
                ..Default::default()
            },
            style: Style {
                size,
                bold: size > 20.,
                ..Default::default()
            },
        });
    }
    paragraph_demo.content = Content::Text(paragraphs);
    formats::save(&mut paragraph_demo, &dir.join("段落の配置と間隔.docx"))?;
    let styled_path = dir.join("スタイルの継承.docx");
    formats::save(&mut Document::new(Kind::Document), &styled_path)?;
    let mut styled_package = formats::Package::read(&styled_path)?;
    styled_package.parts.insert("word/styles.xml".into(), r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Yu Gothic" w:eastAsia="Yu Gothic"/><w:sz w:val="24"/><w:color w:val="243040"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="120" w:line="288" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:styleId="Normal" w:default="1"><w:name w:val="本文"/></w:style>
<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="見出し"/><w:basedOn w:val="Normal"/><w:pPr><w:jc w:val="center"/><w:spacing w:after="360"/></w:pPr><w:rPr><w:b/><w:sz w:val="48"/><w:color w:val="245B8C"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Section"><w:name w:val="節見出し"/><w:basedOn w:val="Title"/><w:pPr><w:jc w:val="left"/><w:pageBreakBefore/><w:spacing w:after="240"/></w:pPr><w:rPr><w:sz w:val="36"/></w:rPr></w:style>
<w:style w:type="character" w:styleId="Emphasis"><w:name w:val="強調"/><w:rPr><w:i/><w:color w:val="A63B35"/></w:rPr></w:style>
</w:styles>"#.as_bytes().to_vec());
    styled_package.parts.insert("word/document.xml".into(), r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
<w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>スタイルの継承</w:t></w:r></w:p>
<w:p><w:r><w:t>本文のフォント・文字サイズ・文字色・行間は、文書の既定値と本文スタイルから読み込みます。</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:rStyle w:val="Emphasis"/></w:rPr><w:t>文字スタイルで強調：日本語 / 中文 / 한국어 / Tiếng Việt 🦀</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="Section"/></w:pPr><w:r><w:t>継承した改ページと見出し</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:sz w:val="28"/></w:rPr><w:t>段落スタイルは見出しから配置や色を継承し、直接指定した文字サイズは既定値を上書きします。</w:t></w:r></w:p>
<w:sectPr/></w:body></w:document>"#.as_bytes().to_vec());
    let mut styled_relationships = styled_package.get("word/_rels/document.xml.rels")?;
    styled_relationships.push(
        formats::Element::new("Relationship")
            .with("Id", "rStyles")
            .with(
                "Type",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
            )
            .with("Target", "styles.xml"),
    );
    styled_package.put("word/_rels/document.xml.rels", &styled_relationships);
    let mut styled_types = styled_package.get("[Content_Types].xml")?;
    styled_types.push(
        formats::Element::new("Override")
            .with("PartName", "/word/styles.xml")
            .with(
                "ContentType",
                "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml",
            ),
    );
    styled_package.put("[Content_Types].xml", &styled_types);
    styled_package.write(&styled_path)?;
    let mut styled = formats::open(&styled_path)?;
    styled.set_text(
        &styled
            .text()
            .replacen("本文のフォント", "編集した本文のフォント", 1),
    );
    formats::save(&mut styled, &dir.join("スタイルの継承-本文編集.docx"))?;
    let mut themed_package = styled_package.clone();
    let themed_styles = String::from_utf8(themed_package.parts["word/styles.xml"].clone()).map_err(|e| e.to_string())?
        .replace("<w:rFonts w:ascii=\"Yu Gothic\" w:eastAsia=\"Yu Gothic\"/>", "<w:rFonts w:asciiTheme=\"minorAscii\" w:hAnsiTheme=\"minorHAnsi\" w:eastAsiaTheme=\"minorEastAsia\"/>")
        .replace("<w:color w:val=\"243040\"/>", "<w:color w:val=\"FF0000\" w:themeColor=\"text1\"/>")
        .replace("<w:rPr><w:b/>", "<w:rPr><w:rFonts w:asciiTheme=\"majorAscii\" w:hAnsiTheme=\"majorHAnsi\" w:eastAsiaTheme=\"majorEastAsia\"/><w:b/>")
        .replace("<w:color w:val=\"245B8C\"/>", "<w:color w:val=\"FF0000\" w:themeColor=\"accent1\"/>")
        .replace("<w:color w:val=\"A63B35\"/>", "<w:color w:val=\"FF0000\" w:themeColor=\"accent2\" w:themeShade=\"BF\"/>");
    themed_package
        .parts
        .insert("word/styles.xml".into(), themed_styles.into_bytes());
    let themed_text = String::from_utf8(themed_package.parts["word/document.xml"].clone()).map_err(|e| e.to_string())?
        .replace("スタイルの継承", "テーマの文字色とフォント")
        .replace("本文のフォント", "テーマの本文フォント")
        .replace("<w:sectPr/>", "<w:p><w:r><w:rPr><w:color w:val=\"FF0000\" w:themeColor=\"accent1\" w:themeTint=\"99\"/></w:rPr><w:t>明るさを補正したテーマ色：日本語・中文・한국어・Tiếng Việt 🦀</w:t></w:r></w:p><w:sectPr/>");
    themed_package
        .parts
        .insert("word/document.xml".into(), themed_text.into_bytes());
    themed_package.parts.insert("word/theme/theme1.xml".into(), r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Wxele"><a:themeElements><a:clrScheme name="Wxele"><a:dk1><a:sysClr val="windowText" lastClr="243040"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="1F497D"/></a:dk2><a:lt2><a:srgbClr val="EEECE1"/></a:lt2><a:accent1><a:srgbClr val="4F81BD"/></a:accent1><a:accent2><a:srgbClr val="C0504D"/></a:accent2><a:accent3><a:srgbClr val="9BBB59"/></a:accent3><a:accent4><a:srgbClr val="8064A2"/></a:accent4><a:accent5><a:srgbClr val="4BACC6"/></a:accent5><a:accent6><a:srgbClr val="F79646"/></a:accent6><a:hlink><a:srgbClr val="0000FF"/></a:hlink><a:folHlink><a:srgbClr val="800080"/></a:folHlink></a:clrScheme><a:fontScheme name="Wxele">
<a:majorFont><a:latin typeface="Georgia"/><a:ea typeface=""/><a:cs typeface="Arial"/><a:font script="Jpan" typeface="Yu Mincho"/><a:font script="Hans" typeface="SimSun"/><a:font script="Hant" typeface="PMingLiU"/><a:font script="Hang" typeface="Malgun Gothic"/><a:font script="Viet" typeface="Arial"/></a:majorFont>
<a:minorFont><a:latin typeface="Arial"/><a:ea typeface=""/><a:cs typeface="Arial"/><a:font script="Jpan" typeface="Yu Gothic"/><a:font script="Hans" typeface="Microsoft YaHei"/><a:font script="Hant" typeface="Microsoft JhengHei"/><a:font script="Hang" typeface="Malgun Gothic"/><a:font script="Viet" typeface="Arial"/></a:minorFont>
</a:fontScheme><a:fmtScheme name="Wxele"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="9525" cap="flat" cmpd="sng" algn="ctr"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/><a:miter lim="800000"/></a:ln><a:ln w="25400" cap="flat" cmpd="sng" algn="ctr"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/><a:miter lim="800000"/></a:ln><a:ln w="38100" cap="flat" cmpd="sng" algn="ctr"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/><a:miter lim="800000"/></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#.as_bytes().to_vec());
    themed_package.parts.insert("word/settings.xml".into(), r#"<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:themeFontLang w:val="en-US" w:eastAsia="ja-JP"/><w:clrSchemeMapping w:bg1="light1" w:t1="dark1" w:bg2="light2" w:t2="dark2"/></w:settings>"#.as_bytes().to_vec());
    let mut themed_relationships = themed_package.get("word/_rels/document.xml.rels")?;
    let mut themed_types = themed_package.get("[Content_Types].xml")?;
    for (kind, target, typ) in [
        (
            "theme",
            "theme/theme1.xml",
            "application/vnd.openxmlformats-officedocument.theme+xml",
        ),
        (
            "settings",
            "settings.xml",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml",
        ),
    ] {
        themed_relationships.push(
            formats::Element::new("Relationship")
                .with("Id", &format!("r{kind}"))
                .with(
                    "Type",
                    &format!(
                        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}"
                    ),
                )
                .with("Target", target),
        );
        themed_types.push(
            formats::Element::new("Override")
                .with("PartName", &format!("/word/{target}"))
                .with("ContentType", typ),
        );
    }
    themed_package.put("word/_rels/document.xml.rels", &themed_relationships);
    themed_package.put("[Content_Types].xml", &themed_types);
    let themed_path = dir.join("テーマの文字色とフォント.docx");
    themed_package.write(&themed_path)?;
    let mut themed = formats::open(&themed_path)?;
    themed.set_text(&themed.text().replacen(
        "テーマの本文フォント",
        "編集したテーマの本文フォント",
        1,
    ));
    formats::save(
        &mut themed,
        &dir.join("テーマの文字色とフォント-本文編集.docx"),
    )?;
    let flow_paragraph = |text: String, size: f32, bold: bool| Paragraph {
        text,
        page_break_before: false,
        style: Style {
            font: "Yu Gothic".into(),
            size,
            bold,
            ..Default::default()
        },
        format: ParagraphFormat {
            after: Some(0.),
            line: Some(ParagraphLineSpacing::Exact(20.)),
            ..Default::default()
        },
    };
    let mut flow = Document::new(Kind::Document);
    flow.print.margin = 36.;
    let mut title = flow_paragraph("段落の改ページ制御".into(), 14., true);
    title.format.pagination.keep_next = true;
    let prefix = (1..=36)
        .map(|i| format!("本文 {i:02}：印刷のページ分割を確認します。"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut heading = flow_paragraph("次の段落と分離しない見出し".into(), 14., true);
    heading.format.pagination.keep_next = true;
    heading.style.color = [35, 85, 140];
    flow.content = Content::Text(vec![title, flow_paragraph(prefix, 12., false), heading,
        flow_paragraph("見出しと本文を同じページに配置します。\n日本語 / 中文 / 한국어 / Tiếng Việt 🦀\n段落の先頭・末尾の1行だけの分離を防ぎます。".into(), 12., false)]);
    formats::save(&mut flow, &dir.join("段落の改ページ制御.docx"))?;
    let mut split_flow = flow.clone();
    if let Content::Text(p) = &mut split_flow.content {
        p[2].format.pagination.keep_next = false;
    }
    formats::save(
        &mut split_flow,
        &dir.join("段落の改ページ制御-分離を許可.docx"),
    )?;
    let mut widow = Document::new(Kind::Document);
    widow.print.margin = 36.;
    widow.content = Content::Text(vec![flow_paragraph(
        (1..=39)
            .map(|i| format!("段落の行 {i:02}：先頭・末尾の1行の分離を防ぎます。"))
            .collect::<Vec<_>>()
            .join("\n"),
        12.,
        false,
    )]);
    formats::save(&mut widow, &dir.join("段落の先頭末尾の分離防止.docx"))?;
    if let Content::Text(p) = &mut widow.content {
        p[0].format.pagination.widow_control = false;
    }
    formats::save(
        &mut widow,
        &dir.join("段落の先頭末尾の分離防止-分離を許可.docx"),
    )?;
    let mut slides = Document::new(Kind::Presentation);
    slides.content=Content::Slides(vec![Slide{background:None,inherited_background:None,hidden:false,title:"Wxele".into(),body:"Rust で作る Office ワークスペース\n日本語 / 中文 / 한국어 / Tiếng Việt".into(),notes:String::new(),legacy_body_box_starts:vec![],legacy_text_font_scales:vec![],legacy_text_underlines:Default::default(),legacy_text_emphasis:Default::default(),legacy_text_no_wrap:vec![],legacy_text_alignment:vec![],legacy_text_insets:vec![],legacy_text_rotations:vec![],legacy_text_bounds:Default::default(),legacy_body_line_flows:vec![],legacy_outline_levels:vec![],legacy_outline_bullets:vec![],legacy_text_flow:[0;2],legacy_gradient:None,legacy_shapes:vec![],legacy_ppt_id:None,source_part:None},Slide{background:None,inherited_background:None,hidden:false,title:"最初のステップ".into(),body:"セルを選び、数式バーで編集\nファイルのパスを指定して保存\n印刷プレビューから PDF 出力".into(),notes:String::new(),legacy_body_box_starts:vec![],legacy_text_font_scales:vec![],legacy_text_underlines:Default::default(),legacy_text_emphasis:Default::default(),legacy_text_no_wrap:vec![],legacy_text_alignment:vec![],legacy_text_insets:vec![],legacy_text_rotations:vec![],legacy_text_bounds:Default::default(),legacy_body_line_flows:vec![],legacy_outline_levels:vec![],legacy_outline_bullets:vec![],legacy_text_flow:[0;2],legacy_gradient:None,legacy_shapes:vec![],legacy_ppt_id:None,source_part:None}]);
    formats::save(&mut slides, &dir.join("紹介.pptx"))?;
    let mut sorted_demo = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut sorted_demo.content {
        let sheet = &mut ss[0];
        sheet.name = "並べ替え".into();
        sheet.print.range = "A1:D6".into();
        sheet
            .widths
            .extend([(1, 180.), (2, 100.), (3, 130.), (4, 210.)]);
        sheet.default_row_height = 30.;
        for (i, row) in [
            ["商品", "数量", "金額", "説明"],
            ["日本語 🦀", "3", "=B2*1200", "元の行: 2"],
            ["中文 / 한국어", "5", "=B3*800", "元の行: 3"],
            ["Tiếng Việt", "2", "=B4*1000", "元の行: 4"],
            ["同額の別商品", "2", "=B5*1000", "同額は元の順序を保持"],
            ["空欄は最後", "", "", "金額の空欄は末尾へ"],
        ]
        .into_iter()
        .enumerate()
        {
            for (j, input) in row.into_iter().enumerate() {
                sheet.cells.insert(
                    address(i as u32 + 1, j as u32 + 1),
                    Cell {
                        input: input.into(),
                        style: Style {
                            bold: i == 0,
                            fill: Some(if i == 0 {
                                [205, 220, 240]
                            } else if i == 1 {
                                [255, 235, 190]
                            } else {
                                [240, 245, 250]
                            }),
                            ..Cell::default().style
                        },
                        ..Default::default()
                    },
                );
            }
        }
        sheet.conditional_rules.push(ConditionalRule {
            range: "C2:C6".into(),
            kind: "cellIs".into(),
            operator: "greaterThan".into(),
            formulas: vec!["3000".into()],
            priority: 1,
            format: DifferentialStyle {
                color: Some([180, 35, 35]),
                ..Default::default()
            },
            ..Default::default()
        });
    }
    formats::save(&mut sorted_demo, &dir.join("並べ替え-元データ.xlsx"))?;
    wxele::sheet_clipboard::sorting::apply(
        &mut sorted_demo,
        0,
        (1, 1, 6, 4),
        wxele::sheet_clipboard::sorting::Options {
            column: 3,
            ascending: true,
            header: true,
        },
    )?;
    formats::save(&mut sorted_demo, &dir.join("並べ替え-金額昇順.xlsx"))?;
    let mut legacy_formulas = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut legacy_formulas.content {
        let sheet = &mut ss[0];
        sheet.name = "数式とUnicode".into();
        sheet
            .widths
            .extend([(1, 180.), (2, 100.), (3, 100.), (4, 130.)]);
        sheet.default_row_height = 28.;
        for (i, row) in [
            ["商品", "数量", "単価", "金額"],
            ["日本語 🦀", "3", "1200", "=B2*C2"],
            ["中文 / 한국어", "5", "800", "=B3*C3"],
            ["Tiếng Việt", "2", "2500", "=B4*C4"],
            ["合計", "=SUM(B2:B4)", "", "=SUM(D2:D4)"],
            ["判定", "", "", "=IF(D5>10000,\"目標達成\",\"集計中\")"],
            ["別シート参照", "", "", "='基準 '' 😀'!$A$1"],
        ]
        .into_iter()
        .enumerate()
        {
            for (j, input) in row.into_iter().enumerate() {
                sheet.cells.insert(
                    address(i as u32 + 1, j as u32 + 1),
                    Cell {
                        input: input.into(),
                        style: Style {
                            bold: i == 0 || i == 4,
                            ..Cell::default().style
                        },
                        ..Default::default()
                    },
                );
            }
        }
        let mut second = Sheet::new("基準 ' 😀");
        second.cells.insert(
            "A1".into(),
            Cell {
                input: "10000".into(),
                ..Default::default()
            },
        );
        ss.push(second);
    }
    formats::save(&mut legacy_formulas, &dir.join("数式とUnicode.xls"))?;
    let mut legacy_print = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut legacy_print.content {
        let sheet = &mut ss[0];
        sheet.name = "見出し, O'Brien 😀".into();
        sheet.print.range = "A1:E4".into();
        sheet.print.fit_width = false;
        sheet.print.repeat_rows = "1:1".into();
        sheet.print.repeat_columns = "A:A".into();
        sheet.print.row_breaks = vec![2];
        for c in 1..=5 {
            sheet.widths.insert(c, 179.994_14);
            for r in 1..=4 {
                sheet.cells.insert(
                    address(r, c),
                    Cell {
                        input: if r == 1 {
                            format!("見出し {}", 2021 + c)
                        } else if c == 1 {
                            ["日本語 🦀", "中文 / 한국어", "Tiếng Việt"][(r - 2) as usize].into()
                        } else {
                            format!("{}", r * c * 100)
                        },
                        style: Style {
                            bold: r == 1 || c == 1,
                            ..Cell::default().style
                        },
                        ..Default::default()
                    },
                );
            }
        }
        sheet.cells.insert(
            "G10".into(),
            Cell {
                input: "印刷範囲外のセル".into(),
                ..Default::default()
            },
        );
    }
    formats::save(&mut legacy_print, &dir.join("旧xls-印刷範囲と繰り返し.xls"))?;
    let mut rename_demo = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut rename_demo.content {
        let data = &mut ss[0];
        data.name = "元データ".into();
        data.print.range = "A1:F17".into();
        data.widths.extend([(1, 170.), (2, 100.)]);
        for (i, (name, value)) in [
            ("商品", "金額"),
            ("日本語 😀", "1200"),
            ("中文 / 한국어", "800"),
            ("Tiếng Việt", "1500"),
        ]
        .into_iter()
        .enumerate()
        {
            for (c, input) in [(1, name), (2, value)] {
                data.cells.insert(
                    address(i as u32 + 1, c),
                    Cell {
                        input: input.into(),
                        style: Style {
                            bold: i == 0,
                            ..Cell::default().style
                        },
                        ..Default::default()
                    },
                );
            }
        }
        data.conditional_rules.push(ConditionalRule {
            range: "B2:B4".into(),
            kind: "expression".into(),
            formulas: vec!["'元データ'!B2>1000".into()],
            format: DifferentialStyle {
                fill: Some([210, 240, 220]),
                ..Default::default()
            },
            ..Default::default()
        });
        let mut chart: Chart = serde_json::from_value(
            serde_json::json!({"title":"変更前の売上","kind":"棒","range":"A2:B4"}),
        )
        .map_err(|e| e.to_string())?;
        chart.anchor = Some(DrawingAnchor::OneCell {
            from: AnchorPoint {
                row: 6,
                column: 1,
                x_offset: 0.,
                y_offset: 0.,
            },
            width: 450.,
            height: 180.,
        });
        data.charts.push(chart);
        let mut summary = Sheet::new("集計");
        summary.print.range = "A1:D6".into();
        summary.widths.extend([(1, 180.), (2, 140.), (3, 180.)]);
        for (a, input) in [
            ("A1", "シート名変更の検証"),
            ("A2", "合計"),
            ("B2", "=SUM('元データ'!B2:B4)"),
            ("A3", "文字列は保持"),
            ("B3", "=\"元データ!B2\""),
        ] {
            summary.cells.insert(
                a.into(),
                Cell {
                    input: input.into(),
                    ..Default::default()
                },
            );
        }
        ss.push(summary);
    }
    formats::save(&mut rename_demo, &dir.join("シート名変更-変更前.xlsx"))?;
    if let Content::Sheets(ss) = &mut rename_demo.content {
        ss[0].charts[0].title = "参照更新後の売上".into();
        ss[0].charts[0].edits.title = true;
    }
    wxele::sheet_rename::apply(&mut rename_demo, 0, "売上 ' 😀")?;
    formats::save(&mut rename_demo, &dir.join("シート名変更-参照更新後.xlsx"))?;
    let mut order_demo = rename_demo.clone();
    if let Content::Sheets(ss) = &mut order_demo.content {
        ss[1].cells.get_mut("A1").unwrap().input = "シート移動後も参照を保持".into();
    }
    formats::save(&mut order_demo, &dir.join("シート移動-移動前.xlsx"))?;
    if let Content::Sheets(ss) = &mut order_demo.content {
        ss[0].charts[0].title = "移動後の売上 😀".into();
        ss[0].charts[0].edits.title = true;
    }
    wxele::sheet_order::apply(&mut order_demo, 0, 1)?;
    formats::save(&mut order_demo, &dir.join("シート移動-移動後.xlsx"))?;
    let mut auto_demo = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut auto_demo.content {
        let s = &mut ss[0];
        s.name = "列幅と行高".into();
        s.print.range = "A1:D3".into();
        s.widths.extend([(1, 40.), (2, 30.), (3, 12.), (4, 40.)]);
        for (addr, input) in [
            ("A1", "商品名 / Unicode"),
            ("B1", "金額"),
            ("C1", "絵文字"),
            ("D1", "複数行"),
            ("A2", "日本語 中文 한국어 Tiếng Việt"),
            ("B2", "1234.5"),
            ("C2", "👩‍👩‍👧‍👦👩‍👩‍👧‍👦"),
            ("D2", "日本語\nTiếng Việt 😀"),
            ("A3", "日本語と絵文字 😀"),
            ("B3", "=SUM(B2,123.45)"),
            ("C3", "😀😀"),
            ("D3", "折り返し文字の行高を調整"),
        ] {
            s.cells.insert(
                addr.into(),
                Cell {
                    input: input.into(),
                    style: Style {
                        bold: addr.ends_with('1'),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        for addr in ["B2", "B3"] {
            s.cells.get_mut(addr).unwrap().style.number_format = "#,##0.00".into();
        }
        for addr in ["C2", "C3"] {
            s.cells.get_mut(addr).unwrap().style.text_rotation = 255;
        }
    }
    auto_demo.recalculate();
    formats::save(&mut auto_demo, &dir.join("列幅と行高-調整前.xlsx"))?;
    if let Content::Sheets(ss) = &mut auto_demo.content {
        let mut engine = TextEngine::default();
        wxele::cells::autofit_columns(&mut ss[0], 1, 4, &mut engine)?;
        wxele::cells::autofit_rows(&mut ss[0], 1, 3, &mut engine)?;
    }
    formats::save(&mut auto_demo, &dir.join("列幅と行高-調整後.xlsx"))?;
    let mut visibility_demo = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut visibility_demo.content {
        ss[0].name = "計算用 😀".into();
        for (addr, input) in [
            ("A1", "商品"),
            ("B1", "金額"),
            ("A2", "日本語 😀"),
            ("B2", "1200"),
            ("A3", "中文 / 한국어"),
            ("B3", "800"),
            ("A4", "Tiếng Việt"),
            ("B4", "1500"),
        ] {
            ss[0].cells.insert(
                addr.into(),
                Cell {
                    input: input.into(),
                    ..Default::default()
                },
            );
        }
        let mut report = Sheet::new("公開用");
        for (addr, input) in [
            ("A1", "非表示シートも計算に使用"),
            ("A2", "売上合計"),
            ("B2", "=SUM('計算用 😀'!B2:B4)"),
            ("A3", "補助データ"),
            ("B3", "='補助'!A1"),
        ] {
            report.cells.insert(
                addr.into(),
                Cell {
                    input: input.into(),
                    ..Default::default()
                },
            );
        }
        let mut support = Sheet::new("補助");
        support.cells.insert(
            "A1".into(),
            Cell {
                input: "5".into(),
                ..Default::default()
            },
        );
        ss.push(report);
        ss.push(support);
        for sheet in ss {
            sheet.print.range = "A1:C5".into();
            sheet.widths.extend([(1, 170.), (2, 100.), (3, 70.)]);
        }
    }
    visibility_demo.recalculate();
    wxele::sheet_visibility::apply(&mut visibility_demo, 0, SheetVisibility::Hidden)?;
    wxele::sheet_visibility::apply(&mut visibility_demo, 2, SheetVisibility::VeryHidden)?;
    let mut legacy_visibility = visibility_demo.clone();
    formats::save(&mut legacy_visibility, &dir.join("シートの表示状態.xls"))?;
    formats::save(&mut visibility_demo, &dir.join("シートの表示状態.xlsx"))?;
    let mut scope_demo = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut scope_demo.content {
        ss[0].name = "帳票".into();
        for (addr, input) in [
            ("A1", "印刷対象の検証"),
            ("A2", "日本語 😀"),
            ("B2", "=SUM('計算'!A1:A3)"),
            ("A3", "中文 / 한국어"),
            ("B3", "Tiếng Việt"),
            ("A5", "選択範囲に含めない注記"),
        ] {
            ss[0].cells.insert(
                addr.into(),
                Cell {
                    input: input.into(),
                    ..Default::default()
                },
            );
        }
        let mut other = Sheet::new("別紙");
        other.cells.insert(
            "A1".into(),
            Cell {
                input: "ブック全体で出力する別紙".into(),
                ..Default::default()
            },
        );
        ss.push(other);
        let mut data = Sheet::new("計算");
        data.visibility = SheetVisibility::Hidden;
        for (a, v) in [("A1", "1200"), ("A2", "800"), ("A3", "1500")] {
            data.cells.insert(
                a.into(),
                Cell {
                    input: v.into(),
                    ..Default::default()
                },
            );
        }
        ss.push(data);
        for s in ss {
            s.print.range = "A1:C6".into();
            s.print.footer = "ページ &P / &N".into();
            s.widths.extend([(1, 170.), (2, 110.), (3, 80.)]);
        }
    }
    scope_demo.recalculate();
    formats::save(&mut scope_demo, &dir.join("印刷対象の指定.xlsx"))?;
    let mut printer_demo = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut printer_demo.content {
        ss[0].name = "A4縦".into();
        let mut letter = Sheet::new("Letter横");
        letter.print.paper = "Letter".into();
        letter.print.landscape = true;
        ss.push(letter);
        for sheet in ss {
            sheet.print.fit_width = false;
            sheet.print.scale = 1.;
            sheet.print.grid = false;
            sheet.print.range = "A1:D8".into();
            sheet.print.footer = "&A / &P / &N".into();
            sheet.widths.insert(1, 210.);
            for (a, input) in [
                ("A1", format!("{} / 実寸印刷", sheet.name)),
                ("A2", "日本語 中文 한국어 Tiếng Việt 😀".into()),
                ("A3", "左余白36pt / 赤いバー72pt×12pt".into()),
            ] {
                sheet.cells.insert(
                    a.into(),
                    Cell {
                        input,
                        ..Default::default()
                    },
                );
            }
            let mut bar = Shape::new(
                "1インチ測定バー",
                "rect",
                DrawingAnchor::OneCell {
                    from: AnchorPoint {
                        row: 6,
                        column: 1,
                        x_offset: 0.,
                        y_offset: 0.,
                    },
                    width: 72.,
                    height: 12.,
                },
                1,
            );
            bar.fill = Some([220, 20, 40, 255]);
            bar.stroke = None;
            bar.text.clear();
            sheet.shapes.push(bar);
        }
    }
    printer_demo.recalculate();
    formats::save(&mut printer_demo, &dir.join("実寸印刷と用紙混在.xlsx"))?;
    let mut rotation_demo = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(ss) = &mut rotation_demo.content {
        let s = &mut ss[0];
        s.name = "回転と反転".into();
        s.default_column_width = 50.;
        s.print.range = "A1:J30".into();
        s.print.grid = false;
        s.cells.insert(
            "A1".into(),
            Cell {
                input: "図形の回転と反転 / Unicode".into(),
                ..Default::default()
            },
        );
        for (name, preset, x, y, w, h, angle, flip_h, flip_v, text) in [
            (
                "回転33度",
                "roundRect",
                80.,
                100.,
                220.,
                80.,
                33.,
                false,
                false,
                "日本語 中文 한국어\nTiếng Việt 😀",
            ),
            (
                "左右反転",
                "rtTriangle",
                80.,
                330.,
                180.,
                100.,
                0.,
                true,
                false,
                "左右反転\n文字はそのまま",
            ),
            (
                "矢印の回転",
                "rightArrow",
                310.,
                285.,
                160.,
                70.,
                335.,
                false,
                true,
                "回転 -25°",
            ),
        ] {
            let mut shape = Shape::new(
                name,
                preset,
                DrawingAnchor::Absolute {
                    x,
                    y,
                    width: w,
                    height: h,
                },
                s.next_drawing_order(),
            );
            shape.rotation = angle;
            shape.flip_horizontal = flip_h;
            shape.flip_vertical = flip_v;
            shape.text = vec![Paragraph {
                format: Default::default(),
                page_break_before: false,
                text: text.into(),
                style: Style {
                    size: 14.,
                    wrap: true,
                    ..Default::default()
                },
            }];
            shape.alignment = "center".into();
            shape.vertical_alignment = "center".into();
            s.shapes.push(shape);
        }
    }
    rotation_demo.recalculate();
    formats::save(&mut rotation_demo, &dir.join("図形の回転と反転.xlsx"))?;
    let mut indents = Document::new(Kind::Document);
    indents.print.margin = 54.;
    indents.content = Content::Text(
        [(0., 0.), (36., 0.), (36., 72.), (-18., 36.)]
            .into_iter()
            .map(|(left, right)| Paragraph {
                text: format!(
                    "左 {left} pt / 右 {right} pt：日本語・中文・한국어・Tiếng Việt 🦀。{}",
                    "段落のインデントに合わせて開始位置と折り返し幅が変わります。".repeat(5)
                ),
                style: Style {
                    font: "Yu Gothic".into(),
                    size: 12.,
                    ..Default::default()
                },
                page_break_before: false,
                format: ParagraphFormat {
                    indent: ParagraphIndent {
                        left,
                        right,
                        first_line: 0.,
                        ..Default::default()
                    },
                    after: Some(18.),
                    ..Default::default()
                },
            })
            .collect(),
    );
    formats::save(&mut indents, &dir.join("段落の左右インデント.docx"))?;
    if let Content::Text(paragraphs) = &mut indents.content {
        for (paragraph, first_line) in paragraphs.iter_mut().zip([24., -24., 36., -36.]) {
            paragraph.format.indent.left = 36.;
            paragraph.format.indent.first_line = first_line;
            paragraph.text = format!(
                "先頭 {first_line} pt：{}",
                "日本語・中文・한국어・Tiếng Việt 🦀。先頭行と折り返し後の行を分けて配置します。"
                    .repeat(4)
            );
        }
    }
    formats::save(&mut indents, &dir.join("先頭行とぶら下げインデント.docx"))?;
    if let Content::Text(paragraphs) = &mut indents.content {
        for (paragraph, (size, left, right, first)) in paragraphs.iter_mut().zip([
            (12., 2., 1., 1.),
            (18., 2., 1., 1.),
            (12., 2., 1., -1.),
            (18., 2., 1., -1.),
        ]) {
            paragraph.style.size = size;
            paragraph.format.indent = ParagraphIndent {
                left_chars: Some(left),
                right_chars: Some(right),
                first_line_chars: Some(first),
                ..Default::default()
            };
            paragraph.text=format!("{size} pt：左 {left} 字・右 {right} 字・先頭 {first} 字。{}", "日本語・中文・한국어・Tiếng Việt 🦀。文字数のインデントは文字サイズに合わせて変わります。".repeat(3));
        }
    }
    formats::save(&mut indents, &dir.join("文字数単位のインデント.docx"))?;
    fn table_paragraph(value: &str, bold: bool) -> formats::Element {
        use formats::Element as E;
        let mut p = E::new("w:p");
        let mut pp = E::new("w:pPr");
        pp.push(
            E::new("w:spacing")
                .with("w:after", "0")
                .with("w:line", "400")
                .with("w:lineRule", "exact"),
        );
        p.push(pp);
        let mut r = E::new("w:r");
        let mut rp = E::new("w:rPr");
        rp.push(
            E::new("w:rFonts")
                .with("w:ascii", "Yu Gothic")
                .with("w:eastAsia", "Yu Gothic"),
        );
        if bold {
            rp.push(E::new("w:b"));
        }
        rp.push(E::new("w:color").with("w:val", "243040"));
        rp.push(E::new("w:sz").with("w:val", "24"));
        r.push(rp);
        r.push(r.value_child("t", value));
        p.push(r);
        p
    }
    for (name, count) in [("表のセルと罫線.docx", 3), ("表の行の改ページ.docx", 24)]
    {
        use formats::Element as E;
        let path = dir.join(name);
        let mut blank = Document::new(Kind::Document);
        formats::save(&mut blank, &path)?;
        let mut package = formats::Package::read(&path)?;
        let mut root = E::new("w:document").with(
            "xmlns:w",
            "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
        );
        let mut body = E::new("w:body");
        body.push(table_paragraph("表のセル幅・塗り・罫線・横結合", true));
        let mut table = E::new("w:tbl");
        let mut properties = E::new("w:tblPr");
        properties.push(E::new("w:tblW").with("w:type", "dxa").with("w:w", "10080"));
        let mut borders = E::new("w:tblBorders");
        for edge in ["top", "left", "bottom", "right", "insideH", "insideV"] {
            borders.push(
                E::new(&format!("w:{edge}"))
                    .with("w:val", "single")
                    .with("w:sz", "6")
                    .with("w:color", "8DA6BF"),
            );
        }
        properties.push(borders);
        let mut margins = E::new("w:tblCellMar");
        for edge in ["top", "left", "bottom", "right"] {
            margins.push(
                E::new(&format!("w:{edge}"))
                    .with("w:w", "100")
                    .with("w:type", "dxa"),
            );
        }
        properties.push(margins);
        table.push(properties);
        let mut grid = E::new("w:tblGrid");
        for width in [2880, 2880, 4320] {
            grid.push(E::new("w:gridCol").with("w:w", &width.to_string()));
        }
        table.push(grid);
        for row in 0..=count {
            let mut tr = E::new("w:tr");
            let mut rp = E::new("w:trPr");
            rp.push(
                E::new("w:trHeight")
                    .with("w:val", "800")
                    .with("w:hRule", "atLeast"),
            );
            tr.push(rp);
            let values = if row == 0 {
                vec!["項目".into(), "内容".into(), "備考 / Notes".into()]
            } else if row == count {
                vec!["横結合：日本語・中文・한국어・Tiếng Việt 🦀".into()]
            } else {
                vec![
                    format!("項目 {row:02}"),
                    "日本語・中文・한국어".into(),
                    format!("Tiếng Việt 🦀 / row {row}"),
                ]
            };
            for value in values {
                let mut tc = E::new("w:tc");
                let mut cp = E::new("w:tcPr");
                if row == 0 {
                    cp.push(E::new("w:shd").with("w:fill", "DFEAF5"));
                }
                if row == count {
                    cp.push(E::new("w:gridSpan").with("w:val", "3"));
                    cp.push(E::new("w:shd").with("w:fill", "EFF5EA"));
                }
                cp.push(E::new("w:vAlign").with("w:val", "center"));
                tc.push(cp);
                tc.push(table_paragraph(&value, row == 0));
                tr.push(tc);
            }
            table.push(tr);
        }
        body.push(table);
        body.push(table_paragraph(
            "表の後の本文。セルの本文を変更しても、表の構造を保持します。",
            false,
        ));
        let mut sec = E::new("w:sectPr");
        sec.push(E::new("w:pgSz").with("w:w", "11906").with("w:h", "16838"));
        sec.push(
            E::new("w:pgMar")
                .with("w:top", "720")
                .with("w:bottom", "720")
                .with("w:left", "720")
                .with("w:right", "720")
                .with("w:header", "360")
                .with("w:footer", "360"),
        );
        body.push(sec);
        root.push(body);
        package.put("word/document.xml", &root);
        package.write(&path)?;
        if count == 24 {
            let mut repeated = package.clone();
            let mut document = repeated.get("word/document.xml")?;
            if let Some(row) = document
                .child_mut("body")
                .and_then(|b| b.child_mut("tbl"))
                .and_then(|t| t.child_mut("tr"))
                && let Some(properties) = row.child_mut("trPr")
            {
                properties.push(properties.new_child("tblHeader"));
            }
            repeated.put("word/document.xml", &document);
            let repeated_path = dir.join("表の見出し行の繰り返し.docx");
            repeated.write(&repeated_path)?;
            let mut edited = formats::open(&repeated_path)?;
            edited.set_text(&edited.text().replacen("項目", "見出し", 1));
            formats::save(
                &mut edited,
                &dir.join("表の見出し行の繰り返し-本文編集.docx"),
            )?;
        }
        if count == 3 {
            let mut edited = formats::open(&path)?;
            edited.set_text(&edited.text().replacen("項目 01", "編集した項目", 1));
            formats::save(&mut edited, &dir.join("表のセルと罫線-本文編集.docx"))?;
        }
    }
    let mut inserted = Document::new(Kind::Document);
    inserted.set_text("リボンから挿入した表\n表の後にある本文。セルの内容を編集して保存できます。");
    if let Content::Text(p) = &mut inserted.content {
        for p in p {
            p.style.font = "Yu Gothic".into();
            p.style.size = 12.;
        }
    }
    formats::insert_word_table(&mut inserted, 0, 4, 3)?;
    if let Content::Text(p) = &mut inserted.content {
        for (p, value) in p[1..13].iter_mut().zip([
            "品名",
            "数量",
            "備考 / Notes",
            "日本語",
            "10",
            "中文・한국어",
            "Tiếng Việt",
            "20",
            "絵文字 🦀",
            "合計",
            "30",
            "Rust の表挿入で作成",
        ]) {
            p.text = value.into();
        }
        for p in &mut p[1..4] {
            p.style.bold = true;
        }
        p[1].format.table_header = Some(true);
    }
    formats::save(&mut inserted, &dir.join("リボンから挿入した表.docx"))?;
    let added = formats::edit_word_table_row(&mut inserted, 4, WordTableRowEdit::Below)?;
    if let Content::Text(p) = &mut inserted.content {
        for (p, value) in
            p[added..added + 3]
                .iter_mut()
                .zip(["追加した行", "5", "中文 / 한국어 / 🦀"])
        {
            p.text = value.into();
        }
        p[14].text = "35".into();
    }
    formats::save(&mut inserted, &dir.join("表の行の追加.docx"))?;
    formats::edit_word_table_row(&mut inserted, 4, WordTableRowEdit::Delete)?;
    if let Content::Text(p) = &mut inserted.content {
        p[11].text = "25".into();
    }
    formats::save(&mut inserted, &dir.join("表の行の削除.docx"))?;
    formats::edit_word_table_column(&mut inserted, 2, WordTableColumnEdit::Right)?;
    if let Content::Text(p) = &mut inserted.content {
        for (index, value) in [(3, "部門"), (7, "営業"), (11, "開発"), (15, "—")] {
            p[index].text = value.into();
        }
    }
    formats::save(&mut inserted, &dir.join("表の列の追加.docx"))?;
    formats::edit_word_table_column(&mut inserted, 4, WordTableColumnEdit::Delete)?;
    formats::save(&mut inserted, &dir.join("表の列の削除.docx"))?;
    vertical_row_demos(dir)?;
    unicode_pdf_demos(dir)?;
    demo_word_headers::generate(dir)?;
    demo_namespaces::generate(dir)?;
    demo_pdf_unicode::generate(dir)?;
    demo_slide_sizes::generate(dir)?;
    Ok(())
}

fn unicode_pdf_demos(dir: &Path) -> wxele::Result<()> {
    let lines = [
        "Unicode: combining clusters and glyph reuse",
        "Tiếng Việt",
        "Tiê\u{301}ng Viê\u{323}t",
        "é e\u{301} ê ế ề ễ ệ",
        "e\u{302}\u{301} a\u{301}\u{301}",
        "fi ﬁ ffi ﬃ",
        "日本語 中文 한국어",
        "絵文字 🦀",
    ];
    let mut doc = Document::new(Kind::Document);
    doc.set_text(&lines.join("\n"));
    if let Content::Text(p) = &mut doc.content {
        for (i, p) in p.iter_mut().enumerate() {
            p.style.font = "Yu Gothic".into();
            p.style.size = 18.;
            p.style.italic = i == 4;
            p.style.underline = if i == 3 { "single" } else { "none" }.into();
        }
    }
    let unicode_doc = dir.join("Unicode-結合文字.docx");
    formats::save(&mut doc, &unicode_doc)?;
    let mut package = formats::Package::read(&unicode_doc)?;
    for (name, alignment, direction) in [
        ("横書きのルビ.docx", "center", ""),
        (
            "縦書きのルビ.docx",
            "rightVertical",
            r#"<w:textDirection w:val="tbRl"/>"#,
        ),
    ] {
        let document = format!(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:body><w:p><w:r><w:ruby>
            <w:rubyPr><w:rubyAlign w:val="{alignment}"/><w:hps w:val="18"/><w:hpsRaise w:val="36"/><w:hpsBaseText w:val="36"/><w:lid w:val="ja-JP"/></w:rubyPr>
            <w:rt><w:r><w:rPr><w:rFonts w:eastAsia="Noto Sans CJK JP"/><w:sz w:val="18"/></w:rPr><w:t>やま</w:t></w:r></w:rt>
            <w:rubyBase><w:r><w:rPr><w:rFonts w:eastAsia="Noto Sans CJK JP"/><w:sz w:val="36"/></w:rPr><w:t>山</w:t></w:r></w:rubyBase>
            </w:ruby></w:r></w:p><w:sectPr>{direction}</w:sectPr></w:body>
            </w:document>"#
        );
        package
            .parts
            .insert("word/document.xml".into(), document.into_bytes());
        package.write(&dir.join(name))?;
    }
    let mut book = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(s) = &mut book.content {
        s[0].default_row_height = 32.;
        s[0].widths.insert(1, 480.);
        for (i, text) in lines[1..7].iter().enumerate() {
            s[0].cells.insert(
                format!("A{}", i + 1),
                Cell {
                    input: (*text).into(),
                    style: Style {
                        font: "Yu Gothic".into(),
                        size: 14.,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        s[0].print.header = "&L&\"Yu Gothic,Regular\"Tiếng Việt | é e\u{301}".into();
        s[0].print.range = "A1:A7".into();
        s[0].print.fit_width = false;
    }
    formats::save(&mut book, &dir.join("Unicode-結合文字とヘッダー.xlsx"))?;

    let mut book = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(sheets) = &mut book.content {
        let sheet = &mut sheets[0];
        sheet.default_row_height = 36.;
        sheet.widths.insert(1, 220.);
        for (row, input, ranges) in [
            (1, "東京・大阪", [(0, 2, "とうきょう"), (3, 5, "おおさか")]),
            (2, "🦀 日本語", [(3, 5, "にほん"), (5, 6, "ご")]),
        ] {
            let cell = sheet.ensure_cell(row, 1);
            cell.input = input.into();
            cell.original_input = Some(input.into());
            cell.style.font = "Noto Sans CJK JP".into();
            cell.style.size = 16.;
            cell.phonetic_text = Some(ranges.iter().map(|(_, _, text)| *text).collect());
            cell.phonetic_runs = ranges
                .into_iter()
                .map(|(start, end, text)| PhoneticRun {
                    start,
                    end,
                    text: text.into(),
                })
                .collect();
            cell.show_phonetic = true;
        }
        sheet.widths.insert(2, 120.);
        sheet.ensure_cell(1, 2).input = "読みの抽出".into();
        sheet.ensure_cell(2, 2).input = "=PHONETIC(A2)".into();
        sheet.print.range = "A1:B2".into();
    }
    formats::save(&mut book.clone(), &dir.join("セルのふりがな.xls"))?;
    formats::save(&mut book, &dir.join("セルのふりがな.xlsx"))
}

fn vertical_row_demos(dir: &Path) -> wxele::Result<()> {
    let mut doc = Document::new(Kind::Document);
    doc.set_text("縦結合を保った行の編集\n表の後の本文。");
    formats::insert_word_table(&mut doc, 0, 4, 3)?;
    if let Content::Text(p) = &mut doc.content {
        for (p, value) in p[1..13].iter_mut().zip([
            "地域",
            "言語",
            "内容",
            "アジア",
            "日本語",
            "結合開始",
            "",
            "中文 / 한국어",
            "結合の継続",
            "合計",
            "2",
            "Tiếng Việt 🦀",
        ]) {
            p.text = value.into();
        }
        p[1].format.table_header = Some(true);
    }
    let source = dir.join("縦結合の行編集-操作前.docx");
    formats::save(&mut doc, &source)?;
    let mut package = formats::Package::read(&source)?;
    let mut root = package.get("word/document.xml")?;
    let table = root
        .child_mut("body")
        .and_then(|b| b.child_mut("tbl"))
        .ok_or("サンプルの表がありません")?;
    for (ri, row) in table
        .elements_mut()
        .filter(|r| r.local() == "tr")
        .enumerate()
    {
        if !(1..=2).contains(&ri) {
            continue;
        }
        let cell = row
            .elements_mut()
            .find(|c| c.local() == "tc")
            .ok_or("セルがありません")?;
        if cell.child("tcPr").is_none() {
            cell.children
                .insert(0, formats::Node::Element(cell.new_child("tcPr")));
        }
        let properties = cell.child_mut("tcPr").ok_or("セル属性がありません")?;
        let merge = properties
            .new_child("vMerge")
            .with("w:val", if ri == 1 { "restart" } else { "continue" });
        properties.children.insert(
            properties.children.len().min(1),
            formats::Node::Element(merge),
        );
        properties.push(properties.new_child("vAlign").with("w:val", "center"));
    }
    package.put("word/document.xml", &root);
    package.write(&source)?;
    doc = formats::open(&source)?;
    let mut columns = doc.clone();
    formats::edit_word_table_column(&mut columns, 4, WordTableColumnEdit::Right)?;
    if let Content::Text(p) = &mut columns.content {
        for (index, text) in [(2, "部門"), (6, "営業"), (10, "開発"), (14, "—")] {
            p[index].text = text.into();
        }
    }
    formats::save(&mut columns, &dir.join("縦結合の列編集-列追加.docx"))?;
    formats::edit_word_table_column(&mut columns, 6, WordTableColumnEdit::Delete)?;
    formats::save(&mut columns, &dir.join("縦結合の列編集-列削除.docx"))?;
    let first = formats::edit_word_table_row(&mut doc, 4, WordTableRowEdit::Below)?;
    if let Content::Text(p) = &mut doc.content {
        p[first + 1].text = "追加の言語".into();
        p[first + 2].text = "追加した行 🦀".into();
    }
    formats::save(&mut doc, &dir.join("縦結合の行編集-行追加.docx"))?;
    formats::edit_word_table_row(&mut doc, 4, WordTableRowEdit::Delete)?;
    formats::save(&mut doc, &dir.join("縦結合の行編集-開始行削除.docx"))?;
    long_vertical_demo(dir)?;
    long_row_demos(dir)?;
    Ok(())
}

fn long_vertical_demo(dir: &Path) -> wxele::Result<()> {
    let mut doc = Document::new(Kind::Document);
    doc.set_text("ページをまたぐ縦結合と繰り返し見出し\n表の後の本文。文字行を切らない行境界で改ページします。");
    formats::insert_word_table(&mut doc, 0, 25, 3)?;
    if let Content::Text(p) = &mut doc.content {
        for p in p.iter_mut() {
            p.style.font = "Yu Gothic".into();
            p.style.size = 12.;
            p.format.after = Some(0.);
            p.format.line = Some(ParagraphLineSpacing::Exact(20.));
        }
        for (p, text) in p[1..4].iter_mut().zip(["地域", "言語", "内容"]) {
            p.text = text.into();
        }
        p[1].format.table_header = Some(true);
        for row in 1..25 {
            let first = 1 + row * 3;
            p[first].text = if row == 1 {
                "アジア / 🦀".into()
            } else {
                String::new()
            };
            p[first + 1].text = ["日本語", "中文 / 한국어", "Tiếng Việt"][row % 3].into();
            p[first + 2].text = format!("行 {row:02} / Unicode 🦀");
        }
    }
    let path = dir.join("ページをまたぐ縦結合.docx");
    formats::save(&mut doc, &path)?;
    let mut package = formats::Package::read(&path)?;
    let mut root = package.get("word/document.xml")?;
    let table = root
        .child_mut("body")
        .and_then(|b| b.child_mut("tbl"))
        .ok_or("表がありません")?;
    for (ri, row) in table
        .elements_mut()
        .filter(|e| e.local() == "tr")
        .enumerate()
    {
        if row.child("trPr").is_none() {
            row.children
                .insert(0, formats::Node::Element(row.new_child("trPr")));
        }
        let properties = row.child_mut("trPr").unwrap();
        let height = properties
            .new_child("trHeight")
            .with("w:val", if ri == 0 { "400" } else { "800" })
            .with("w:hRule", "exact");
        properties
            .children
            .insert(0, formats::Node::Element(height));
        if ri == 0 {
            continue;
        }
        let cell = row
            .elements_mut()
            .find(|e| e.local() == "tc")
            .ok_or("セルがありません")?;
        if cell.child("tcPr").is_none() {
            cell.children
                .insert(0, formats::Node::Element(cell.new_child("tcPr")));
        }
        let properties = cell.child_mut("tcPr").unwrap();
        properties.push(
            properties
                .new_child("vMerge")
                .with("w:val", if ri == 1 { "restart" } else { "continue" }),
        );
        properties.push(properties.new_child("shd").with("w:fill", "DDEEFF"));
        properties.push(properties.new_child("vAlign").with("w:val", "center"));
    }
    package.put("word/document.xml", &root);
    package.write(&path)
}

fn long_row_demos(dir: &Path) -> wxele::Result<()> {
    let mut doc = Document::new(Kind::Document);
    doc.set_text("長い行を文字行の境界で改ページ\n表の後の本文。本文70行を重複せず出力します。");
    formats::insert_word_table(&mut doc, 0, 2, 2)?;
    if let Content::Text(p) = &mut doc.content {
        for p in p.iter_mut() {
            p.style.font = "Yu Gothic".into();
            p.style.size = 12.;
            p.format.after = Some(0.);
            p.format.line = Some(ParagraphLineSpacing::Exact(20.));
        }
        p[1].text = "項目".into();
        p[2].text = "説明 / Description".into();
        p[1].format.table_header = Some(true);
        p[3].text = (1..=70)
            .map(|i| format!("項目 {i:02} / 日本語 🦀"))
            .collect::<Vec<_>>()
            .join("\n");
        p[4].text = (1..=70)
            .map(|i| format!("説明 {i:02} / {}", ["中文 / 한국어", "Tiếng Việt"][i % 2]))
            .collect::<Vec<_>>()
            .join("\n");
    }
    let path = dir.join("長い表の行の改ページ.docx");
    formats::save(&mut doc, &path)?;
    if let Content::Text(p) = &mut doc.content {
        p[3].format.table_cant_split = Some(true);
    }
    formats::save(&mut doc, &dir.join("長い表の行の改ページ-分割禁止.docx"))?;
    if let Content::Text(p) = &mut doc.content {
        p[3].format.table_cant_split = Some(false);
    }
    formats::save(&mut doc, &dir.join("長い表の行の改ページ-分割許可.docx"))
}

#[cfg(test)]
mod demo_tests {
    use super::*;
    #[test]
    fn unicode_examples_keep_composed_and_decomposed_source_strings() {
        let dir = std::env::temp_dir().join(format!(
            "wxele-unicode-demo-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        unicode_pdf_demos(&dir).unwrap();
        let mut engine = TextEngine::default();
        for name in ["Unicode-結合文字.docx", "Unicode-結合文字とヘッダー.xlsx"] {
            let path = dir.join(name);
            let doc = formats::open(&path).unwrap();
            let source = match &doc.content {
                Content::Text(p) => p
                    .iter()
                    .map(|p| p.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
                Content::Sheets(s) => s[0]
                    .cells
                    .values()
                    .map(|c| c.input.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
                _ => panic!(),
            };
            assert!(source.contains("Tiếng Việt"));
            assert!(source.contains("Tiê\u{301}ng Viê\u{323}t"));
            assert!(source.contains("fi ﬁ ffi ﬃ"));
            let pages = layout::pages(&doc, &mut engine).unwrap();
            assert_eq!(pages.len(), 1);
            let pdf = dir.join(format!("{name}.pdf"));
            assert_eq!(pdf::export(&pages, &mut engine, &pdf).unwrap(), 0);
            std::fs::remove_file(pdf).unwrap();
            std::fs::remove_file(path).unwrap();
        }
        for (name, vertical) in [("横書きのルビ.docx", false), ("縦書きのルビ.docx", true)]
        {
            let path = dir.join(name);
            let doc = formats::open(&path).unwrap();
            assert_eq!(doc.text().trim(), "山");
            let pages = layout::pages(&doc, &mut engine).unwrap();
            let glyph_at = |text| {
                pages[0]
                    .draws
                    .iter()
                    .find_map(|draw| match draw {
                        layout::Draw::Glyph(glyph) if glyph.unicode == text => {
                            Some((glyph.x, glyph.y))
                        }
                        _ => None,
                    })
                    .unwrap()
            };
            let (base_x, base_y) = glyph_at("山");
            let (ruby_x, ruby_y) = glyph_at("や");
            assert!(
                if vertical {
                    ruby_x > base_x
                } else {
                    ruby_y < base_y
                },
                "{name}"
            );
            std::fs::remove_file(path).unwrap();
        }
        for extension in ["xls", "xlsx"] {
            let path = dir.join(format!("セルのふりがな.{extension}"));
            let doc = formats::open(&path).unwrap();
            let Content::Sheets(sheets) = &doc.content else {
                panic!()
            };
            let cell = sheets[0].cell(2, 1).unwrap();
            assert!(cell.show_phonetic);
            assert_eq!(cell.input, "🦀 日本語");
            assert_eq!(cell.phonetic_runs[0].start, 3);
            assert_eq!(cell.phonetic_runs[0].text, "にほん");
            let extracted = sheets[0].cell(2, 2).unwrap();
            assert_eq!(extracted.input, "=PHONETIC(A2)");
            assert_eq!(extracted.value, "🦀 にほんご");
            let pages = layout::pages(&doc, &mut engine).unwrap();
            assert_eq!(pages.len(), 1);
            assert!(pages[0].draws.iter().any(|draw| matches!(draw,
                layout::Draw::Glyph(glyph) if glyph.unicode == "ほ"
            )));
            std::fs::remove_file(path).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn vertical_row_examples_support_default_cell_properties_and_keep_merge_text() {
        let dir = std::env::temp_dir().join(format!(
            "wxele-vertical-row-demo-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        vertical_row_demos(&dir).unwrap();
        for (name, merges, paragraphs, pages) in [
            ("縦結合の行編集-操作前.docx", 2, 14, 1),
            ("縦結合の行編集-行追加.docx", 3, 17, 1),
            ("縦結合の行編集-開始行削除.docx", 2, 14, 1),
            ("縦結合の列編集-列追加.docx", 2, 18, 1),
            ("縦結合の列編集-列削除.docx", 2, 14, 1),
            ("ページをまたぐ縦結合.docx", 24, 77, 2),
            ("長い表の行の改ページ.docx", 0, 6, 2),
            ("長い表の行の改ページ-分割禁止.docx", 0, 6, 3),
            ("長い表の行の改ページ-分割許可.docx", 0, 6, 2),
        ] {
            let path = dir.join(name);
            let doc = formats::open(&path).unwrap();
            let Content::Text(p) = &doc.content else {
                panic!()
            };
            assert_eq!(p.len(), paragraphs);
            assert_eq!(
                doc.text().matches("アジア").count(),
                usize::from(merges > 0)
            );
            let xml = String::from_utf8(
                formats::Package::read(&path).unwrap().parts["word/document.xml"].clone(),
            )
            .unwrap();
            assert_eq!(xml.matches("<w:vMerge").count(), merges);
            assert_eq!(
                layout::pages(&doc, &mut TextEngine::default())
                    .unwrap()
                    .len(),
                pages
            );
            std::fs::remove_file(path).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }
}
