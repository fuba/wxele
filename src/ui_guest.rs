#![no_std]

mod output_number;
mod ui_abi;
mod ui_icon;
use ui_abi::{FileCommand, FileGroup, HeaderItem::*, NEXT_ENABLED, PREVIOUS_ENABLED};

#[unsafe(no_mangle)]
pub extern "C" fn name_control_state(index: u32, state: u32) -> u32 {
    use ui_abi::{
        NAMES_CONTEXT, NAMES_EDITABLE, NAMES_OPEN, NAMES_SELECTED, NAMES_VALID, NameControl::*,
    };
    let Some(item) = ui_abi::NameControl::ALL.get(index as usize) else {
        return 0;
    };
    if matches!(item, Open) {
        return 3;
    }
    if state & NAMES_OPEN == 0 {
        return 0;
    }
    let edit = state & (NAMES_EDITABLE | NAMES_CONTEXT) == (NAMES_EDITABLE | NAMES_CONTEXT);
    let enabled = match item {
        Close => true,
        Choice => state & NAMES_CONTEXT != 0,
        Scope => edit && state & NAMES_SELECTED == 0,
        Apply => edit && state & NAMES_VALID != 0,
        Remove => edit && state & NAMES_SELECTED != 0,
        _ => edit,
    };
    1 | (u32::from(enabled) << 1)
}

#[unsafe(no_mangle)]
pub extern "C" fn name_control_spec(index: u32, part: u32) -> u64 {
    use ui_abi::NameControl::*;
    let Some(item) = ui_abi::NameControl::ALL.get(index as usize) else {
        return 0;
    };
    let (label, width) = match item {
        Open => ("名前の管理", 0),
        Choice => ("登録された名前", 200),
        New => ("新規", 0),
        Name => ("名前", 140),
        Scope => ("適用範囲", 160),
        Formula => ("参照範囲・計算式", 250),
        Hidden => ("非表示", 0),
        Selection => ("選択範囲", 0),
        Apply => ("適用", 0),
        Remove => ("削除", 0),
        Close => ("閉じる", 0),
    };
    static NAME_ICON: [[u8; 5]; 4] = [
        rectangle(3, 4, 20, 18),
        line(7, 9, 19, 9),
        line(7, 14, 14, 14),
        line(7, 18, 17, 18),
    ];
    static PLUS: [[u8; 5]; 2] = [line(4, 13, 22, 13), line(13, 4, 13, 22)];
    static MINUS: [[u8; 5]; 1] = [line(4, 13, 22, 13)];
    static APPLY: [[u8; 5]; 2] = [line(4, 13, 11, 20), line(11, 20, 23, 5)];
    static CLOSE: [[u8; 5]; 2] = [line(5, 5, 21, 21), line(5, 21, 21, 5)];
    match part {
        0 => word_decoration_string(label),
        1 if width > 0 => u64::from_le_bytes([width as u8, (width >> 8) as u8, 0, 14, 5, 10, 0, 0]),
        1 => u64::from_le_bytes(compact_command_metrics(label, 54)),
        2 => icon_descriptor(match item {
            New => &PLUS,
            Remove => &MINUS,
            Apply => &APPLY,
            Close => &CLOSE,
            _ => &NAME_ICON,
        }),
        3 => word_decoration_string(match item {
            Name => "日本語も使用できます。同じ適用範囲内で名前は重複できません。",
            Formula => {
                "絶対参照の範囲、定数、対応する計算式。選択範囲ボタンで現在のセル範囲を入力します。"
            }
            Scope => "既存の名前の適用範囲は変更できません。",
            Remove => "参照している数式は #NAME? に更新します。取り消しできます。",
            _ => label,
        }),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_display_unit_rows(
    axes: u32,
    editable: u32,
    configured: u32,
    named: u32,
) -> u32 {
    use ui_abi::{
        CHART_UNIT_CHECKED, CHART_UNIT_EDIT, CHART_UNIT_EDIT_NAME, CHART_UNIT_ROW,
        CHART_UNIT_TOGGLE,
    };
    let row = |axis: u32| {
        let bit = 1_u32 << axis;
        if axes & bit == 0_u32 {
            return 0;
        }
        let enabled = editable != 0;
        let has_unit = configured & bit != 0_u32;
        let name_visible = has_unit && named & bit != 0_u32;
        CHART_UNIT_ROW
            | (u32::from(enabled) * CHART_UNIT_EDIT)
            | (u32::from(enabled && has_unit) * CHART_UNIT_TOGGLE)
            | (u32::from(name_visible) * CHART_UNIT_CHECKED)
            | (u32::from(enabled && name_visible) * CHART_UNIT_EDIT_NAME)
    };
    row(0) | (row(1) << 8)
}

#[unsafe(no_mangle)]
pub extern "C" fn home_font_search_spec(part: u32) -> u64 {
    match part {
        0 => word_decoration_string("フォントを検索"),
        1 => {
            let [top, side] = ui_abi::RIBBON_FIELD_PADDING;
            u64::from_le_bytes([180, 0, 0, ui_abi::RIBBON_FIELD_TEXT_SIZE, top, side, 0, 0])
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_bubble_spec(index: u32, part: u32) -> u64 {
    match part {
        0 => [
            "バブルの表示",
            "倍率 %",
            "倍率適用",
            "面積",
            "直径",
            "負の値",
        ]
        .get(index as usize)
        .map_or(0, |label| word_decoration_string(label)),
        1 if index == 1 => u64::from_le_bytes([70, 0, 0, 11, 3, 3, 0, 0]),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_bubble_states(editable: u32, by_area: u32, negative: u32) -> u32 {
    u32::from(editable != 0)
        | (u32::from(by_area != 0) << 1)
        | (u32::from(by_area == 0) << 2)
        | (u32::from(negative != 0) << 3)
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_filled_point_spec(bubble: u32, index: u32, part: u32) -> u64 {
    if index == 7 {
        let label = "適用";
        return match part {
            0 => word_decoration_string(label),
            1 => u64::from_le_bytes(compact_command_metrics(label, 48)),
            2 => file_button_icon(FileCommand::Save as i32),
            _ => 0,
        };
    }
    let (label, width, hint) = match index {
        0 => (
            if bubble != 0 { "点番号" } else { "棒番号" },
            49,
            "系列の元データの先頭を1とする番号です。非表示行も数えます。",
        ),
        1 => (
            "色（系列）",
            94,
            "#RRGGBB または #RRGGBBAA。透明度 00 は塗りなし、空欄は系列の塗りです。",
        ),
        2 => (
            "線色（系列）",
            94,
            "塗りと同じ番号が対象です。空欄は系列の色、透明度 00 は線なしです。",
        ),
        3 => ("幅 pt", 49, ""),
        4 => ("400:300,100:200", 116, ""),
        5 if bubble != 0 => ("バブルごとの塗り", 0, ""),
        5 => ("棒ごとの塗り", 0, ""),
        6 if bubble != 0 => ("選択したバブルの輪郭線", 0, ""),
        6 => ("選択した棒の輪郭線", 0, ""),
        8 => ("", 105, ""),
        _ => return 0,
    };
    match part {
        0 => word_decoration_string(label),
        1 => u64::from_le_bytes([width, 0, 0, 11, 3, 3, 0, 0]),
        2 => word_decoration_string(hint),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_scatter_spec(index: u32, part: u32) -> u64 {
    let options = [
        ("点のみ", "marker"),
        ("直線", "line"),
        ("直線と点", "lineMarker"),
        ("滑らかな線", "smooth"),
        ("滑らかな線と点", "smoothMarker"),
    ];
    if let Some(&(label, value)) = options.get(index as usize) {
        return match part {
            0 => word_decoration_string(label),
            1 => word_decoration_string(value),
            _ => 0,
        };
    }
    match (index, part) {
        (5, 0) => word_decoration_string("散布図の表示形式"),
        (5, 1) => u64::from_le_bytes([120, 0, 0, 11, 3, 3, 0, 0]),
        (5, 3) => word_decoration_string("表示形式"),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_axis_label_spec(index: u32, part: u32) -> u64 {
    let (label, width) = match index {
        0 => ("角度・縦書き", 104),
        1 => ("pt", 64),
        2 => ("フォント", 144),
        3 => ("#RRGGBB", 96),
        4 => ("縦積み", 0),
        5 => ("太字", 0),
        6 => ("斜体", 0),
        7 => ("項目", 38),
        8 => ("数値", 38),
        9 => ("X軸", 38),
        10 => ("Y軸", 38),
        11 => ("軸ラベルの書式（角度 °・サイズ pt）", 0),
        12 => ("角度（度）、「縦書き」、または「縦書き 30」（−90〜90度）", 0),
        13 => {
            let editable = part & 1 != 0;
            let stacked = part & 2 != 0;
            return u64::from(editable)
                | (u64::from(editable && !stacked) << 1)
                | (u64::from(!stacked) << 2);
        }
        _ => return 0,
    };
    match part {
        0 => word_decoration_string(label),
        1 => {
            let [vertical, horizontal] = ui_abi::RIBBON_FIELD_PADDING;
            u64::from_le_bytes([
                width, 0, 0, ui_abi::RIBBON_FIELD_TEXT_SIZE, vertical, horizontal, 17, 0,
            ])
        }
        2 => u64::from_le_bytes([6, 2, 4, 0, 0, 0, 0, 0]),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_gradient_spec(index: u32, part: u32) -> u64 {
    let (label, width, size) = match index {
        0 => ("プロット領域のグラデーション", 0, 10),
        1 => ("グラフ全体のグラデーション", 0, 10),
        2 => ("凡例のグラデーション", 0, 10),
        3 | 7 => (
            "0%:#FFFFFF,100%:#0078FF",
            if index == 3 { 156 } else { 170 },
            if index == 3 { 10 } else { 11 },
        ),
        4 => ("角度 (度)", 60, 10),
        5 | 9 => (
            "焦点 (%)",
            if index == 5 { 93 } else { 92 },
            if index == 5 { 10 } else { 11 },
        ),
        6 => ("適用", 0, 10),
        8 => ("角度 °", 49, 11),
        _ => return 0,
    };
    match part {
        0 => word_decoration_string(label),
        1 => u64::from_le_bytes([width, 0, 0, size, 3, 3, 0, 0]),
        3 if matches!(index, 5 | 9) => word_decoration_string(
            "円形は中心を横,縦で入力。矩形は余白を左,上,右,下で入力。例 20%,30%,40%,10%",
        ),
        3 if index == 7 => word_decoration_string(
            "色と位置を指定します。透明度は #RRGGBBAA。空欄でグラデーションを解除します。",
        ),
        3 if index == 8 => {
            word_decoration_string("線形に戻すには焦点を空欄にして角度を指定します。")
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_source_plan(kind: u32, grouped: i32, read_only: i32) -> u32 {
    use ui_abi::{ChartSourceControl as C, ChartSourceKind as K};
    let range = match kind {
        k if k == K::Scatter as u32 => C::ScatterRange,
        k if k == K::Bubble as u32 => C::BubbleRange,
        k if k == K::Pie as u32 => C::PieRange,
        k if k == K::Doughnut as u32 => C::DoughnutRange,
        _ if grouped != 0 => C::GroupedRange,
        _ => C::Range,
    };
    let mut plan = range as u32;
    if read_only == 0 {
        plan |= ui_abi::CHART_SOURCE_EDIT;
        plan |= match kind {
            k if k == K::Pie as u32 => ui_abi::CHART_SOURCE_FIRST_SLICE_ANGLE,
            k if k == K::Doughnut as u32 => {
                ui_abi::CHART_SOURCE_FIRST_SLICE_ANGLE | ui_abi::CHART_SOURCE_HOLE_SIZE
            }
            k if [K::Scatter, K::Bubble, K::Cartesian].iter().any(|item| *item as u32 == k) => {
                ui_abi::CHART_SOURCE_AXIS_LABELS
            }
            _ => 0,
        };
    }
    if grouped != 0 && matches!(range, C::ScatterRange | C::BubbleRange) {
        plan |= ui_abi::CHART_SOURCE_GROUPED_SERIES;
    }
    plan
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_source_spec(index: u32, part: u32) -> u64 {
    use ui_abi::ChartSourceControl::*;
    let text = match index {
        i if i == Group as u32 => "タイトル（=セル） / 元データ",
        i if i == Title as u32 => "グラフのタイトル（=セル可）",
        i if i == ApplyTitle as u32 => "タイトル適用",
        i if i == Range as u32 => "A3:B6 または名前",
        i if i == GroupedRange as u32 => "項目・各系列の値列を含む名前",
        i if i == ScatterRange as u32 => "X列・Y列を含む名前",
        i if i == BubbleRange as u32 => "X列・Yとサイズの組を含む名前",
        i if i == PieRange as u32 => "項目列・値列を含む名前",
        i if i == DoughnutRange as u32 => "項目列・各リングの値列を含む名前",
        i if i == ApplyRange as u32 => "範囲を適用",
        i if i == Reset as u32 => "入力を戻す",
        i if i == AxisLabels as u32 => "軸ラベル",
        i if i == PieGeometry as u32 => "円グラフの形状",
        i if i == FirstSliceAngle as u32 => "先頭角度",
        i if i == HoleSize as u32 => "穴 %",
        i if i == SeriesLabels as u32 => "データラベル",
        i if i == LabelValue as u32 => "値",
        i if i == LabelCategory as u32 => "項目名",
        i if i == LabelSeriesName as u32 => "系列名",
        i if i == LabelXValue as u32 => "X 値",
        i if i == LabelYValue as u32 => "Y 値",
        i if i == LabelBubbleSize as u32 => "サイズ",
        i if i == AxisTitle as u32 => "軸タイトル（=セル可）",
        _ => return 0,
    };
    match part {
        0 => word_decoration_string(text),
        1 if index == AxisTitle as u32 => u64::from_le_bytes([168, 50, 0, 13, 4, 5, 0, 0]),
        1 if index == FirstSliceAngle as u32 || index == HoleSize as u32 => {
            u64::from_le_bytes([48, 0, 0, 14, 4, 4, 0, 0])
        }
        1 if index == SeriesLabels as u32 => u64::from_le_bytes([116, 0, 0, 0, 0, 0, 0, 0]),
        1 if (LabelValue as u32..=LabelBubbleSize as u32).contains(&index) => {
            u64::from_le_bytes([0, 15, 0, 13, 0, 0, 0, 0])
        }
        1 => u64::from_le_bytes([
            250,
            if index == Title as u32 { 32 } else { 0 },
            0,
            14,
            5,
            7,
            0,
            0,
        ]),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_display_unit_spec(index: u32, part: u32) -> u64 {
    use ui_abi::ChartDisplayUnitControl::*;
    let (text, width, text_size) = match index {
        i if i == Group as u32 => ("表示単位", 0, 11),
        i if i == Unit as u32 => ("なし", 64, 11),
        i if i == XAxis as u32 => ("X軸", 24, 10),
        i if i == YAxis as u32 => ("Y軸", 24, 10),
        i if i == Apply as u32 => ("適用", 0, 11),
        i if i == ShowName as u32 => ("単位名", 0, 10),
        i if i == Name as u32 => ("既定の単位名", 88, 11),
        i if i == ApplyName as u32 => ("名前", 0, 11),
        _ => return 0,
    };
    match part {
        0 => word_decoration_string(text),
        1 => u64::from_le_bytes([width, 0, 0, text_size, 3, 3, 0, 0]),
        3 if index == Group as u32 => word_decoration_string(
            "表示単位は「千」「百万」などの単位名か正数。名前欄に =A1 と入力するとセルに連動。名前を空欄にすると既定の単位名。",
        ),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_trendline_controls(kind: u32, state: u32) -> u32 {
    use ui_abi::{
        TRENDLINE_CUSTOM_DASH, TRENDLINE_EDITABLE, TRENDLINE_HAS_LABEL, TRENDLINE_SELECTED,
        TrendlineControl::*,
    };
    if state & TRENDLINE_EDITABLE == 0 || kind >= ui_abi::TRENDLINE_TYPES.len() as u32 {
        return 0;
    }
    let mut visible = Group.bit()
        | Apply.bit()
        | Curve.bit()
        | Kind.bit()
        | Name.bit()
        | Color.bit()
        | Width.bit()
        | Dash.bit();
    if state & TRENDLINE_SELECTED != 0 {
        visible |= Remove.bit();
    }
    if state & TRENDLINE_CUSTOM_DASH != 0 {
        visible |= CustomDash.bit();
    }
    if kind == 5 {
        return visible | Period.bit();
    }
    visible |= Forward.bit() | Backward.bit() | Equation.bit() | RSquared.bit();
    if state & TRENDLINE_HAS_LABEL != 0 {
        visible |= LabelLayout.bit() | LabelNumberFormat.bit();
    }
    if kind == 4 {
        visible |= Order.bit();
    }
    if matches!(kind, 0 | 1 | 4) {
        visible |= Intercept.bit();
    }
    visible
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_trendline_spec(index: u32, part: u32) -> u64 {
    use ui_abi::TrendlineControl::*;
    let (label, width) = match ui_abi::TrendlineControl::ALL.get(index as usize) {
        Some(Group) => ("近似曲線", 0),
        Some(Apply) => ("適用", 0),
        Some(Remove) => ("削除", 0),
        Some(Name) => ("名前", 90),
        Some(Order) => ("次数", 42),
        Some(Period) => ("期間", 42),
        Some(Forward) => ("前方予測", 62),
        Some(Backward) => ("後方予測", 62),
        Some(Intercept) => ("切片", 52),
        Some(Color) => ("線の色 #RRGGBB", 96),
        Some(Width) => ("太さ pt", 62),
        Some(CustomDash) => ("破線 400:300", 96),
        Some(Curve) => ("近似曲線の選択", 128),
        Some(Kind) => ("近似曲線の種類", 0),
        Some(Dash) => ("線種", 0),
        Some(Equation) => ("回帰式", 0),
        Some(RSquared) => ("R²", 0),
        Some(LabelLayout) => ("左, 上, 幅, 高さ %", 125),
        Some(LabelNumberFormat) => ("数値書式", 75),
        None => return 0,
    };
    match part {
        0 => word_decoration_string(label),
        1 => u64::from_le_bytes([width, 0, 0, 11, 3, 3, 0, 0]),
        3 if index == LabelLayout as u32 => word_decoration_string(
            "左・上・幅・高さを％で指定します。空欄で自動配置。左・上の ~ は自動位置からの差、幅・高さの @ は右端・下端を表します",
        ),
        3 if index == LabelNumberFormat as u32 => {
            word_decoration_string("例 0.0000。空欄で既定の数値書式に戻します")
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn word_outline_label(index: u32) -> u64 {
    let labels = [
        "本文", "見出し 1", "見出し 2", "見出し 3", "見出し 4",
        "見出し 5", "見出し 6", "見出し 7", "見出し 8", "見出し 9",
        "• 箇条書き", "1. 数字", "a) 英字", "第一項 和数字",
        "前のリストを続ける", "階層を下げる", "階層を上げる", "リスト解除",
    ];
    word_decoration_string(labels.get(index as usize).copied().unwrap_or(""))
}

#[unsafe(no_mangle)]
pub extern "C" fn word_paragraph_direction(index: u32, part: u32) -> u64 {
    static LTR: [[u8; 5]; 5] = [
        line(4, 5, 20, 5),
        line(4, 10, 16, 10),
        line(4, 18, 20, 18),
        line(20, 18, 15, 14),
        line(20, 18, 15, 22),
    ];
    static RTL: [[u8; 5]; 5] = [
        line(4, 5, 20, 5),
        line(8, 10, 20, 10),
        line(4, 18, 20, 18),
        line(4, 18, 9, 14),
        line(4, 18, 9, 22),
    ];
    let (label, icon) = match index {
        0 => ("左から右", &LTR),
        1 => ("右から左", &RTL),
        _ => return 0,
    };
    match part {
        0 => word_decoration_string(label),
        1 => u64::from_le_bytes(compact_command_metrics(label, 48)),
        2 => icon_descriptor(icon),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_ruby_controls(state: u32) -> u64 {
    use ui_abi::{
        RIBBON_CONTROL_ENABLED, SHEET_RUBY_CAN_MOVE_NEXT, SHEET_RUBY_CAN_MOVE_PREVIOUS,
        SHEET_RUBY_EDITABLE, SHEET_RUBY_FORMATTING, SHEET_RUBY_HAS_DRAFT,
        SHEET_RUBY_HAS_RANGE_READINGS, SHEET_RUBY_HAS_READING, SHEET_RUBY_MULTIPLE_READINGS,
        SHEET_RUBY_NAVIGATION, SHEET_RUBY_TEXT_CELL, SheetRubyControl::*,
    };
    let has = |flag| state & flag != 0;
    let editable = has(SHEET_RUBY_EDITABLE);
    let text = editable && has(SHEET_RUBY_TEXT_CELL);
    let control = |item, enabled| (item as u8 + 1) | (u8::from(enabled) * RIBBON_CONTROL_ENABLED);
    if has(ui_abi::SHEET_RUBY_HOME) {
        let sheet = !has(ui_abi::SHEET_RUBY_CHART_SHEET);
        let enabled = sheet && editable && has(SHEET_RUBY_HAS_RANGE_READINGS);
        let visibility = if has(ui_abi::SHEET_RUBY_MIXED_VISIBILITY) {
            HomeMixed
        } else {
            HomeShow
        };
        return u64::from(u32::from_le_bytes([
            control(HomeEdit, sheet),
            control(visibility, enabled),
            control(Size, enabled),
            control(HomeAutoFit, sheet && editable),
        ]));
    }
    if has(SHEET_RUBY_NAVIGATION) {
        return u64::from(u16::from_le_bytes([
            control(PreviousCell, has(SHEET_RUBY_CAN_MOVE_PREVIOUS)),
            control(NextCell, has(SHEET_RUBY_CAN_MOVE_NEXT)),
        ]));
    }
    if has(SHEET_RUBY_FORMATTING) {
        let enabled = editable && has(SHEET_RUBY_HAS_READING);
        let range_enabled = enabled || editable && has(SHEET_RUBY_HAS_RANGE_READINGS);
        let mut controls = [
            0,
            control(Alignment, range_enabled || text),
            control(TextKind, range_enabled || text),
            control(Size, range_enabled || text),
            control(Font, range_enabled || text),
            control(Color, range_enabled || text),
            control(Emphasis, range_enabled || text),
            control(ResetFormat, range_enabled),
        ];
        if has(SHEET_RUBY_HAS_READING) && has(SHEET_RUBY_MULTIPLE_READINGS) {
            controls[0] = control(ChooseReading, true);
        } else {
            controls.rotate_left(1);
        }
        return u64::from_le_bytes(controls);
    }
    u64::from_le_bytes([
        control(Base, text),
        control(Occurrence, text),
        control(Reading, text),
        control(Apply, text && has(SHEET_RUBY_HAS_DRAFT)),
        control(Remove, editable && has(SHEET_RUBY_HAS_READING)),
        control(Show, editable && has(SHEET_RUBY_HAS_RANGE_READINGS)),
        control(SetDefault, editable && has(SHEET_RUBY_HAS_READING)),
        0,
    ])
}

#[unsafe(no_mangle)]
pub extern "C" fn ruby_positions_buffer() -> u32 {
    (&raw mut RUBY_POSITIONS) as u32
}

static mut RUBY_POSITIONS: [u64; ui_abi::RUBY_POSITION_BATCH] = [0; ui_abi::RUBY_POSITION_BATCH];

#[unsafe(no_mangle)]
pub extern "C" fn ruby_neighbor(count: u32, cursor: u64, forward: i32, mut best: u64) -> u64 {
    let cells = (&raw const RUBY_POSITIONS).cast::<u64>();
    for i in 0..(count as usize).min(ui_abi::RUBY_POSITION_BATCH) {
        // The host writes count packed cell coordinates or text ranges.
        let candidate = unsafe { cells.add(i).read() };
        if forward != 0 {
            if candidate > cursor && (best == 0 || candidate < best) {
                best = candidate;
            }
        } else if candidate < cursor && candidate > best {
            best = candidate;
        }
    }
    best
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_ruby_spec(index: u32, part: u32) -> u64 {
    use ui_abi::SheetRubyControl::*;
    if index == ui_abi::SHEET_RUBY_PREVIEW_SPEC {
        return match part {
            0 => u64::from_le_bytes([142, 48, 2, 5, 2, 4, ui_abi::RIBBON_FIELD_TEXT_SIZE, 0]),
            1 => word_decoration_string("親文字を確認"),
            2 => word_decoration_string("文字のセルを選択"),
            3 => word_decoration_string(
                "セル上では読み仮名を小さく表示します。印刷には指定したサイズを使います。",
            ),
            4 => word_decoration_string("ふりがな"),
            5 => word_decoration_string("入力中の印刷サイズで表示しています。セル上では読み仮名を小さく表示します。"),
            _ => 0,
        };
    }
    static RESET: [[u8; 5]; 5] = [
        line(4, 10, 17, 10),
        line(17, 10, 22, 15),
        line(22, 15, 16, 21),
        line(4, 10, 10, 4),
        line(4, 10, 10, 16),
    ];
    let button = [52, 32, 16, 11, 1, 3, 0, 0];
    let input = |width| [width, 0, 0, ui_abi::RIBBON_FIELD_TEXT_SIZE, 6, 7, 0, 0];
    let (label, metrics, icon): (&str, [u8; 8], &[[u8; 5]]) =
        match ui_abi::SheetRubyControl::ALL.get(index as usize) {
            Some(Show) => ("ふりがな", button, &RUBY_ICON),
            Some(Base) => ("親文字（任意）", input(178), &[]),
            Some(Occurrence) => ("出現順", input(82), &[]),
            Some(Reading) => ("読み仮名", input(132), &[]),
            Some(Apply) => ("読み適用", button, &RUBY_ICON),
            Some(Remove) => ("読み削除", button, &RUBY_REMOVE_ICON),
            Some(Alignment) => ("読みの配置", input(172), &[]),
            Some(TextKind) => ("読みの文字種", input(172), &[]),
            Some(Size) => ("読み pt", input(80), &[]),
            Some(Font) => ("読みのフォント", input(174), &[]),
            Some(Color) => ("読みの色", input(112), &[]),
            Some(Emphasis) => ("読みの強調", [0; 8], &[]),
            Some(ResetFormat) => ("読み書式を戻す", [88, 32, 16, 11, 1, 3, 0, 0], &RESET),
            Some(SetDefault) => ("シートの既定に", button, &RUBY_ICON),
            Some(ChooseReading) => ("既存の読み", input(188), &[]),
            Some(PreviousCell) => ("前の読み", button, &RUBY_PREVIOUS_ICON),
            Some(NextCell) => ("次の読み", button, &RUBY_NEXT_ICON),
            Some(HomeEdit) => ("読みを編集", [0; 8], &[]),
            Some(HomeShow) => ("表示", [0; 8], &[]),
            Some(HomeMixed) => ("混在", [0; 8], &[]),
            Some(HomeAutoFit) => ("行高調整", [0; 8], &[]),
            None => return 0,
        };
    match part {
        0 => word_decoration_string(label),
        1 if !icon.is_empty() => u64::from_le_bytes(compact_command_metrics(label, metrics[0])),
        1 => u64::from_le_bytes(metrics),
        2 if !icon.is_empty() => icon_descriptor(icon),
        3 if index == Base as u32 => word_decoration_string("読みを付ける親文字。空欄ならセル全体"),
        3 if index == Occurrence as u32 => {
            word_decoration_string("同じ親文字が複数ある場合の出現順")
        }
        3 if index == Reading as u32 => word_decoration_string("読み仮名を入力して Enter で適用"),
        3 if index == Size as u32 => word_decoration_string(
            "印刷・PDF の読みサイズ（pt）。Enter で適用。空欄で親文字に合わせたサイズに戻す",
        ),
        3 if index == Remove as u32 => word_decoration_string(
            "親文字を指定して個別に削除。親文字が空欄ならセル内の読みをすべて削除します",
        ),
        3 if index == PreviousCell as u32 => word_decoration_string("前のふりがなに移動します"),
        3 if index == NextCell as u32 => word_decoration_string("次のふりがなに移動します"),
        3 if index == HomeEdit as u32 => word_decoration_string("選択セルのふりがなを入力・編集します"),
        3 if index == HomeShow as u32 => word_decoration_string("選択範囲のふりがなの表示を切り替えます"),
        3 if index == HomeMixed as u32 => word_decoration_string("表示と非表示が混在しています。押すとすべて表示します"),
        3 if index == HomeAutoFit as u32 => word_decoration_string("選択したセルの行を、親文字と表示中のふりがなが収まる高さに調整します"),
        4..=7 if index == Alignment as u32 => word_decoration_string(
            ["既定", "左寄せ", "中央揃え", "均等割り付け"][(part - 4) as usize],
        ),
        4..=7 if index == TextKind as u32 => word_decoration_string(
            ["変換なし", "ひらがな", "全角カタカナ", "半角カタカナ"][(part - 4) as usize],
        ),
        4..=8 if index == Emphasis as u32 => {
            word_decoration_string(["太字", "斜体", "下線", "二重下線", "取消線"][(part - 4) as usize])
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn word_ruby_alignments(supported: u32) -> u64 {
    use ui_abi::WordRubyControl::*;
    let mut choices = [0; 8];
    for (slot, control) in choices.iter_mut().zip(
        [
            AlignCenter,
            AlignStart,
            AlignEnd,
            AlignDistributeLetter,
            AlignDistributeSpace,
            AlignRightVertical,
        ]
        .into_iter()
        .filter(|control| supported & (1 << *control as u32) != 0),
    ) {
        *slot = control as u8 + 1;
    }
    u64::from_le_bytes(choices)
}

#[unsafe(no_mangle)]
pub extern "C" fn word_ruby_spec(index: u32, part: u32, header: i32) -> u64 {
    use ui_abi::WordRubyControl::*;
    let Some(item) = ui_abi::WordRubyControl::ALL.get(index as usize) else {
        return 0;
    };
    let header = header != 0;
    let input = if header {
        [124, 0, 0, 15, 6, 7, 0, 0]
    } else {
        [132, 0, 0, 15, 6, 7, 0, 0]
    };
    let button = |label| compact_command_metrics(label, 40);
    let (label, metrics, icon, hint): (&str, [u8; 8], &[[u8; 5]], &str) = match item {
        Group => ("ルビ", [0; 8], &[], ""),
        Focus => ("ルビ", button("ルビ"), &RUBY_ICON, "読み仮名欄に移動します"),
        Reading => ("読み仮名", input, &[], ""),
        Base => ("新しい親文字", input, &[], ""),
        AlignCenter => ("中央", input, &[], ""),
        AlignStart => ("左揃え", input, &[], ""),
        AlignEnd => ("右揃え", input, &[], ""),
        AlignDistributeLetter => ("均等割付", input, &[], ""),
        AlignDistributeSpace => ("前後に余白", input, &[], ""),
        AlignRightVertical => ("右に縦書き", input, &[], ""),
        AlignmentPicker => ("", [0, 0, 0, 15, 6, 7, 0, 0], &[], ""),
        SizePicker => (
            "読み pt",
            [94, 0, 0, 15, 6, 7, 0, 0],
            &[],
            "ルビの文字サイズ",
        ),
        SizeDefault => ("既定", [0; 8], &[], "親文字に合わせた読みの文字サイズ"),
        Previous => (
            "前のルビ",
            button("前のルビ"),
            &RUBY_PREVIOUS_ICON,
            "前のルビの親文字を選択します",
        ),
        Next => (
            "次のルビ",
            button("次のルビ"),
            &RUBY_NEXT_ICON,
            "次のルビの親文字を選択します",
        ),
        Apply if header => ("ルビ適用", button("ルビ適用"), &RUBY_ICON, "ルビ適用"),
        Remove if header => (
            "ルビ解除",
            button("ルビ解除"),
            &RUBY_REMOVE_ICON,
            "ルビ解除",
        ),
        Apply => (
            "適用",
            button("適用"),
            &RUBY_ICON,
            "親文字を選択して追加。既存のルビは親文字にカーソルを置いて変更",
        ),
        Remove => (
            "解除",
            button("解除"),
            &RUBY_REMOVE_ICON,
            "親文字を残してルビを解除",
        ),
    };
    match part {
        0 => word_decoration_string(label),
        1 => u64::from_le_bytes(metrics),
        2 if !icon.is_empty() => icon_descriptor(icon),
        3 => word_decoration_string(hint),
        _ => 0,
    }
}

static RUBY_ICON: [[u8; 5]; 5] = [
    line(4, 3, 8, 3),
    line(11, 3, 15, 3),
    line(18, 3, 22, 3),
    line(5, 23, 13, 9),
    line(13, 9, 21, 23),
];
static RUBY_REMOVE_ICON: [[u8; 5]; 2] = [line(6, 6, 20, 20), line(20, 6, 6, 20)];
static RUBY_PREVIOUS_ICON: [[u8; 5]; 3] =
    [line(20, 13, 6, 13), line(6, 13, 12, 7), line(6, 13, 12, 19)];
static RUBY_NEXT_ICON: [[u8; 5]; 3] = [
    line(6, 13, 20, 13),
    line(20, 13, 14, 7),
    line(20, 13, 14, 19),
];

#[unsafe(no_mangle)]
pub extern "C" fn ruby_controls(
    editable: i32,
    selected: i32,
    existing: i32,
    reading: i32,
    previous: i32,
    next: i32,
) -> u32 {
    if editable == 0 {
        return 0;
    }
    use ui_abi::{RUBY_APPLY, RUBY_EDIT_BASE, RUBY_EDIT_READING, RUBY_NEXT, RUBY_PREVIOUS};
    let navigation =
        if previous != 0 { RUBY_PREVIOUS } else { 0 } | if next != 0 { RUBY_NEXT } else { 0 };
    if selected == 0 && existing == 0 {
        return navigation;
    }
    navigation
        | RUBY_EDIT_READING
        | if existing != 0 { RUBY_EDIT_BASE } else { 0 }
        | if reading != 0 { RUBY_APPLY } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_home_formats(kind: i32, group: i32) -> u64 {
    use ui_abi::HomeFormat::*;
    use ui_abi::HomeFormatGroup::{Font, Horizontal, Script, TextFit, Vertical};
    let items: &[ui_abi::HomeFormat] = match (kind, group) {
        (0, g) if g == ui_abi::HomeFormatGroup::SingleRowFont as i32 =>
            &[Bold, Italic, Underline, TextColor, Fill, Borders],
        (0, g) if g == Font as i32 => &[Bold, Italic, Underline, Strike, TextColor, Fill, Borders],
        (1, g) if g == Font as i32 => &[
            Bold,
            Italic,
            Underline,
            Strike,
            Superscript,
            Subscript,
            Baseline,
        ],
        (0, g) if g == Horizontal as i32 => &[AlignLeft, AlignCenter, AlignRight],
        (0, g) if g == Vertical as i32 => &[AlignTop, AlignMiddle, AlignBottom],
        (0, g) if g == TextFit as i32 => &[Wrap, Shrink],
        (0, g) if g == Script as i32 => &[Superscript, Subscript, Baseline],
        _ => &[],
    };
    let mut plan = [0; 8];
    for (slot, item) in plan.iter_mut().zip(items) {
        *slot = *item as u8;
    }
    u64::from_le_bytes(plan)
}

// Ordered labels and canonical Excel format codes for the Home picker.
const HOME_NUMBER_FORMATS: &[(&str, &str)] = &[
    ("標準", "General"),
    ("整数", "0"),
    ("小数 2 桁", "0.00"),
    ("桁区切り", "#,##0"),
    ("桁区切り小数", "#,##0.00"),
    ("パーセント", "0%"),
    ("百分率 2 桁", "0.00%"),
    ("分数 1 桁", "# ?/?"),
    ("分数 2 桁", "# ??/??"),
    ("指数", "##0.0E+0"),
    ("日付 年-月-日", "yyyy-mm-dd"),
    ("日付 年/月/日", "yyyy/mm/dd"),
    ("日付 日/月/年", "dd/mm/yyyy"),
    ("和暦", "ggge\"年\"m\"月\"d\"日\""),
    ("日時", "yyyy-mm-dd hh:mm:ss"),
    ("時刻 12時間", "h:mm AM/PM"),
    ("時刻 24時間", "hh:mm:ss"),
    ("経過時間", "[h]:mm:ss"),
    ("負数括弧・整数", "#,##0;(#,##0);\"-\""),
    ("負数括弧・小数", "0.00;(0.00);\"-\""),
    ("千単位（k）", "[>=1000]0.0,\"k\";0"),
    ("正負ゼロ色分け", "[Blue]#,##0;[Red](#,##0);[Green]0"),
    ("通貨（円）", "[$¥-411]#,##0"),
    ("文字列", "@"),
];

#[unsafe(no_mangle)]
pub extern "C" fn home_number_format(index: u32, code: i32) -> u64 {
    let Some(&(label, format)) = HOME_NUMBER_FORMATS.get(index as usize) else {
        return 0;
    };
    word_decoration_string(if code != 0 { format } else { label })
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_home_format_state(flags: u32, chart_sheet: u32, has_format: u32) -> u32 {
    use ui_abi::*;
    let editable = flags & HOME_READ_ONLY == 0 && chart_sheet == 0;
    let mixed = flags & HOME_CELL_RANGE != 0 && has_format == 0;
    u32::from(editable) * SHEET_HOME_FORMAT_EDITABLE | u32::from(mixed) * SHEET_HOME_FORMAT_MIXED
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_home_format_spec(part: u32) -> u64 {
    if part == 0 {
        let [top, side] = ui_abi::RIBBON_FIELD_PADDING;
        return u64::from_le_bytes([196, 0, 0, ui_abi::RIBBON_FIELD_TEXT_SIZE, top, side, 0, 0]);
    }
    [
        "表示形式",
        "混在",
        "ユーザー定義",
        "スタイル",
        "セルスタイルを選ぶ",
        "詳細書式",
        "表示形式・スタイル",
        "内容を消去",
        "セルの内容を消去します。入力欄のフォーカスを外すと Delete キーでも消去できます。",
    ]
    .get((part - 1) as usize)
    .map_or(0, |label| word_decoration_string(label))
}

#[unsafe(no_mangle)]
pub extern "C" fn cell_layout_picker_spec(index: u32, part: u32) -> u64 {
    let Some(&(label, width, choices)) = [
        (
            "縦位置",
            116,
            &["上揃え", "上下中央", "下揃え", "上下両端", "上下均等"][..],
        ),
        ("読み方向", 132, &["自動", "左から右", "右から左"][..]),
        (
            "文字の方向",
            116,
            &["0°", "45°", "90°", "-45°", "-90°", "積み重ね"][..],
        ),
        ("角度", 62, &[][..]),
        (
            "字下げ",
            88,
            &[
                "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14",
                "15",
            ][..],
        ),
    ]
    .get(index as usize) else {
        return 0;
    };
    match part {
        0 => word_decoration_string(label),
        1 => {
            let [top, side] = ui_abi::RIBBON_FIELD_PADDING;
            u64::from_le_bytes([width, 0, 0, ui_abi::RIBBON_FIELD_TEXT_SIZE, top, side, 0, 0])
        }
        _ => choices
            .get((part - 2) as usize)
            .map_or(0, |choice| word_decoration_string(choice)),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn cell_layout_rotation_degrees(rotation: u32) -> i32 {
    match rotation {
        0..=90 => rotation as i32,
        91..=180 => 90 - rotation as i32,
        _ => i32::MIN,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_dimension_spec(part: u32) -> u64 {
    if part == 0 {
        let [top, side] = ui_abi::RIBBON_FIELD_PADDING;
        return u64::from_le_bytes([74, 0, 14, ui_abi::RIBBON_FIELD_TEXT_SIZE, top, side, 5, 0]);
    }
    [
        "行高",
        "列幅",
        "サイズ (pt)",
        "既定 (pt)",
        "行高を調整",
        "列幅を調整",
    ]
    .get((part - 1) as usize)
    .map_or(0, |label| word_decoration_string(label))
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_dimension_state(read_only: u32, chart_sheet: u32, drafts: u32) -> u32 {
    use ui_abi::*;
    if read_only != 0 || chart_sheet != 0 {
        return 0;
    }
    SHEET_DIMENSION_EDIT
        | u32::from(drafts & 1 != 0) * SHEET_DIMENSION_APPLY_ROW
        | u32::from(drafts & 2 != 0) * SHEET_DIMENSION_APPLY_COLUMN
}

#[unsafe(no_mangle)]
pub extern "C" fn cell_appearance_order() -> u64 {
    use ui_abi::CellAppearance::*;
    u64::from_le_bytes([
        Heading as u8,
        Accent as u8,
        Input as u8,
        Good as u8,
        Bad as u8,
        Attention as u8,
        Total as u8,
        Note as u8,
    ])
}

#[unsafe(no_mangle)]
pub extern "C" fn cell_underline_label(index: u32) -> u64 {
    const LABELS: [&str; ui_abi::CELL_UNDERLINES.len()] =
        ["下線なし", "一重", "二重", "会計一重", "会計二重"];
    word_decoration_string(LABELS.get(index as usize).copied().unwrap_or(""))
}

#[unsafe(no_mangle)]
pub extern "C" fn cell_appearance_label(item: u32) -> u64 {
    use ui_abi::CellAppearance::*;
    word_decoration_string(
        match ui_abi::CellAppearance::ALL.get((item as usize).wrapping_sub(1)) {
            Some(Heading) => "見出し",
            Some(Accent) => "強調",
            Some(Attention) => "注意",
            Some(Input) => "入力",
            Some(Good) => "良好",
            Some(Bad) => "不良",
            Some(Total) => "合計",
            Some(Note) => "注記",
            None => "",
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn cell_color_swatch(index: u32, label: i32, text: i32) -> u64 {
    const FILL: [(&str, [u8; 3]); 8] = [
        ("白", [255, 255, 255]),
        ("灰", [226, 232, 240]),
        ("赤", [255, 214, 214]),
        ("橙", [255, 226, 202]),
        ("黄", [255, 239, 192]),
        ("緑", [222, 241, 231]),
        ("青", [222, 237, 252]),
        ("紫", [236, 224, 249]),
    ];
    const TEXT: [(&str, [u8; 3]); 8] = [
        ("黒", [0, 0, 0]),
        ("灰", [76, 87, 99]),
        ("赤", [156, 32, 32]),
        ("茶", [130, 64, 28]),
        ("緑", [24, 99, 65]),
        ("青", [26, 71, 117]),
        ("紫", [101, 54, 138]),
        ("白", [255, 255, 255]),
    ];
    let palette = if text != 0 { &TEXT } else { &FILL };
    let Some(&(name, [r, g, b])) = palette.get(index as usize) else {
        return 0;
    };
    if label != 0 {
        word_decoration_string(name)
    } else {
        // The fourth byte distinguishes a black swatch from the end of the list.
        u64::from(u32::from_le_bytes([r, g, b, 1]))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn home_format_states(kind: i32, flags: u32, horizontal: u32, vertical: u32) -> u64 {
    use ui_abi::{HomeFormat::*, *};
    let has = |flag| flags & flag != 0;
    let editable = !has(HOME_READ_ONLY);
    let cells = editable && kind == 0 && has(HOME_CELL_RANGE);
    let font = cells || editable && kind == 1;
    let mut plan = 0;
    for (index, item) in HomeFormat::ALL.into_iter().enumerate() {
        let (enabled, selected, mixed) = match item {
            Bold => (font, has(HOME_BOLD), cells && has(HOME_BOLD_MIXED)),
            Italic => (font, has(HOME_ITALIC), cells && has(HOME_ITALIC_MIXED)),
            Underline => (
                font,
                has(HOME_UNDERLINE),
                cells && has(HOME_UNDERLINE_MIXED),
            ),
            Strike => (font, has(HOME_STRIKE), cells && has(HOME_STRIKE_MIXED)),
            Fill | TextColor | Borders => (cells, false, false),
            Superscript | Subscript | Baseline if kind == 0 => {
                let mixed = has(HOME_CELL_SCRIPT_MIXED);
                let selected = match item {
                    Superscript => has(HOME_CELL_SUPERSCRIPT),
                    Subscript => has(HOME_CELL_SUBSCRIPT),
                    _ => !has(HOME_CELL_SUPERSCRIPT | HOME_CELL_SUBSCRIPT),
                };
                (cells, cells && !mixed && selected, cells && mixed)
            }
            Superscript | Subscript | Baseline => (
                editable && kind == 1 && has(HOME_WORD_SELECTION),
                false,
                false,
            ),
            AlignLeft | AlignCenter | AlignRight => {
                (cells, cells && horizontal == item as u32, false)
            }
            AlignTop | AlignMiddle | AlignBottom => {
                (cells, cells && vertical == item as u32, false)
            }
            Wrap => (
                cells,
                cells && has(HOME_WRAP_ON),
                cells && has(HOME_WRAP_MIXED),
            ),
            Shrink => (
                cells,
                cells && has(HOME_SHRINK_ON),
                cells && has(HOME_SHRINK_MIXED),
            ),
            MergeCells => (editable && kind == 0 && has(HOME_CAN_MERGE), false, false),
            UnmergeCells => {
                let unmerge = editable && kind == 0 && has(HOME_CAN_UNMERGE);
                (unmerge, unmerge, false)
            }
        };
        let state = HOME_ENABLED * u64::from(enabled)
            | HOME_SELECTED * u64::from(selected)
            | HOME_MIXED * u64::from(mixed);
        plan |= state << (index * HOME_STATE_BITS);
    }
    plan
}

#[unsafe(no_mangle)]
pub extern "C" fn home_format_text(item: i32) -> u64 {
    word_decoration_string(home_format_label(item))
}

fn home_format_label(item: i32) -> &'static str {
    use ui_abi::HomeFormat::*;
    match ui_abi::HomeFormat::ALL.get((item as usize).wrapping_sub(1)) {
        Some(Bold) => "太字",
        Some(Italic) => "斜体",
        Some(Underline) => "下線",
        Some(Strike) => "取消線",
        Some(Fill) => "塗り",
        Some(TextColor) => "文字色",
        Some(Borders) => "罫線",
        Some(Superscript) => "上付き",
        Some(Subscript) => "下付き",
        Some(Baseline) => "標準位置",
        Some(AlignLeft) => "左揃え",
        Some(AlignCenter) => "中央",
        Some(AlignRight) => "右揃え",
        Some(AlignTop) => "上揃え",
        Some(AlignMiddle) => "上下中央",
        Some(AlignBottom) => "下揃え",
        Some(Wrap) => "折り返し",
        Some(Shrink) => "縮小表示",
        Some(MergeCells) => "セルを結合",
        Some(UnmergeCells) => "結合を解除",
        None => "",
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn home_format_metrics(item: i32) -> u64 {
    use ui_abi::HomeFormat::*;
    let size = ui_abi::RIBBON_COMMAND_TEXT_SIZE;
    let icon = ui_abi::RIBBON_COMMAND_ICON_SIZE;
    let label_width = home_format_label(item).chars().count() * usize::from(size);
    let metrics = match ui_abi::HomeFormat::ALL.get((item as usize).wrapping_sub(1)) {
        Some(AlignLeft | AlignCenter | AlignRight | AlignTop | AlignMiddle | AlignBottom) => [
            (label_width + 6).clamp(42, 255) as u8,
            ui_abi::RIBBON_COMMAND_HEIGHT - 2,
            icon,
            size,
            1,
            2,
            0,
            0,
        ],
        Some(Wrap | Shrink) => [
            (label_width + 6).min(255) as u8,
            ui_abi::RIBBON_COMMAND_HEIGHT - 2,
            icon,
            size,
            1,
            2,
            0,
            0,
        ],
        Some(MergeCells | UnmergeCells) => [
            (label_width + 8).clamp(42, 255) as u8,
            ui_abi::RIBBON_COMMAND_HEIGHT,
            icon,
            size,
            1,
            2,
            0,
            0,
        ],
        _ => [
            (label_width + 8).clamp(42, 255) as u8,
            ui_abi::RIBBON_COMMAND_HEIGHT,
            icon,
            size,
            1,
            3,
            0,
            0,
        ],
    };
    u64::from_le_bytes(metrics)
}

#[unsafe(no_mangle)]
pub extern "C" fn home_format_icon(item: i32) -> u64 {
    let Some(&item) = ui_abi::HomeFormat::ALL.get((item as usize).wrapping_sub(1)) else {
        return 0;
    };
    icon_descriptor(home_format_icon_commands(item))
}

fn home_format_icon_commands(item: ui_abi::HomeFormat) -> &'static [[u8; 5]] {
    use ui_abi::HomeFormat::*;
    // Opcode 9 draws a Latin letter at x, y with the requested style.
    static BOLD: [[u8; 5]; 1] = [[9, 5, 0, b'B', 1]];
    static ITALIC: [[u8; 5]; 1] = [[9, 5, 0, b'I', 2]];
    static UNDERLINE: [[u8; 5]; 2] = [[9, 5, 0, b'U', 0], line(4, 25, 22, 25)];
    static STRIKE: [[u8; 5]; 2] = [[9, 5, 0, b'S', 0], line(3, 13, 23, 13)];
    static TEXT_COLOR: [[u8; 5]; 2] = [[9, 5, 0, b'A', 0], line(3, 25, 23, 25)];
    static BORDERS: [[u8; 5]; 3] = [
        rectangle(3, 4, 20, 17),
        line(13, 4, 13, 21),
        line(3, 13, 23, 13),
    ];
    static UP: [[u8; 5]; 3] = [line(13, 23, 13, 3), line(6, 10, 13, 3), line(20, 10, 13, 3)];
    static DOWN: [[u8; 5]; 3] = [
        line(13, 3, 13, 23),
        line(6, 16, 13, 23),
        line(20, 16, 13, 23),
    ];
    static LEFT: [[u8; 5]; 4] = horizontal_alignment([3, 3, 3, 3]);
    static CENTER: [[u8; 5]; 4] = horizontal_alignment([4, 7, 4, 8]);
    static RIGHT: [[u8; 5]; 4] = horizontal_alignment([4, 10, 4, 13]);
    static TOP: [[u8; 5]; 5] = vertical_alignment(5);
    static MIDDLE: [[u8; 5]; 5] = vertical_alignment(9);
    static BOTTOM: [[u8; 5]; 5] = vertical_alignment(13);
    static WRAP: [[u8; 5]; 6] = [
        line(3, 6, 23, 6),
        line(3, 12, 21, 12),
        line(21, 12, 21, 20),
        line(21, 20, 8, 20),
        line(8, 20, 12, 16),
        line(8, 20, 12, 24),
    ];
    static SHRINK: [[u8; 5]; 8] = [
        line(2, 5, 2, 21),
        line(24, 5, 24, 21),
        line(4, 13, 11, 13),
        line(8, 10, 11, 13),
        line(8, 16, 11, 13),
        line(22, 13, 15, 13),
        line(18, 10, 15, 13),
        line(18, 16, 15, 13),
    ];
    static MERGE: [[u8; 5]; 7] = [
        rectangle(2, 5, 22, 17),
        line(3, 13, 10, 13),
        line(23, 13, 16, 13),
        line(7, 10, 10, 13),
        line(7, 16, 10, 13),
        line(19, 10, 16, 13),
        line(19, 16, 16, 13),
    ];
    match item {
        Bold => &BOLD,
        Italic => &ITALIC,
        Underline => &UNDERLINE,
        Strike => &STRIKE,
        Fill => tab_icon_commands(5),
        TextColor => &TEXT_COLOR,
        Borders => &BORDERS,
        Superscript => &UP,
        Subscript => &DOWN,
        Baseline => tab_icon_commands(4),
        AlignLeft => &LEFT,
        AlignCenter => &CENTER,
        AlignRight => &RIGHT,
        AlignTop => &TOP,
        AlignMiddle => &MIDDLE,
        AlignBottom => &BOTTOM,
        Wrap => &WRAP,
        Shrink => &SHRINK,
        MergeCells | UnmergeCells => &MERGE,
    }
}

const fn horizontal_alignment(x: [u8; 4]) -> [[u8; 5]; 4] {
    [
        line(x[0], 5, x[0] + 19, 5),
        line(x[1], 10, x[1] + 13, 10),
        line(x[2], 15, x[2] + 19, 15),
        line(x[3], 20, x[3] + 10, 20),
    ]
}

const fn vertical_alignment(y: u8) -> [[u8; 5]; 5] {
    [
        line(2, 2, 24, 2),
        line(2, 24, 24, 24),
        line(6, y, 20, y),
        line(6, y + 4, 20, y + 4),
        line(6, y + 8, 20, y + 8),
    ]
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_word_decorations(kind: i32, has_selection: i32, read_only: i32) -> u64 {
    use ui_abi::WordDecoration::*;
    if kind != 1 {
        return 0;
    }
    let enabled = if has_selection != 0 && read_only == 0 {
        ui_abi::WORD_DECORATION_ENABLED
    } else {
        0
    };
    [
        DoubleStrike,
        ClearDoubleStrike,
        Highlight,
        UnderlineStyle,
        UnderlineColor,
        Position,
        CharacterSpacing,
        HorizontalInVertical,
        ClearHorizontalInVertical,
    ]
    .iter()
    .enumerate()
    .fold(enabled, |plan, (index, item)| {
        plan | ((*item as u64) << (index * 4))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn word_decoration_text(item: i32) -> u64 {
    word_decoration_string(word_decoration_label(item))
}

fn word_decoration_label(item: i32) -> &'static str {
    use ui_abi::WordDecoration::*;
    match item {
        i if i == Group as i32 => "文字の装飾",
        i if i == DoubleStrike as i32 => "二重取消線",
        i if i == ClearDoubleStrike as i32 => "二重解除",
        i if i == Highlight as i32 => "蛍光ペン",
        i if i == UnderlineColor as i32 => "下線色",
        i if i == UnderlineStyle as i32 => "下線の線種",
        i if i == Position as i32 => "上下 pt",
        i if i == PositionHint as i32 => "上下位置（pt）。入力後に Enter で適用",
        i if i == CharacterSpacing as i32 => "字間 pt",
        i if i == CharacterSpacingHint as i32 => {
            "文字間隔（pt）。正の値で広げ、負の値で詰めます。0 で標準。Enter で適用"
        }
        i if i == HorizontalInVertical as i32 => "縦中横",
        i if i == ClearHorizontalInVertical as i32 => "縦中横解除",
        _ => "",
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn word_decoration_metrics(item: i32) -> u64 {
    use ui_abi::WordDecoration::*;
    let bytes = match item {
        // For the group, the seventh byte holds the horizontal gap.
        i if i == Group as i32 => [0, ui_abi::HOME_GROUP_HEIGHT as u8, 0, 13, 1, 0, 3, 0],
        i if i == DoubleStrike as i32
            || i == ClearDoubleStrike as i32
            || i == HorizontalInVertical as i32
            || i == ClearHorizontalInVertical as i32 =>
        {
            compact_command_metrics(word_decoration_label(item), 40)
        }
        i if i == Highlight as i32 => [76, 0, 0, 13, 1, 3, 0, 0],
        i if i == UnderlineStyle as i32 => [108, 0, 0, 13, 1, 3, 0, 0],
        i if i == UnderlineColor as i32 || i == Position as i32 || i == CharacterSpacing as i32 => {
            [68, 0, 0, 13, 1, 3, 0, 0]
        }
        _ => [0; 8],
    };
    u64::from_le_bytes(bytes)
}

#[unsafe(no_mangle)]
pub extern "C" fn word_decoration_icon(item: i32) -> u64 {
    use ui_abi::WordDecoration::*;

    const fn strike_icon(marks: [[u8; 5]; 2]) -> [[u8; 5]; 11] {
        [
            line(17, 6, 13, 4),
            line(13, 4, 8, 4),
            line(8, 4, 5, 7),
            line(5, 7, 5, 10),
            line(5, 10, 15, 15),
            line(15, 15, 17, 18),
            line(17, 18, 15, 22),
            line(15, 22, 8, 23),
            line(8, 23, 4, 21),
            marks[0],
            marks[1],
        ]
    }

    static DOUBLE: [[u8; 5]; 11] = strike_icon([line(3, 11, 23, 11), line(3, 16, 23, 16)]);
    static CLEAR: [[u8; 5]; 11] = strike_icon([line(18, 3, 24, 9), line(24, 3, 18, 9)]);
    static HORIZONTAL: [[u8; 5]; 5] = [
        line(13, 3, 13, 8),
        line(13, 19, 13, 24),
        line(4, 10, 4, 17),
        line(9, 13, 16, 13),
        line(21, 10, 21, 17),
    ];
    static VERTICAL: [[u8; 5]; 3] = [
        line(13, 3, 13, 8),
        line(13, 10, 13, 17),
        line(13, 19, 13, 24),
    ];
    let commands: &[[u8; 5]] = match item {
        i if i == DoubleStrike as i32 => &DOUBLE,
        i if i == ClearDoubleStrike as i32 => &CLEAR,
        i if i == HorizontalInVertical as i32 => &HORIZONTAL,
        i if i == ClearHorizontalInVertical as i32 => &VERTICAL,
        _ => &[],
    };
    (commands.as_ptr() as u64) | ((core::mem::size_of_val(commands) as u64) << 32)
}

fn word_decoration_string(text: &str) -> u64 {
    (text.as_ptr() as u64) | ((text.len() as u64) << 32)
}

const WORD_HIGHLIGHTS: &[(&str, &str)] = &[
    ("なし", "none"),
    ("黄", "yellow"),
    ("緑", "green"),
    ("水色", "cyan"),
    ("赤", "red"),
    ("紫", "magenta"),
    ("青", "blue"),
];

const WORD_UNDERLINE_COLORS: &[(&str, u32)] = &[
    ("黒", 0x000000),
    ("青", 0x0050B4),
    ("赤", 0xBE1928),
    ("緑", 0x00783C),
    ("紫", 0x6E2D96),
];

const WORD_UNDERLINE_STYLES: &[(&str, &str)] = &[
    ("なし", "none"),
    ("一重線", "single"),
    ("単語のみ", "words"),
    ("二重線", "double"),
    ("太線", "heavy"),
    ("点線", "dotted"),
    ("太い点線", "dottedHeavy"),
    ("破線", "dashed"),
    ("太い破線", "dashedHeavy"),
    ("長い破線", "dashLong"),
    ("太く長い破線", "dashLongHeavy"),
    ("一点鎖線", "dotDash"),
    ("太い一点鎖線", "dashDotHeavy"),
    ("二点鎖線", "dotDotDash"),
    ("太い二点鎖線", "dashDotDotHeavy"),
    ("波線", "wave"),
    ("太い波線", "wavyHeavy"),
    ("二重波線", "wavyDouble"),
];

#[unsafe(no_mangle)]
pub extern "C" fn word_decoration_option_label(item: i32, index: u32) -> u64 {
    let index = index as usize;
    let label = match item {
        i if i == ui_abi::WordDecoration::Highlight as i32 => {
            WORD_HIGHLIGHTS.get(index).map(|(label, _)| *label)
        }
        i if i == ui_abi::WordDecoration::UnderlineColor as i32 => {
            WORD_UNDERLINE_COLORS.get(index).map(|(label, _)| *label)
        }
        i if i == ui_abi::WordDecoration::UnderlineStyle as i32 => {
            WORD_UNDERLINE_STYLES.get(index).map(|(label, _)| *label)
        }
        _ => None,
    };
    label.map_or(0, word_decoration_string)
}

#[unsafe(no_mangle)]
pub extern "C" fn word_decoration_option_value(item: i32, index: u32) -> u64 {
    let index = index as usize;
    match item {
        i if i == ui_abi::WordDecoration::Highlight as i32 => WORD_HIGHLIGHTS
            .get(index)
            .map_or(0, |(_, name)| word_decoration_string(name)),
        i if i == ui_abi::WordDecoration::UnderlineColor as i32 => WORD_UNDERLINE_COLORS
            .get(index)
            .map_or(0, |(_, rgb)| u64::from(*rgb)),
        i if i == ui_abi::WordDecoration::UnderlineStyle as i32 => WORD_UNDERLINE_STYLES
            .get(index)
            .map_or(0, |(_, name)| word_decoration_string(name)),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn preview_page(index: u64, count: u64, delta: i32) -> u64 {
    index
        .saturating_add_signed(i64::from(delta))
        .min(count.saturating_sub(1))
}

static mut PREVIEW_PAGE_INPUT: [u8; ui_abi::PREVIEW_PAGE_INPUT_CAPACITY] =
    [0; ui_abi::PREVIEW_PAGE_INPUT_CAPACITY];

#[unsafe(no_mangle)]
pub extern "C" fn preview_page_input_buffer() -> u32 {
    core::ptr::addr_of_mut!(PREVIEW_PAGE_INPUT) as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn preview_toolbar(kind: i32, locations: u32) -> u64 {
    let location = locations > if kind == 0 { 1 } else { 0 };
    let limit = if kind == 0 { 136u16 } else { 420 };
    let [limit_low, limit_high] = limit.to_le_bytes();
    u64::from_le_bytes([72, 16, 14, 4, 124, location as u8, limit_low, limit_high])
}

#[unsafe(no_mangle)]
pub extern "C" fn preview_compact_widths() -> u64 {
    // Navigation, page number, zoom, locale, output pages, and sheet scope.
    u64::from_le_bytes([32, 48, 104, 88, 88, 138, 0, 0])
}

#[unsafe(no_mangle)]
pub extern "C" fn preview_output_state(pages: u32, has_range: u32) -> u32 {
    use ui_abi::{PREVIEW_CAN_CLEAR_PAGE_RANGE, PREVIEW_CAN_OUTPUT, PREVIEW_SHOW_PAGE_RANGE};
    (u32::from(pages > 0) * PREVIEW_CAN_OUTPUT)
        | (u32::from(pages > 1 || pages == 1 && has_range != 0) * PREVIEW_SHOW_PAGE_RANGE)
        | (u32::from(pages > 0 && has_range != 0) * PREVIEW_CAN_CLEAR_PAGE_RANGE)
}

#[unsafe(no_mangle)]
pub extern "C" fn preview_label(kind: i32, label: u32) -> u64 {
    use ui_abi::PreviewLabel::*;
    word_decoration_string(match label {
        id if id == PageInput as u32 => "ページ",
        id if id == PageHint as u32 => "ページ番号を入力し、Enter で移動します。",
        id if id == Location as u32 => match kind {
            0 => "シートへ移動",
            1 => "見出しへ移動",
            _ => "スライドへ移動",
        },
        id if id == EmptyCounter as u32 => "0 / 0",
        id if id == EmptyPreview as u32 => "プレビューがありません",
        id if id == FitPage as u32 => "全体表示",
        id if id == FitWidth as u32 => "幅に合わせる",
        id if id == OutputPages as u32 => "出力ページ",
        id if id == OutputPagesHint as u32 => "出力ページを指定して Enter。例 2,4:、奇数、逆順 偶数 2-8。空欄で全ページ。",
        id if id == ClearOutputPagesHint as u32 => "ページ指定を解除して全ページに戻します",
        id if id == CompactPrevious as u32 => "前",
        id if id == CompactNext as u32 => "次",
        id if id == CompactEdit as u32 => "戻る",
        id if id == CurrentOutputPage as u32 => "現在",
        id if id == BothPages as u32 => "奇偶両方",
        id if id == OddPages as u32 => "奇数のみ",
        id if id == EvenPages as u32 => "偶数のみ",
        id if id == TogglePageOrder as u32 => "順序反転",
        id if id == ExcludeCurrentPage as u32 => "この頁を除外",
        id if id == FromCurrentPage as u32 => "ここから",
        id if id == ThroughCurrentPage as u32 => "ここまで",
        id if id == CurrentOutputPageHint as u32 => "表示中の1ページだけを印刷・PDF出力の対象にします",
        _ => "",
    })
}

static PREVIEW_ZOOM_OPTIONS: [u32; 9] = [
    ui_abi::PREVIEW_FIT_PAGE,
    ui_abi::PREVIEW_FIT_WIDTH,
    50,
    75,
    100,
    125,
    150,
    200,
    300,
];

#[unsafe(no_mangle)]
pub extern "C" fn preview_zoom_options() -> u64 {
    (PREVIEW_ZOOM_OPTIONS.as_ptr() as u64)
        | ((core::mem::size_of_val(&PREVIEW_ZOOM_OPTIONS) as u64) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn preview_zoom_step(zoom: u32, displayed_scale: f32, wheel: i32) -> u32 {
    let current = match zoom {
        ui_abi::PREVIEW_FIT_PAGE | ui_abi::PREVIEW_FIT_WIDTH => displayed_scale * 75.,
        fixed => fixed as f32,
    };
    if !current.is_finite() || current <= 0. || wheel == 0 {
        return 0;
    }
    let percentages = &PREVIEW_ZOOM_OPTIONS[2..];
    let steps = wheel.unsigned_abs() as usize;
    if wheel < 0 {
        percentages
            .iter()
            .copied()
            .filter(|&zoom| zoom as f32 > current + 0.01)
            .take(steps)
            .last()
    } else {
        percentages
            .iter()
            .rev()
            .copied()
            .filter(|&zoom| (zoom as f32) < current - 0.01)
            .take(steps)
            .last()
    }
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_scale_step(current: i32, steps: i32) -> u32 {
    current
        .saturating_add(steps)
        .clamp(0, ui_abi::UI_SCALE_PERCENTAGES.len() as i32 - 1) as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn preview_page_from_text(length: u32, count: u64) -> u64 {
    let length = length as usize;
    if length > ui_abi::PREVIEW_PAGE_INPUT_CAPACITY {
        return 0;
    }
    // The host writes this buffer immediately before the call.
    let bytes = unsafe {
        core::slice::from_raw_parts(core::ptr::addr_of!(PREVIEW_PAGE_INPUT).cast::<u8>(), length)
    };
    let Ok(text) = core::str::from_utf8(bytes) else {
        return 0;
    };
    output_number::parse(text, count).unwrap_or(0)
}

const PREVIEW_PADDING: [f32; 2] = [20., 16.];
const PREVIEW_RASTER_EDGE_LIMIT: f32 = 4096.;

fn preview_page_size(
    page_width: f32,
    page_height: f32,
    width: f32,
    height: f32,
    zoom: u32,
) -> [f32; 2] {
    if !(page_width.is_finite() && page_width > 0. && page_height.is_finite() && page_height > 0.) {
        return [0.; 2];
    }
    let ratio = page_width / page_height;
    if !ratio.is_finite() || ratio <= 0. {
        return [0.; 2];
    }
    // Reduce the margins first when the preview is narrower than its normal padding.
    let [pad_x, pad_y] = PREVIEW_PADDING;
    let available_width = (width - pad_x).max(width.min(pad_x)).max(0.);
    let width = match zoom {
        ui_abi::PREVIEW_FIT_PAGE => {
            available_width.min((height - pad_y).max(height.min(pad_y)).max(0.) * ratio)
        }
        ui_abi::PREVIEW_FIT_WIDTH => available_width,
        // At 100%, 72 typographic points occupy 96 logical pixels.
        _ => page_width * (zoom as f32 / 75.),
    };
    let height = width / ratio;
    if width.is_finite() && height.is_finite() {
        [width, height]
    } else {
        [0.; 2]
    }
}

static mut PREVIEW_LAYOUT: [u32; 7] = [0; 7];

static mut CHART_SHEET_LAYOUT: [u32; 6] = [0; 6];

#[unsafe(no_mangle)]
pub extern "C" fn chart_sheet_layout(
    chart_width: f32,
    chart_height: f32,
    viewport_width: f32,
    viewport_height: f32,
    pointer_x: f32,
    pointer_y: f32,
) -> u64 {
    if !viewport_width.is_finite() || !viewport_height.is_finite() {
        return 0;
    }
    let [width, height] = preview_page_size(
        chart_width,
        chart_height,
        viewport_width,
        viewport_height,
        ui_abi::PREVIEW_FIT_PAGE,
    );
    if width < 1. || height < 1. {
        return 0;
    }
    let x = (viewport_width - width) / 2.;
    let y = (viewport_height - height) / 2.;
    let density = (4. / 3_f32).min(2048. / width.max(height));
    let hit = (x..x + width).contains(&pointer_x) && (y..y + height).contains(&pointer_y);
    let report = [
        x.to_bits(),
        y.to_bits(),
        width.to_bits(),
        height.to_bits(),
        density.to_bits(),
        u32::from(hit),
    ];
    let output = core::ptr::addr_of_mut!(CHART_SHEET_LAYOUT);
    // The host reads the report before making another call.
    unsafe { output.write(report) };
    (output as u64) | ((core::mem::size_of_val(&report) as u64) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn preview_layout(
    page_width: f32,
    page_height: f32,
    width: f32,
    height: f32,
    zoom: u32,
) -> u64 {
    use ui_abi::PreviewScroll;
    let viewport = |value: f32| if value.is_finite() { value.max(0.) } else { 0. };
    let width = viewport(width);
    let height = viewport(height);
    let [display_width, display_height] =
        preview_page_size(page_width, page_height, width, height, zoom);
    let raster_scale =
        if page_width > 0. && page_height > 0. && page_width.is_finite() && page_height.is_finite()
        {
            // Round up to a quarter step, so nearby viewport sizes can reuse one raster.
            let steps = display_width / page_width * 4.;
            let rounded = if steps < 16_777_216. {
                let whole = (steps as u32) as f32;
                whole + if whole < steps { 1. } else { 0. }
            } else {
                steps
            };
            let long_edge = page_width.max(page_height);
            let scale = (rounded / 4.)
                .max(1.25)
                .min(PREVIEW_RASTER_EDGE_LIMIT / long_edge);
            if long_edge * scale > PREVIEW_RASTER_EDGE_LIMIT {
                scale.next_down()
            } else {
                scale
            }
        } else {
            0.
        };
    let [pad_x, pad_y] = PREVIEW_PADDING;
    let content = [
        width.max(display_width + pad_x),
        height.max(display_height + pad_y),
    ];
    let (scroll, content) = match (
        zoom > ui_abi::PREVIEW_FIT_WIDTH && content[0] > width,
        zoom != ui_abi::PREVIEW_FIT_PAGE && content[1] > height,
    ) {
        (false, false) => (PreviewScroll::None, [width, height]),
        (false, true) => (PreviewScroll::Vertical, [width, content[1]]),
        (true, false) => (PreviewScroll::Horizontal, [content[0], height]),
        (true, true) => (PreviewScroll::Both, content),
    };
    let report = [
        display_width.to_bits(),
        display_height.to_bits(),
        content[0].to_bits(),
        content[1].to_bits(),
        scroll as u32,
        u32::from_le_bytes([224, 229, 235, 255]),
        raster_scale.to_bits(),
    ];
    let output = core::ptr::addr_of_mut!(PREVIEW_LAYOUT);
    // Wasmi consumes this report before invoking the guest again.
    unsafe {
        output.write(report);
    }
    (output as u64) | ((core::mem::size_of_val(&report) as u64) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn word_shortcut(key: u32) -> u32 {
    use ui_abi::WordShortcut::*;
    let action = match char::from_u32(key).map(|ch| ch.to_ascii_lowercase()) {
        Some('b') => Bold,
        Some('i') => Italic,
        Some('u') => Underline,
        Some('l') => Left,
        Some('e') => Center,
        Some('r') => Right,
        Some('j') => Justify,
        Some('1') => SingleSpace,
        Some('5') => OneAndHalfSpace,
        Some('2') => DoubleSpace,
        Some('\u{b}') => SoftBreak,
        Some('\r') => PageBreak,
        _ => Default,
    };
    action as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn keyboard_shortcut(key: u32, modifiers: u32) -> u32 {
    use ui_abi::{
        KEY_DELETE, KEY_ESCAPE, KEY_F1, KEY_F2, KEY_TAB, MOD_COMMAND, MOD_CONTROL, MOD_SHIFT,
        Shortcut,
    };
    if key == u32::from(' ') && modifiers == MOD_SHIFT {
        return Shortcut::SelectSheetRows as u32;
    }
    if key == KEY_ESCAPE && modifiers == 0 {
        return Shortcut::CancelCellDraft as u32;
    }
    if key == KEY_DELETE && modifiers == 0 {
        return Shortcut::ClearCellContents as u32;
    }
    if modifiers & !MOD_SHIFT == 0 {
        match key {
            ui_abi::KEY_PAGE_UP => return Shortcut::PreviewPreviousPage as u32,
            ui_abi::KEY_PAGE_DOWN => return Shortcut::PreviewNextPage as u32,
            _ => {}
        }
    }
    if modifiers & (MOD_COMMAND | MOD_CONTROL) != 0 {
        match key {
            ui_abi::KEY_HOME => return Shortcut::PreviewFirstPage as u32,
            ui_abi::KEY_END => return Shortcut::PreviewLastPage as u32,
            ui_abi::KEY_PAGE_UP | ui_abi::KEY_PAGE_DOWN if modifiers & MOD_SHIFT == 0 => {
                return Shortcut::MoveSheet as u32;
            }
            _ => {}
        }
    }
    if key == KEY_F2 && modifiers == 0 {
        return Shortcut::EditCell as u32;
    }
    if key == ui_abi::KEY_F5 && modifiers & MOD_SHIFT != 0 {
        return if modifiers & (MOD_CONTROL | MOD_COMMAND) != 0 {
            Shortcut::RefreshAllPivots as u32
        } else {
            Shortcut::RefreshPivot as u32
        };
    }
    if key == ui_abi::KEY_F3 && modifiers & !MOD_SHIFT == 0 {
        return Shortcut::RepeatSearch as u32;
    }
    if key == ui_abi::KEY_F4 && modifiers == 0 {
        return Shortcut::CycleFormulaReference as u32;
    }
    if key == ui_abi::KEY_BACKSPACE {
        return if modifiers == MOD_SHIFT {
            Shortcut::CollapseRange as u32
        } else if modifiers & MOD_COMMAND != 0 && modifiers & MOD_SHIFT == 0 {
            Shortcut::RevealCell as u32
        } else {
            Shortcut::None as u32
        };
    }
    if key == KEY_TAB && modifiers & MOD_CONTROL != 0 {
        return Shortcut::CycleDocumentTab as u32;
    }
    if key == KEY_TAB && modifiers & !MOD_SHIFT == 0 {
        return Shortcut::CommitCellAcross as u32;
    }
    if (ui_abi::KEY_ARROW_UP..=ui_abi::KEY_ARROW_RIGHT).contains(&key)
        && modifiers & !(MOD_SHIFT | MOD_CONTROL | MOD_COMMAND) == 0
    {
        return Shortcut::MoveCellSelection as u32;
    }
    if key == KEY_F1 && modifiers & MOD_CONTROL != 0 {
        return Shortcut::ToggleRibbon as u32;
    }
    if key == u32::from('`') && modifiers & MOD_CONTROL != 0 {
        return Shortcut::ToggleFormulas as u32;
    }
    if modifiers & MOD_COMMAND == 0 {
        return Shortcut::None as u32;
    }
    let shift = modifiers & MOD_SHIFT != 0;
    let action = match char::from_u32(key) {
        Some(' ') if !shift => Shortcut::SelectSheetColumns,
        Some('+') => Shortcut::InsertSheetDimension,
        Some('=') if shift => Shortcut::InsertSheetDimension,
        Some('-') if !shift => Shortcut::DeleteSheetDimension,
        Some('.') if !shift => Shortcut::NextCorner,
        Some('[' | '{') if shift => Shortcut::PreviousReference,
        Some(']' | '}') if shift => Shortcut::NextReference,
        Some('[') if !shift => Shortcut::FirstPrecedent,
        Some(']') if !shift => Shortcut::FirstDependent,
        Some(';') if !shift => Shortcut::InsertToday,
        Some(';' | ':') => Shortcut::InsertCurrentTime,
        Some('9') if !shift => Shortcut::HideRows,
        Some('0') if !shift => Shortcut::HideColumns,
        Some('9') => Shortcut::ShowRows,
        Some('0') => Shortcut::ShowColumns,
        Some('1') if !shift => Shortcut::FormatCells,
        Some('1') if shift => Shortcut::FormatGrouped,
        Some('2') if shift => Shortcut::FormatTime,
        Some('3') if shift => Shortcut::FormatDate,
        Some('4') if shift => Shortcut::FormatYen,
        Some('5') if shift => Shortcut::FormatPercent,
        Some('6') if shift => Shortcut::FormatScientific,
        Some('7' | '&') if shift => Shortcut::OutlineCells,
        Some('-' | '_') if shift => Shortcut::ClearCellBorders,
        Some('s') if shift => Shortcut::SaveAs,
        Some('s') => Shortcut::Save,
        Some('o') => Shortcut::Open,
        Some('n') if !shift => Shortcut::NewDocumentTab,
        Some('w') if !shift => Shortcut::CloseDocumentTab,
        Some('z') if shift => Shortcut::Redo,
        Some('z') => Shortcut::Undo,
        Some('y') => Shortcut::Redo,
        Some('p') => Shortcut::Preview,
        Some('f' | 'h') if !shift => Shortcut::Find,
        Some('d') if !shift => Shortcut::FillDown,
        Some('r') if !shift => Shortcut::FillRight,
        Some('x') if !shift => Shortcut::CutCells,
        Some('a') if !shift => Shortcut::SelectRegion,
        Some('b') if !shift => Shortcut::CellBold,
        Some('i') if !shift => Shortcut::CellItalic,
        Some('u') if !shift => Shortcut::CellUnderline,
        Some('c') if !shift => Shortcut::CopyCells,
        Some('v') if !shift => Shortcut::PasteCells,
        Some('v') => Shortcut::PasteValues,
        _ => Shortcut::None,
    };
    action as u32
}

// Extent followed by the computed position, both little-endian f32 values.
static mut GRID_AXIS: [[f32; 2]; ui_abi::GRID_AXIS_CAPACITY] =
    [[0.; 2]; ui_abi::GRID_AXIS_CAPACITY];

#[unsafe(no_mangle)]
pub extern "C" fn grid_axis_buffer() -> u32 {
    (&raw mut GRID_AXIS) as u32
}

// Each record contains the one-based row or column index, start, and extent.
static mut GRID_BREAK_AXIS: [[u32; 3]; ui_abi::GRID_AXIS_CAPACITY] =
    [[0; 3]; ui_abi::GRID_AXIS_CAPACITY];

#[unsafe(no_mangle)]
pub extern "C" fn grid_break_axis_buffer() -> u32 {
    (&raw mut GRID_BREAK_AXIS) as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_heading_drag_actions(
    index: u32,
    previous: u32,
    step: i32,
    release: i32,
) -> u32 {
    use ui_abi::{GRID_HEADING_DRAG_SCROLL, GRID_HEADING_DRAG_TRACK, GRID_HEADING_DRAG_UPDATE};
    if index == 0 {
        0
    } else if release != 0 {
        GRID_HEADING_DRAG_UPDATE
    } else if step != 0 {
        GRID_HEADING_DRAG_UPDATE | GRID_HEADING_DRAG_SCROLL
    } else {
        GRID_HEADING_DRAG_TRACK | (u32::from(index != previous) * GRID_HEADING_DRAG_UPDATE)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_drag_heading(
    count: u32,
    coordinate: f32,
    mut best: u64,
    nearest: i32,
) -> u64 {
    let buffer = (&raw const GRID_BREAK_AXIS).cast::<[u32; 3]>();
    let mut distance = f32::from_bits((best >> 32) as u32);
    for i in 0..(count as usize).min(ui_abi::GRID_AXIS_CAPACITY) {
        let [index, start, extent] = unsafe { buffer.add(i).read() };
        let start = f32::from_bits(start);
        let end = start + f32::from_bits(extent);
        if (start..end).contains(&coordinate) {
            return u64::from(index) | (u64::from((-1_f32).to_bits()) << 32);
        }
        let candidate = (start - coordinate).max(coordinate - end).max(0.);
        if nearest != 0 && (best == 0 || candidate.total_cmp(&distance).is_lt()) {
            best = u64::from(index) | (u64::from(candidate.to_bits()) << 32);
            distance = candidate;
        }
    }
    best
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_heading_geometry(
    last_row: u32,
    show_headings: i32,
    row_outline: i32,
    column_outline: i32,
) -> u32 {
    if show_headings == 0 {
        return 0;
    }
    let row_width = if last_row >= 1_000_000 { 54 } else { 44 };
    let column_height = 30;
    let width = row_width + if row_outline != 0 { 16 } else { 0 };
    let height = column_height + if column_outline != 0 { 14 } else { 0 };
    u32::from_le_bytes([row_width, column_height, width, height])
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_heading_region(
    x: f32,
    y: f32,
    row_left: f32,
    row_width: f32,
    body_top: f32,
    body_left: f32,
    body_right: f32,
    column_height: f32,
) -> u32 {
    if y >= body_top && (row_left..row_left + row_width).contains(&x) {
        1
    } else if y < column_height && (body_left..body_right).contains(&x) {
        2
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_resize_boundary(
    count: u32,
    coordinate: f32,
    low: f32,
    high: f32,
    reversed: i32,
    mut best: u64,
) -> u64 {
    let buffer = (&raw const GRID_BREAK_AXIS).cast::<[u32; 3]>();
    let mut distance = f32::from_bits((best >> 32) as u32);
    for i in 0..(count as usize).min(ui_abi::GRID_AXIS_CAPACITY) {
        let [index, start, extent] = unsafe { buffer.add(i).read() };
        let start = f32::from_bits(start);
        let edge = if reversed != 0 {
            start
        } else {
            start + f32::from_bits(extent)
        };
        let candidate = (edge - coordinate).abs();
        if edge > low && edge <= high && candidate <= 3. && (best == 0 || candidate < distance) {
            distance = candidate;
            best = u64::from(index) | (u64::from(distance.to_bits()) << 32);
        }
    }
    best
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_break_boundary(
    count: u32,
    reversed: i32,
    coordinate: f32,
    low: f32,
    high: f32,
    anchor_limit: u32,
    mut best: u64,
) -> u64 {
    let buffer = (&raw const GRID_BREAK_AXIS).cast::<[u32; 3]>();
    let mut distance = (f32::from_bits((best >> 32) as u32) - coordinate).abs();
    for i in 0..(count as usize).min(ui_abi::GRID_AXIS_CAPACITY) {
        // The host writes count records before calling this export.
        let [index, start, extent] = unsafe { buffer.add(i).read() };
        if !(2..=anchor_limit).contains(&index) {
            continue;
        }
        let mut edge = f32::from_bits(start);
        if reversed != 0 {
            edge += f32::from_bits(extent);
        }
        if !(low..=high).contains(&edge) {
            continue;
        }
        let candidate = (edge - coordinate).abs();
        if best == 0 || candidate.total_cmp(&distance).is_lt() {
            distance = candidate;
            best = u64::from(index - 1) | (u64::from(edge.to_bits()) << 32);
        }
    }
    best
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_axis(
    count: u32,
    mut offset: f32,
    limit: f32,
    origin: f32,
    rtl: i32,
    pointer: f32,
) -> u64 {
    let mut processed = 0;
    let mut hit = 0;
    let buffer = (&raw mut GRID_AXIS).cast::<[f32; 2]>();
    while processed < count.min(ui_abi::GRID_AXIS_CAPACITY as u32) && offset < limit {
        // The loop bounds keep the record inside the fixed Wasm buffer.
        let record = unsafe { buffer.add(processed as usize) };
        let extent = unsafe { record.read() }[0];
        let next = offset + extent;
        let (position, end) = if rtl != 0 {
            (origin - next, origin - offset)
        } else {
            (origin + offset, origin + next)
        };
        unsafe { record.write([extent, position]) };
        offset = next;
        processed += 1;
        // Neighboring cells share the edge calculated from the same offset.
        if extent > 0. && (position..end).contains(&pointer) {
            hit = processed;
            break;
        }
    }
    // Zero means no hit; otherwise the hit index is one-based within this batch.
    u64::from(processed) | (u64::from(hit) << 8) | (u64::from(offset.to_bits()) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_outline_button(
    row: i32,
    start: f32,
    extent: f32,
    header_end: f32,
    depth: u32,
    adjacent_depth: u32,
    pointer_x: f32,
    pointer_y: f32,
) -> u64 {
    let size = ui_abi::GRID_OUTLINE_BUTTON_SIZE;
    if depth >= adjacent_depth || extent < 8. {
        return u64::MAX;
    }
    let axis_size = extent.min(size);
    let center = start + (extent - axis_size) / 2.;
    let (x, y) = if row != 0 {
        (header_end - size - 3., center)
    } else {
        (center, header_end - size - 1.)
    };
    let (width, height) = if row != 0 {
        (size, axis_size)
    } else {
        (axis_size, size)
    };
    if !pointer_x.is_nan()
        && !((x..x + width).contains(&pointer_x) && (y..y + height).contains(&pointer_y))
    {
        return u64::MAX;
    }
    u64::from(x.to_bits()) | (u64::from(y.to_bits()) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_drawing_rect(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    scroll_x: f32,
    scroll_y: f32,
    heading_width: f32,
    heading_height: f32,
    viewport: f32,
    rtl: i32,
) -> u64 {
    const PIXELS_PER_POINT: f32 = 1.3333333;
    let offset = (x - scroll_x) * PIXELS_PER_POINT;
    let width = width * PIXELS_PER_POINT;
    let x = if rtl != 0 {
        viewport - heading_width - offset - width
    } else {
        heading_width + offset
    };
    let y = heading_height + (y - scroll_y) * PIXELS_PER_POINT;
    grid_rectangle([x, y, width, height * PIXELS_PER_POINT])
}

fn grid_rectangle(rect: [f32; 4]) -> u64 {
    static mut RECT: [f32; 4] = [0.; 4];
    let output = &raw mut RECT;
    // Wasmi copies the rectangle before invoking this export again.
    unsafe { output.write(rect) };
    (output as u64) | ((core::mem::size_of_val(&rect) as u64) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_inline_colors(base: u32, display: u32, solid_fill: u32) -> u64 {
    const RGB_MASK: u32 = 0x00ff_ffff;
    let ink = if display > RGB_MASK { display } else { base };
    let paper = if solid_fill > RGB_MASK {
        solid_fill
    } else {
        RGB_MASK
    };
    u64::from(ink & RGB_MASK) | (u64::from(paper & RGB_MASK) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_inline_alignment(horizontal: u32, vertical: u32, rtl: i32) -> u32 {
    let horizontal = match horizontal {
        1 => 1,             // Center and center across selection.
        2 => 2,             // Right.
        3 if rtl != 0 => 2, // General on a right-to-left sheet.
        _ => 0,
    };
    horizontal | (vertical << 8)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_inline_font(points: f32, row_height: f32) -> u64 {
    let vertical_padding = 2. * f32::from(ui_abi::GRID_INLINE_PADDING[0]);
    let size = (points * 4. / 3.)
        .max(1.)
        .min(((row_height - vertical_padding) / 1.2).max(1.));
    let line_height = size * 1.2;
    u64::from(size.to_bits()) | (u64::from(line_height.to_bits()) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_inline_editor(
    left: f32,
    top: f32,
    right: f32,
    viewport_bottom: f32,
    start: f32,
    y: f32,
    end: f32,
    bottom: f32,
    minimum_height: f32,
    preferred_width: f32,
    alignment: i32,
) -> u64 {
    let available_height = (viewport_bottom - top).max(1.);
    let minimum_height = minimum_height.max(24.).min(available_height);
    if alignment < 0 {
        return grid_rectangle([left, top, (right - left).clamp(1., 200.), minimum_height]);
    }
    let width = (end - start)
        .max(preferred_width)
        .max(72.)
        .min((right - left).max(1.));
    let x = match alignment {
        1 => (start + end - width) / 2.,
        2 => end - width,
        _ => start,
    };
    let height = (bottom - y).max(minimum_height).min(available_height);
    grid_rectangle([
        x.clamp(left, (right - width).max(left)),
        y.min((viewport_bottom - height).max(top)),
        width,
        height,
    ])
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_drawing_hit(
    x: f32,
    y: f32,
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    cx: f32,
    cy: f32,
    dx: f32,
    dy: f32,
) -> u32 {
    let corners = [[ax, ay], [bx, by], [cx, cy], [dx, dy]];
    let mut negative = false;
    let mut positive = false;
    for ([ax, ay], [bx, by]) in corners.into_iter().zip(corners.into_iter().cycle().skip(1)) {
        let side = (bx - ax) * (y - ay) - (by - ay) * (x - ax);
        negative |= side < 0.;
        positive |= side > 0.;
    }
    u32::from(!(negative && positive))
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_context_commands(
    editable: i32,
    text_cell: i32,
    heading: i32,
    phonetics_visible: i32,
    pivot_value: i32,
) -> u64 {
    use ui_abi::GridContextCommand::{self as C, *};
    let command = |item, enabled| (item as u64 + 1) | (u64::from(enabled) * C::ENABLED);
    let pack = |commands: &[u64]| {
        commands
            .iter()
            .rev()
            .filter(|&&code| code != 0)
            .fold(0, |plan, code| (plan << C::CODE_BITS) | code)
    };
    let editable = editable != 0;
    if heading != 0 {
        use ui_abi::DimensionCommand as D;
        let row = heading & ui_abi::GRID_CONTEXT_ROW_HEADING != 0;
        let available = heading as u32 >> ui_abi::GRID_CONTEXT_HEADING_MASK_SHIFT;
        let enabled = |item| editable && available & (1 << item as u8) != 0;
        return pack(&[
            command(Insert, editable),
            command(Delete, editable),
            command(AutoFit, editable),
            if row { 0 } else { command(FilterColumn, true) },
            command(InsertFormulas, enabled(if row { D::FormulaRows } else { D::FormulaColumns })),
            command(Hide, editable),
            command(Show, editable),
            command(Group, enabled(if row { D::GroupRows } else { D::GroupColumns })),
            command(
                Ungroup,
                enabled(if row { D::UngroupRows } else { D::UngroupColumns }),
            ),
            command(
                ToggleGroup,
                enabled(if row { D::ToggleRows } else { D::ToggleColumns }),
            ),
        ]);
    }
    if !editable {
        return pack(&[
            command(Copy, true),
            if text_cell != 0 {
                command(Phonetics, true)
            } else {
                0
            },
        ]);
    }
    pack(&[
        if pivot_value != 0 {
            command(PivotDetails, true)
        } else {
            0
        },
        command(Edit, editable),
        command(Cut, editable),
        command(Copy, true),
        command(Paste, editable),
        command(Format, editable),
        if text_cell != 0 {
            command(Phonetics, true)
        } else {
            0
        },
        match phonetics_visible {
            0 => command(ShowPhonetics, editable),
            1 => command(HidePhonetics, editable),
            _ => 0,
        },
        command(Clear, editable),
        command(ClearFormatting, editable),
    ])
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_context_label(command: u32, row: i32, editable: i32) -> u64 {
    use ui_abi::GridContextCommand::*;
    let Some(command) = ui_abi::GridContextCommand::ALL.get(command as usize) else {
        return 0;
    };
    word_decoration_string(match command {
        Edit => "セルを編集",
        PivotDetails => "明細を表示",
        Cut => "切り取り",
        Copy => "コピー",
        SelectVisibleCells => "可視セルを選択",
        CopyVisibleValues => "表示セルの値をコピー",
        PasteVisibleValues => "表示セルに値貼付",
        Paste => "貼り付け",
        PasteStyles => "書式のみ貼り付け",
        PasteWidths => "列幅のみ貼り付け",
        PasteHeights => "行高のみ貼り付け",
        PasteLayout => "書式と寸法を貼付",
        PasteValueFormat => "値と表示形式",
        PasteFormulaFormat => "数式と表示形式",
        PasteValues => "値のみ貼り付け",
        PasteTransposedValues => "行列入替で値貼付",
        PasteNonBlankValues => "空白を除き値貼付",
        PasteTransposed => "行列入替で貼り付け",
        PasteFormulas => "数式・定数の貼付",
        InsertCopiedRows => "行を挿入して貼付",
        InsertCopiedColumns => "列を挿入して貼付",
        Clear => "内容を消去",
        ClearFormatting => "書式解除",
        Format => "セルの書式",
        Phonetics if editable == 0 => "ふりがなを確認",
        Phonetics => "ふりがなを編集",
        ShowPhonetics => "ふりがなを表示",
        HidePhonetics => "ふりがなを隠す",
        Insert if row != 0 => "行を挿入",
        InsertFormulas if row != 0 => "数式付きで行を挿入",
        InsertFormulas => "数式付きで列を挿入",
        Delete if row != 0 => "行を削除",
        AutoFit if row != 0 => "行高を自動調整",
        Hide if row != 0 => "行を隠す",
        Show if row != 0 => "行を表示",
        Group if row != 0 => "行をグループ化",
        Ungroup if row != 0 => "行グループ解除",
        Insert => "列を挿入",
        Delete => "列を削除",
        AutoFit => "列幅を自動調整",
        Hide => "列を隠す",
        Show => "列を表示",
        Group => "列をグループ化",
        Ungroup => "列グループ解除",
        FreezeThrough if row != 0 => "この行まで固定",
        FreezeThrough => "この列まで固定",
        UnfreezeAxis if row != 0 => "行の固定を解除",
        UnfreezeAxis => "列の固定を解除",
        RepeatFrozenAxis if row != 0 => "固定行を各頁に印刷",
        RepeatFrozenAxis => "固定列を各頁に印刷",
        ToggleGroup => "折りたたむ／展開",
        FilterColumn => "値で絞り込む  ›",
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_context_open_allowed(
    kind: i32,
    chart: i32,
    preview: i32,
    browser: i32,
) -> i32 {
    i32::from(kind == 0 && chart == 0 && preview == 0 && browser == 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_context_selection_actions(
    top: u32,
    left: u32,
    bottom: u32,
    right: u32,
    row: u32,
    column: u32,
    blocked: i32,
    editing: i32,
) -> u32 {
    if blocked != 0 || !(top..=bottom).contains(&row) || !(left..=right).contains(&column) {
        return 0;
    }
    ui_abi::GRID_CONTEXT_KEEP | (u32::from(editing != 0) * ui_abi::GRID_CONTEXT_COMMIT)
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_fill_picker(longest_label: u32) -> u64 {
    let text_size = ui_abi::RIBBON_COMMAND_TEXT_SIZE;
    let horizontal_padding = 6;
    let width = longest_label
        .saturating_mul(u32::from(text_size))
        .saturating_add(32)
        .clamp(96, u16::MAX.into()) as u16;
    let [low, high] = width.to_le_bytes();
    u64::from_le_bytes([low, high, text_size, horizontal_padding, 4, 52, 118, 85])
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_context_style() -> u64 {
    u64::from_le_bytes([
        GRID_CONTEXT_ITEM_HEIGHT,
        16,
        GRID_CONTEXT_PADDING,
        4,
        12,
        222,
        234,
        248,
    ])
}

const GRID_CONTEXT_ITEM_HEIGHT: u8 = 34;
const GRID_CONTEXT_PADDING: u8 = 4;

#[unsafe(no_mangle)]
pub extern "C" fn grid_context_horizontal_bounds(anchor: f32, viewport: f32, desired: f32) -> u64 {
    let viewport = viewport.max(0.);
    let width = desired.clamp(0., viewport);
    let x = anchor.clamp(0., viewport - width);
    u64::from(x.to_bits()) | (u64::from(width.to_bits()) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_context_vertical_bounds(
    anchor_top: f32,
    anchor_bottom: f32,
    viewport_height: f32,
    menu_height: f32,
) -> u64 {
    let viewport_height = viewport_height.max(0.);
    let menu_height = menu_height.clamp(0., viewport_height);
    let available_below = viewport_height - anchor_bottom.clamp(0., viewport_height);
    let available_above = anchor_top.clamp(0., viewport_height);
    let y = if menu_height <= available_below || available_below > available_above {
        anchor_bottom
    } else {
        anchor_top - menu_height
    };
    // Let the menu cross the anchor when neither side can show all its commands.
    let y = y.clamp(0., viewport_height - menu_height);
    u64::from(y.to_bits()) | (u64::from(menu_height.to_bits()) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_context_key_item(
    enabled: u32,
    count: u32,
    mut active: i32,
    key: u32,
) -> i32 {
    let count = count.min(u32::BITS);
    if count == 0 || enabled == 0 {
        return -1;
    }
    use ui_abi::{KEY_ARROW_DOWN, KEY_ARROW_UP, KEY_END, KEY_HOME};
    if key == u32::from(b'\r') {
        return if (0..count as i32).contains(&active) && enabled & (1 << active) != 0 {
            active
        } else {
            -1
        };
    }
    if matches!(key, KEY_HOME | KEY_END) {
        active = -1;
    }
    if !matches!(key, KEY_ARROW_UP | KEY_ARROW_DOWN | KEY_HOME | KEY_END) {
        return -1;
    }
    let backwards = matches!(key, KEY_ARROW_UP | KEY_END);
    let active = u32::try_from(active).ok().filter(|&index| index < count);
    let start = match active {
        Some(index) if backwards => (index + count - 1) % count,
        Some(index) => (index + 1) % count,
        None if backwards => count - 1,
        None => 0,
    };
    (0..count)
        .map(|step| {
            if backwards {
                (start + count - step) % count
            } else {
                (start + step) % count
            }
        })
        .find(|&index| enabled & (1 << index) != 0)
        .map_or(-1, |index| index as i32)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_context_reveal_offset(
    index: u32,
    offset: f32,
    viewport_height: f32,
    content_height: f32,
) -> f32 {
    let item_height = f32::from(GRID_CONTEXT_ITEM_HEIGHT);
    let top = index as f32 * item_height;
    let bottom = top + item_height;
    let next = if top < offset || viewport_height < item_height {
        top
    } else if bottom > offset + viewport_height {
        bottom - viewport_height
    } else {
        return -1.;
    };
    next.clamp(0., (content_height - viewport_height).max(0.))
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_handle_release(has_target: i32, over_handle: i32, double_click: i32) -> u32 {
    if has_target != 0 {
        ui_abi::GRID_HANDLE_APPLY_DRAG
    } else if over_handle == 0 {
        ui_abi::GRID_HANDLE_CLEAR_CLICK
    } else if double_click != 0 {
        ui_abi::GRID_HANDLE_DOUBLE_CLICK
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_dimension_resize(
    coordinate: f32,
    start: f32,
    edge: f32,
    original: f32,
    pixels_per_point: f32,
    column: i32,
) -> u64 {
    let delta = coordinate - start;
    if delta.abs() < 3. {
        return u64::MAX;
    }
    let (min, max) = if column != 0 {
        (ui_abi::MIN_COLUMN_WIDTH, ui_abi::MAX_COLUMN_WIDTH)
    } else {
        (8., 600.)
    };
    let size = (original + delta / pixels_per_point).clamp(min, max);
    let guide = edge + (size - original) * pixels_per_point;
    u64::from(size.to_bits()) | (u64::from(guide.to_bits()) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn formula_ruby_preview(
    has_reading: i32,
    visible: i32,
    editable: i32,
    inline: i32,
) -> u64 {
    use ui_abi::{FORMULA_RUBY_ADD, FORMULA_RUBY_HIDDEN, FORMULA_RUBY_VISIBLE};
    let can_edit = editable != 0 && inline == 0;
    let caption = if has_reading != 0 {
        if visible != 0 {
            FORMULA_RUBY_VISIBLE
        } else {
            FORMULA_RUBY_HIDDEN
        }
    } else if can_edit {
        FORMULA_RUBY_ADD
    } else {
        0
    };
    u64::from_le_bytes([
        caption,
        u8::from(has_reading != 0 && can_edit),
        9,
        30,
        13,
        4,
        7,
        6,
    ])
}

#[unsafe(no_mangle)]
pub extern "C" fn formula_bar_label(mode: u32, detail: i32) -> u64 {
    use ui_abi::{FORMULA_RUBY_ADD, FORMULA_RUBY_HIDDEN, FORMULA_RUBY_VISIBLE};
    let label = match (mode as u8, detail != 0) {
        (id, _) if id >= ui_abi::FUNCTION_BASE => ui_abi::FUNCTION_GUIDES
            .get((id - ui_abi::FUNCTION_BASE) as usize)
            .map_or("", |(_, guide)| *guide),
        (ui_abi::FORMULA_LIST_CHOICE, _) => "候補",
        (ui_abi::FORMULA_AGGREGATE, false) => "集計",
        (ui_abi::FORMULA_AGGREGATE, true) => "選択範囲の平均・数値の件数・最大値・最小値・データ件数（文字を含む）を挿入",
        (id, _) if id == ui_abi::FORMULA_AGGREGATE + ui_abi::QuickAggregate::Average as u8 => "平均",
        (id, _) if id == ui_abi::FORMULA_AGGREGATE + ui_abi::QuickAggregate::Count as u8 => "数値の件数",
        (id, _) if id == ui_abi::FORMULA_AGGREGATE + ui_abi::QuickAggregate::CountA as u8 => "データ件数",
        (id, _) if id == ui_abi::FORMULA_AGGREGATE + ui_abi::QuickAggregate::Max as u8 => "最大値",
        (id, _) if id == ui_abi::FORMULA_AGGREGATE + ui_abi::QuickAggregate::Min as u8 => "最小値",
        (id, _) if id == ui_abi::FORMULA_AGGREGATE + ui_abi::QuickAggregate::Sum as u8 => "合計",
        (ui_abi::FORMULA_RUBY_UPDATE, false) => "ルビ更新",
        (ui_abi::FORMULA_RUBY_UPDATE, true) => "右列の読みで既存のルビを更新します。空欄・非表示行・親文字の範囲が異なるセルは変更しません",
        (ui_abi::FORMULA_RUBY_COLUMN, false) => "右列からルビ",
        (ui_abi::FORMULA_RUBY_COLUMN, true) => "右列の読みを左列に追加します。既存のルビと非表示行は保持します",
        (FORMULA_RUBY_ADD, false) => "ルビを追加",
        (FORMULA_RUBY_ADD, true) => "アクティブセルに読み仮名を追加します",
        (FORMULA_RUBY_VISIBLE, false) => "ルビ",
        (FORMULA_RUBY_VISIBLE, true) => "隠す",
        (FORMULA_RUBY_HIDDEN, false) => "ルビ非表示",
        (FORMULA_RUBY_HIDDEN, true) => "表示",
        _ => "",
    };
    (label.as_ptr() as u64) | ((label.len() as u64) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_fill_handle(
    edge_x: f32,
    edge_y: f32,
    left: f32,
    right: f32,
    height: f32,
) -> u64 {
    let size = ui_abi::GRID_FILL_HANDLE_SIZE;
    if right - left < size
        || height < size
        || !(left..=right).contains(&edge_x)
        || !(0. ..=height).contains(&edge_y)
    {
        return u64::MAX;
    }
    let x = (edge_x - size / 2.).clamp(left, right - size);
    let y = (edge_y - size / 2.).clamp(0., height - size);
    u64::from(x.to_bits()) | (u64::from(y.to_bits()) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_fill_handle_hit(
    x: f32,
    y: f32,
    handle_x: f32,
    handle_y: f32,
    left: f32,
    top: f32,
    right: f32,
    rtl: i32,
) -> i32 {
    let size = ui_abi::GRID_FILL_HANDLE_SIZE;
    let (low, high) = if rtl != 0 {
        (handle_x, (handle_x + size + 2.).min(right))
    } else {
        ((handle_x - 2.).max(left), handle_x + size)
    };
    let top = (handle_y - 2.).max(top);
    i32::from((low..high).contains(&x) && (top..handle_y + size).contains(&y))
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_fill_range(
    row: u32,
    column: u32,
    top: u32,
    left: u32,
    bottom: u32,
    right: u32,
) -> u64 {
    let distance =
        |index: u32, first: u32, last: u32| index as i32 - index.clamp(first, last) as i32;
    let rows = distance(row, top, bottom);
    let columns = distance(column, left, right);
    let (first, last, horizontal) = if rows == 0 && columns == 0 {
        return 0;
    } else if rows.unsigned_abs() >= columns.unsigned_abs() {
        if rows < 0 {
            (row, top - 1, false)
        } else {
            (bottom + 1, row, false)
        }
    } else if columns < 0 {
        (column, left - 1, true)
    } else {
        (right + 1, column, true)
    };
    u64::from(first) | (u64::from(last) << 32) | (u64::from(horizontal) << 63)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_reveal_axis(
    target: u32,
    frozen: u32,
    first: u32,
    viewport: f32,
    distance: f64,
    extent: f64,
) -> u32 {
    let viewport = f64::from(viewport);
    if target > frozen
        && (target < first
            || (target > first
                && viewport > 0.
                && (distance >= viewport || distance + extent.min(viewport) > viewport)))
    {
        target - 1
    } else {
        u32::MAX
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_neighbor_span(first: u32, last: u32, limit: u32, backwards: i32) -> u64 {
    let (low, high) = if backwards != 0 {
        (1, first.saturating_sub(1))
    } else if last < limit {
        (last + 1, limit)
    } else {
        return 0;
    };
    if low > high {
        0
    } else {
        u64::from(low) | (u64::from(high) << 32)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_commit_navigation(
    mode: u32,
    composing: i32,
    inline: i32,
    tab_allowed: i32,
) -> u32 {
    use ui_abi::*;
    if composing != 0 {
        return 0;
    }
    let [row, column, focus] = match mode {
        GRID_COMMIT_APPLY => [0, 0, 0],
        GRID_COMMIT_ENTER => [1, 0, u8::from(inline != 0)],
        GRID_COMMIT_BACKENTER => [u8::MAX, 0, u8::from(inline != 0)],
        GRID_COMMIT_TAB if tab_allowed != 0 => [0, 1, 1],
        GRID_COMMIT_BACKTAB if tab_allowed != 0 => [0, u8::MAX, 1],
        _ => return 0,
    };
    u32::from_le_bytes([1, row, column, focus])
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_cell_click_matches(
    dx: f32,
    dy: f32,
    elapsed_nanos: u64,
    same_cell: i32,
) -> i32 {
    i32::from(same_cell != 0 && elapsed_nanos <= 650_000_000 && dx * dx + dy * dy < 36.)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_cell_drag_update(previous_hit: i32, leaves_click: i32) -> u32 {
    if previous_hit != 0 {
        return 0;
    }
    ui_abi::GRID_CELL_DRAG_EXTEND
        | (u32::from(leaves_click != 0) * ui_abi::GRID_CELL_DRAG_CLEAR_CLICK)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_cell_release(same_cell: i32, edit_on_release: i32) -> u32 {
    if same_cell == 0 {
        ui_abi::GRID_CELL_RELEASE_DRAG
    } else if edit_on_release != 0 {
        ui_abi::GRID_CELL_RELEASE_EDIT
    } else {
        ui_abi::GRID_CELL_RELEASE_SELECT
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_pointer(event: i32, target: i32, context: i32) -> u32 {
    use ui_abi::{
        GRID_POINTER_COMMAND, GRID_POINTER_DRAGGING, GRID_POINTER_FORMULA, GRID_POINTER_SHIFT, GridPointerAction as A,
        GridPointerEvent as E, GridTarget as T,
    };
    if target == T::ActivePageBreak as i32 {
        let action = match event {
            id if id == E::Move as i32 => A::UpdatePageBreakDrag,
            id if id == E::Release as i32 => A::FinishPageBreakDrag,
            id if id == E::Cancel as i32 => A::CancelPageBreakDrag,
            _ => A::CapturePageBreakDrag,
        };
        return u32::from(action as u8);
    }
    let dragging = context & GRID_POINTER_DRAGGING != 0;
    let (action, dragging) = match event {
        id if id == E::Release as i32 => (
            if dragging {
                A::FinishSelection
            } else {
                A::None
            },
            false,
        ),
        id if id == E::Press as i32 => match target {
            id if id == T::Outline as i32 => (A::ToggleOutline, false),
            id if id == T::PreviewPage as i32 => (A::SelectPreviewPage, false),
            id if id == T::PageBreak as i32 => (A::BeginPageBreakDrag, false),
            id if id == T::Drawing as i32 => (A::SelectDrawing, dragging),
            id if id == T::Cell as i32 => {
                let action = if context & GRID_POINTER_SHIFT != 0 {
                    A::ShiftSelectCell
                } else if context & GRID_POINTER_FORMULA != 0 {
                    if context & GRID_POINTER_COMMAND != 0 {
                        A::AppendFormulaCell
                    } else {
                        A::SelectFormulaCell
                    }
                } else if context & GRID_POINTER_COMMAND != 0 {
                    A::AddSelection
                } else {
                    A::SelectCell
                };
                (action, true)
            }
            _ => (A::None, dragging),
        },
        id if id == E::Move as i32 && dragging && target == T::Cell as i32 => {
            (A::ExtendSelection, true)
        }
        _ => (A::None, dragging),
    };
    u32::from(action as u8) | (u32::from(dragging) << 8)
}

#[unsafe(no_mangle)]
pub extern "C" fn preview_wheel(
    x: f32,
    y: f32,
    remainder: f32,
    pixels: i32,
    scroll: u32,
    zoom: i32,
) -> u64 {
    if !matches!(
        ui_abi::PreviewScroll::from_code(scroll),
        Some(ui_abi::PreviewScroll::None | ui_abi::PreviewScroll::Horizontal)
    ) {
        return u64::from(remainder.to_bits()) << 32;
    }
    if !(x.is_finite() && y.is_finite() && y.abs() > x.abs()) {
        return 0;
    }
    let (steps, remainder) = if pixels != 0 || zoom != 0 {
        const PIXELS_PER_PAGE: f32 = 80.;
        let unit = GRID_WHEEL_PIXELS_PER_STEP;
        let total = remainder
            + y * if pixels != 0 {
                unit / PIXELS_PER_PAGE
            } else {
                unit
            };
        if !total.is_finite() {
            return 0;
        }
        (grid_wheel(total, 1), total % unit)
    } else {
        (grid_wheel(y, 0), 0.)
    };
    let steps = if zoom != 0 { steps } else { steps.signum() };
    u64::from(steps as u32) | (u64::from(remainder.to_bits()) << 32)
}

const GRID_WHEEL_PIXELS_PER_STEP: f32 = 10.;

fn grid_wheel(y: f32, pixels: i32) -> i32 {
    if pixels != 0 {
        (-y / GRID_WHEEL_PIXELS_PER_STEP) as i32
    } else {
        (-y * 3.) as i32
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_address_width(address_bytes: u32) -> u32 {
    address_bytes.saturating_mul(10).saturating_add(16).clamp(126, 240)
}

fn grid_edge_scroll(position: f32, start: f32, end: f32, reversed: i32) -> i32 {
    if start >= end {
        return 0;
    }
    // Both edges are reachable without moving through a header or scrollbar.
    let margin = 6.0_f32.min((end - start) / 4.);
    let (direction, distance) = if position < start {
        (-1, start - position)
    } else if position >= end {
        (1, position - end)
    } else if position < start + margin {
        (-1, 0.)
    } else if position >= end - margin {
        (1, 0.)
    } else {
        return 0;
    };
    let step = direction * (1 + (distance / 48.).min(3.) as i32);
    if reversed == 0 { step } else { -step }
}

fn grid_break_hit_rank(
    x: f32,
    y: f32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    flags: u32,
    span: u32,
) -> u64 {
    let column = flags & 1 != 0;
    let distance = if column && (y1..=y2).contains(&y) {
        (x - x1).abs()
    } else if !column && (x1..=x2).contains(&x) {
        (y - y1).abs()
    } else {
        return u64::MAX;
    };
    if distance <= 4. {
        // Nonnegative float bits sort by distance, then manual guides sort before automatic.
        let automatic = u64::from(flags & 2 != 0);
        (u64::from(distance.to_bits()) << 32)
            | (automatic << 31)
            | (u64::from(span.min(0x1ff_ffff)) << 6)
    } else {
        u64::MAX
    }
}

static mut GRID_BREAK_HITS: [[u32; 6]; ui_abi::GRID_AXIS_CAPACITY] =
    [[0; 6]; ui_abi::GRID_AXIS_CAPACITY];

#[unsafe(no_mangle)]
pub extern "C" fn grid_break_hits_buffer() -> u32 {
    (&raw mut GRID_BREAK_HITS) as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_break_hits(count: u32, x: f32, y: f32, previous: u64) -> u64 {
    let buffer = (&raw const GRID_BREAK_HITS).cast::<[u32; 6]>();
    let mut best = previous;
    let mut result = u64::MAX;
    for slot in 0..(count as usize).min(ui_abi::GRID_AXIS_CAPACITY) {
        let [x1, y1, x2, y2, flags, span] = unsafe { buffer.add(slot).read() };
        let rank = grid_break_hit_rank(
            x,
            y,
            f32::from_bits(x1),
            f32::from_bits(y1),
            f32::from_bits(x2),
            f32::from_bits(y2),
            flags,
            span,
        );
        if rank < best {
            best = rank;
            result = rank | slot as u64;
        }
    }
    result
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_page_label_hit(x: f32, y: f32, cx: f32, cy: f32, width: f32) -> i32 {
    let height = ui_abi::GRID_PAGE_LABEL_HEIGHT;
    let left = cx - width / 2.;
    let top = cy - height / 2.;
    i32::from((left..left + width).contains(&x) && (top..top + height).contains(&y))
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_page_label_center(
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    width: f32,
) -> u64 {
    if right - left < width + 4. || bottom - top < ui_abi::GRID_PAGE_LABEL_HEIGHT + 4. {
        return u64::MAX;
    }
    let x = (left + right) / 2.;
    let y = (top + bottom) / 2.;
    u64::from(x.to_bits()) | (u64::from(y.to_bits()) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_break_drop(
    from: u32,
    to: u32,
    automatic: i32,
    has_span: i32,
    multiple_areas: i32,
) -> u32 {
    use ui_abi::*;
    if to == 0 || to == from {
        return 0;
    }
    match (automatic != 0, has_span != 0, multiple_areas != 0) {
        (true, true, true) => GRID_BREAK_PIN_PARTIAL,
        (true, _, _) => GRID_BREAK_PIN_WHOLE,
        (false, true, _) => GRID_BREAK_MOVE_PARTIAL,
        (false, false, _) => GRID_BREAK_MOVE_WHOLE,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_break_drag_target_allowed(
    coordinate: f32,
    origin: f32,
    low: f32,
    high: f32,
    viewport_scrolled: i32,
) -> i32 {
    i32::from(
        (low..=high).contains(&coordinate)
            && (viewport_scrolled != 0 || grid_break_drag_moved(coordinate, origin)),
    )
}

fn grid_break_drag_moved(position: f32, origin: f32) -> bool {
    (position - origin).abs() > 4.
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_break_drag_scroll(
    position: f32,
    origin: f32,
    start: f32,
    end: f32,
    reversed: i32,
) -> i32 {
    if grid_break_drag_moved(position, origin) {
        grid_edge_scroll(position, start, end, reversed)
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_drag_edge(position: f32, start: f32, end: f32, reversed: i32) -> u64 {
    let step = grid_edge_scroll(position, start, end, reversed);
    let target = if start < end {
        position.clamp(start, end.next_down().max(start))
    } else {
        start
    };
    u64::from(target.to_bits()) | (u64::from(step as u32) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_clamp_drag_point(
    x: f32,
    y: f32,
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
) -> u64 {
    if !(left < right && top < bottom) {
        return u64::MAX;
    }
    let x = x.clamp(left, right.next_down());
    let y = y.clamp(top, bottom.next_down());
    u64::from(x.to_bits()) | (u64::from(y.to_bits()) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_frozen_drag_step(
    step: i32,
    index: u32,
    frozen: u32,
    position: f32,
    start: f32,
    end: f32,
) -> i32 {
    if index > frozen {
        step
    } else if position >= start && position < end {
        0
    } else {
        // Only allow scrolling back past the leading edge of a frozen pane.
        step.min(0)
    }
}

// Retain distance-based control for short drags. Long vertical selections
// need more travel than horizontal ones, especially in maximized windows.
#[unsafe(no_mangle)]
pub extern "C" fn grid_held_selection_step(step: i32, held_ms: u32, horizontal: i32) -> i32 {
    let speed = match held_ms {
        0..850 => 1,
        850..1700 => 2,
        1700..3000 => 4,
        _ => 8,
    };
    let cap = if horizontal != 0 { 4 } else { 12 };
    step.saturating_mul(speed).clamp(-cap, cap)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_edge_scroll_progress(
    rows: i32,
    columns: i32,
    previous_rows: i32,
    previous_columns: i32,
    origin: u64,
    previous_origin: u64,
) -> u64 {
    let after_attempt = |step: i32, previous: i32, position, previous_position| {
        if position == previous_position && step.signum() == previous.signum() {
            0
        } else {
            step
        }
    };
    let rows = after_attempt(rows, previous_rows, origin as u32, previous_origin as u32);
    let columns = after_attempt(
        columns,
        previous_columns,
        (origin >> 32) as u32,
        (previous_origin >> 32) as u32,
    );
    u64::from(rows as u32) | (u64::from(columns as u32) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_scroll_thumb(offset: u32, maximum: u32, length: f32, reversed: i32) -> u64 {
    let size = (length * 0.1).clamp(22., 64.).min(length);
    let fraction = offset.min(maximum) as f32 / maximum.max(1) as f32;
    let start = (length - size)
        * if reversed != 0 {
            1. - fraction
        } else {
            fraction
        };
    u64::from(start.to_bits()) | (u64::from(size.to_bits()) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_scroll_track(position: f32, start: f32, size: f32, reversed: i32) -> i32 {
    let direction = if position < start {
        -1
    } else if position > start + size {
        1
    } else {
        0
    };
    if reversed != 0 { -direction } else { direction }
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_scroll_seek(
    coordinate: f32,
    grab: f32,
    travel: f32,
    maximum: u32,
    reversed: i32,
) -> u32 {
    if travel <= 0. {
        return 0;
    }
    let fraction = ((coordinate - grab) / travel).clamp(0., 1.);
    let fraction = if reversed != 0 {
        1. - fraction
    } else {
        fraction
    };
    (fraction * maximum as f32 + 0.5) as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_wheel_columns(step: i32, space: f32, a: f32, b: f32, c: f32) -> i32 {
    // Always allow one column, even when it fills the entire viewport.
    let count = if a + b > space {
        1
    } else if a + b + c > space {
        2
    } else {
        3
    };
    step / 3 * count + (step % 3).clamp(-count, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn grid_wheel_axes(
    x: f32,
    y: f32,
    horizontal: f32,
    vertical: f32,
    pixels: i32,
    mode: i32,
    rtl: i32,
    idle_ms: f32,
) -> u64 {
    static mut WHEEL: [u32; 4] = [0; 4];
    const GESTURE_IDLE_MS: f32 = 400.;
    let (horizontal, vertical) = if idle_ms >= GESTURE_IDLE_MS {
        (0., 0.)
    } else {
        (horizontal, vertical)
    };
    let zoom = mode == ui_abi::GRID_WHEEL_ZOOM;
    let (x, y) = match mode {
        ui_abi::GRID_WHEEL_ZOOM => (0., if y.abs() > x.abs() { y } else { 0. }),
        ui_abi::GRID_WHEEL_HORIZONTAL => (if y.abs() > x.abs() { y } else { x }, 0.),
        ui_abi::GRID_WHEEL_ROW_SCROLLBAR => (0., y),
        ui_abi::GRID_WHEEL_COLUMN_SCROLLBAR if x.abs() > y.abs() => (x, 0.),
        // Physical horizontal input follows the sheet direction. A vertical
        // wheel over the column scrollbar always follows logical column order.
        ui_abi::GRID_WHEEL_COLUMN_SCROLLBAR => (if rtl != 0 { -y } else { y }, 0.),
        _ => (x, y),
    };
    let x = if rtl != 0 { -x } else { x };
    let axis = |delta: f32, remainder: f32, pixels_per_step: f32| {
        let delta = if zoom {
            const PIXELS_PER_ZOOM_STEP: f32 = 40.;
            delta
                * if pixels == 0 {
                    pixels_per_step
                } else {
                    pixels_per_step / PIXELS_PER_ZOOM_STEP
                }
        } else if pixels == 0 {
            delta * (3. * pixels_per_step)
        } else {
            delta
        };
        let total = remainder + delta;
        if !total.is_finite() {
            return (0, remainder);
        }
        ((-total / pixels_per_step) as i32, total % pixels_per_step)
    };
    // Default sheet columns are 64 logical units wide and rows are 20 units high.
    // Apply that ratio to pixel input so a small diagonal gesture does not leap sideways.
    const PIXELS_PER_COLUMN: f32 = 32.;
    let (columns, horizontal) = axis(x, horizontal, PIXELS_PER_COLUMN);
    let (rows, vertical) = axis(y, vertical, GRID_WHEEL_PIXELS_PER_STEP);
    let report = [
        columns as u32,
        rows as u32,
        horizontal.to_bits(),
        vertical.to_bits(),
    ];
    let output = core::ptr::addr_of_mut!(WHEEL);
    unsafe { output.write(report) };
    (output as u64) | ((core::mem::size_of_val(&report) as u64) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_sections(document_kind: i32, available: i32) -> u64 {
    use ui_abi::SectionGroup::*;
    let mut plan = 0;
    let mut shift = 0;
    let mut append = |group| {
        plan |= (group as u64) << shift;
        shift += 4;
    };
    if document_kind == 2 {
        for group in [
            SlidePrint,
            SlidePdf,
            SlideSize,
            SlidePaper,
            SlideMargins,
            SlideTarget,
            SlideHandout,
        ] {
            append(group);
        }
    } else if document_kind == 1 {
        for group in [
            LineNumbers,
            TabInterval,
            TabStops,
            SectionBreak,
            PageNumber,
            PageAlignment,
            Gutter,
            Columns,
        ] {
            if available & (1 << group as i32) != 0 {
                append(group);
            }
        }
    }
    plan
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}

#[unsafe(no_mangle)]
pub extern "C" fn workspace_layout(kind: i32, flags: i32) -> u64 {
    use ui_abi::{
        WORKSPACE_FILES, WORKSPACE_NOTES, WORKSPACE_NOTES_EDITABLE, WORKSPACE_PREVIEW,
        WORKSPACE_SLIDE_CANVAS, WorkspacePane::*,
    };
    let pane = if flags & WORKSPACE_FILES != 0 {
        Files
    } else if flags & WORKSPACE_PREVIEW != 0 {
        PrintPreview
    } else {
        match kind {
            0 => Spreadsheet,
            1 => Word,
            _ if flags & WORKSPACE_SLIDE_CANVAS != 0 => SlideCanvas,
            _ if flags & WORKSPACE_NOTES == 0 => Slides,
            _ if flags & WORKSPACE_NOTES_EDITABLE != 0 => SlideNotes,
            _ => ReadOnlySlideNotes,
        }
    };
    use ui_abi::{STATUS_CHARACTERS, STATUS_NOTICE, STATUS_PREVIEW, STATUS_RUBY, STATUS_SHEET, STATUS_WARNINGS};
    let status = match pane {
        Spreadsheet => [STATUS_SHEET, STATUS_NOTICE, STATUS_WARNINGS, 0],
        PrintPreview => [STATUS_NOTICE, STATUS_PREVIEW, STATUS_WARNINGS, 0],
        Word => [STATUS_CHARACTERS, STATUS_NOTICE, STATUS_RUBY, STATUS_WARNINGS],
        _ => [STATUS_NOTICE, STATUS_WARNINGS, 0, 0],
    };
    u64::from_le_bytes([
        pane as u8, 18, 10, 5, status[0], status[1], status[2], status[3],
    ])
}

#[unsafe(no_mangle)]
pub extern "C" fn close_confirmation(index: u32) -> u64 {
    use ui_abi::{CLOSE_CANCEL, CLOSE_DISCARD, CLOSE_SAVE};
    let Ok(index) = u8::try_from(index) else {
        return word_decoration_string("");
    };
    word_decoration_string(match index {
        0 => "「{title}」に未保存の変更があります",
        CLOSE_SAVE => "保存して閉じる",
        CLOSE_DISCARD => "破棄して閉じる",
        CLOSE_CANCEL => "戻る",
        _ => "",
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn close_confirmation_layout() -> u64 {
    use ui_abi::{CLOSE_CANCEL, CLOSE_DANGER, CLOSE_DISCARD, CLOSE_SAVE};
    u64::from_le_bytes([
        12,
        11,
        10,
        5,
        10,
        CLOSE_SAVE,
        CLOSE_DISCARD | CLOSE_DANGER,
        CLOSE_CANCEL,
    ])
}

#[unsafe(no_mangle)]
pub extern "C" fn workspace_regions(accessories: u32, closing: i32, warnings: i32) -> u32 {
    use ui_abi::*;
    let mut plan = 0;
    let mut shift = 0;
    let mut push = |region: usize| {
        plan |= (region as u32) << shift;
        shift += 4;
    };
    push(WORKSPACE_REGION_RIBBON);
    if accessories & WORKSPACE_PRINT_WARNING != 0 {
        push(WORKSPACE_REGION_PRINT_WARNING);
    }
    if accessories & WORKSPACE_CELL_PALETTE != 0 {
        push(WORKSPACE_REGION_PALETTE);
    }
    if closing != 0 {
        push(WORKSPACE_REGION_CLOSE);
    }
    push(WORKSPACE_REGION_CONTENT);
    if warnings != 0 {
        push(WORKSPACE_REGION_WARNINGS);
    }
    push(WORKSPACE_REGION_STATUS);
    plan
}

#[unsafe(no_mangle)]
pub extern "C" fn print_warning_panel(field: u32) -> u64 {
    match field {
        0 => u64::from_le_bytes([13, 8, 5, 10, 255, 246, 221, 0]),
        1 => word_decoration_string("繰り返し見出しを解決できません"),
        2 => word_decoration_string("選択範囲をプレビュー"),
        3 => word_decoration_string("ページ レイアウト"),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn workspace_accessories(kind: i32, state: u32) -> u32 {
    use ui_abi::*;
    if kind != 0 || state & (ACCESSORY_BROWSER | ACCESSORY_CHART_SHEET) != 0 {
        return 0;
    }
    let editing = state & (ACCESSORY_PREVIEW | ACCESSORY_READ_ONLY) == 0;
    let warning = state & ACCESSORY_UNRESOLVED_TITLES != 0;
    let mut plan = 0;
    if warning {
        plan |= WORKSPACE_PRINT_WARNING;
        if editing && state & ACCESSORY_PAGE_LAYOUT == 0 {
            plan |= WORKSPACE_PRINT_SETTINGS;
        }
    }
    if editing && state & ACCESSORY_PALETTE_REQUESTED != 0 {
        plan |= WORKSPACE_CELL_PALETTE;
    }
    plan
}

#[unsafe(no_mangle)]
pub extern "C" fn slide_workspace_layout(pane: u32, has_slide: u32, read_only: u32) -> u64 {
    use ui_abi::WorkspacePane;
    let editable = has_slide != 0 && read_only == 0;
    let values = match pane {
        code if code == WorkspacePane::Slides as u32 => {
            [16, 20, 4, 10, 6, 10, 1, u8::from(editable)]
        }
        code if code == WorkspacePane::SlideNotes as u32 => {
            [12, 16, 6, 10, 0, 0, 8, u8::from(editable)]
        }
        code if code == WorkspacePane::ReadOnlySlideNotes as u32 => [12, 16, 6, 10, 0, 0, 8, 0],
        _ => return 0,
    };
    u64::from_le_bytes(values)
}

#[unsafe(no_mangle)]
pub extern "C" fn slide_edit_preview(width: f32, height: f32) -> u32 {
    // Keep at least 360 logical pixels for the text pane at the default split.
    u32::from_le_bytes([42, 58, 6, u8::from(width >= 900. && height >= 460.)])
}

#[unsafe(no_mangle)]
pub extern "C" fn slide_notes_portions() -> u32 {
    u32::from_le_bytes([2, 0, 1, 0])
}

#[unsafe(no_mangle)]
pub extern "C" fn slide_notes_image_size(
    width: u32,
    height: u32,
    viewport_width: f32,
    viewport_height: f32,
) -> u64 {
    if width == 0
        || height == 0
        || !viewport_width.is_finite()
        || !viewport_height.is_finite()
        || viewport_width <= 0.
        || viewport_height <= 0.
    {
        return 0;
    }
    // Retain resolution for high-DPI screens, but prefilter large reductions.
    let scale = 1.5 * (viewport_width / width as f32).min(viewport_height / height as f32);
    if scale >= 0.75 {
        return 0;
    }
    let width = ((width as f32 * scale + 0.5) as u32).max(1);
    let height = ((height as f32 * scale + 0.5) as u32).max(1);
    u64::from(width) | (u64::from(height) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn slide_workspace_label(part: u32) -> u64 {
    word_decoration_string(match part {
        0 => "スライドのタイトル",
        1 => "発表者ノート",
        2 => "発表者ノート（読み取り専用）",
        3 => "発表者ノートはありません",
        4 => "スライドを表示できません",
        5 => "スライド表示",
        6 => "テキスト編集",
        _ => "",
    })
}

// Bits are in ribbon display order. Context uses the same tab bits, supplied by the host.
#[unsafe(no_mangle)]
pub extern "C" fn ribbon_visibility(document_kind: i32, context: i32) -> i32 {
    if context & ui_abi::RIBBON_CHART_SHEET != 0 {
        return (1 << 0) | (1 << 6) | (1 << 7) | (context & (0b11 << 10));
    }
    let common = (1 << 0) | (1 << 1) | (1 << 2) | (1 << 6) | (1 << 9) | (1 << 14);
    let document_tabs = match document_kind {
        0 => (1 << 3) | (1 << 5) | (1 << 7) | (1 << 8),
        1 => (1 << 4) | (1 << 7),
        _ => 0,
    };
    common | document_tabs | (context & 0b11_1100_0000_0000)
}

// Indexed by the same bits as ribbon_visibility.
static TABS: [(&str, &str); 15] = [
    ("ファイル", "ファイル"),
    ("ホーム", "ホーム"),
    ("挿入", "挿入"),
    ("セルの書式", "セル書式"),
    ("段落の書式", "段落書式"),
    ("条件付き書式", "条件書式"),
    ("ページ レイアウト", "レイアウト"),
    ("ヘッダー/フッター", "ヘッダー等"),
    ("データ", "データ"),
    ("表示", "表示"),
    ("グラフの書式", "グラフ書式"),
    ("グラフの系列", "系列"),
    ("画像の書式", "画像書式"),
    ("図形の書式", "図形書式"),
    ("検索と置換", "検索"),
];

const RIBBON_TAB_SPACING: u16 = 2;
const RIBBON_TAB_SCROLLBAR_WIDTH: u8 = 2;

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_active_tab(requested: i32, visible: u32, chart_sheet: i32) -> i32 {
    if chart_sheet != 0
        && (requested < 0 || requested >= TABS.len() as i32 || visible & (1 << requested) == 0)
    {
        return 0; // File is available on every chart sheet.
    }
    requested
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_tab_appearance(active: i32, collapsed: i32) -> u64 {
    let selected = if (0..TABS.len() as i32).contains(&active) {
        1u64 << active
    } else {
        0
    };
    let tinted = selected | 1; // File always uses the document accent.
    let surface = if collapsed == 0 { selected } else { 0 };
    selected | (tinted << 16) | (surface << 32)
}

const RIBBON_CAPTION_SIZE: u8 = ui_abi::RIBBON_COMMAND_TEXT_SIZE;
const RIBBON_HEADER_BUTTON_HEIGHT: u8 = 52;
const RIBBON_HEADER_ICON_SIZE: u8 = ui_abi::RIBBON_COMMAND_ICON_SIZE;

fn compact_command_metrics(label: &str, min_width: u8) -> [u8; 8] {
    let size = ui_abi::RIBBON_COMMAND_TEXT_SIZE;
    let width =
        (label.chars().count() * usize::from(size) + 12).max(usize::from(min_width).max(48));
    [
        width.min(255) as u8,
        ui_abi::RIBBON_COMMAND_HEIGHT,
        ui_abi::RIBBON_COMMAND_ICON_SIZE,
        size,
        2,
        3,
        0,
        0,
    ]
}

fn ribbon_tab_width(label: &str) -> u16 {
    (label.chars().count() * usize::from(RIBBON_CAPTION_SIZE) + 12).max(48) as u16
}

fn visible_ribbon_tabs(visible: u32) -> impl Iterator<Item = (usize, &'static str)> {
    TABS.iter()
        .enumerate()
        .filter(move |&(index, _)| visible & (1 << index) != 0)
        .map(|(index, &(_, label))| (index, label))
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_tab_order(visible: u32) -> u64 {
    visible_ribbon_tabs(visible)
        .enumerate()
        .fold(0, |plan, (position, (index, _))| {
            plan | (((index + 1) as u64) << (position * 4))
        })
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_strip_metrics() -> u64 {
    let [spacing, height] = [
        RIBBON_TAB_SPACING,
        u16::from(RIBBON_HEADER_BUTTON_HEIGHT) + 2 + u16::from(RIBBON_TAB_SCROLLBAR_WIDTH),
    ];
    // Keep more of the sheet visible on short desktop windows.
    let single_row_max_height = 900_u64;
    u64::from(spacing) | (u64::from(height) << 16) | (single_row_max_height << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_command_page(
    offset: f32,
    width: f32,
    content: f32,
    direction: f32,
) -> f32 {
    let overlap = f32::from(RIBBON_HEADER_BUTTON_HEIGHT).min(width / 2.);
    ribbon_scroll_limit(offset + direction * (width - overlap), width, content)
}

fn ribbon_scroll_limit(offset: f32, width: f32, content: f32) -> f32 {
    offset.clamp(0., (content - width).max(0.))
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_wheel_scroll(
    offset: f32,
    width: f32,
    content: f32,
    x: f32,
    y: f32,
    line_units: i32,
    vertical_overflow: f32,
) -> f32 {
    if x != 0. || !y.is_finite() || vertical_overflow > 0. {
        return offset;
    }
    let delta = if line_units != 0 { -60. * y } else { -y };
    ribbon_scroll_limit(offset + delta, width, content)
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_tab_viewport(visible: u32, width: f32) -> u32 {
    let mut count = 0u16;
    let mut required = 0u16;
    for (_, label) in visible_ribbon_tabs(visible) {
        count += 1;
        required += ribbon_tab_width(label);
    }
    required += RIBBON_TAB_SPACING * count.saturating_sub(1);
    if f32::from(required) > width {
        u32::from_le_bytes([
            RIBBON_TAB_SCROLLBAR_WIDTH,
            ui_abi::RIBBON_TAB_PREVIOUS,
            ui_abi::RIBBON_TAB_LIST,
            ui_abi::RIBBON_TAB_NEXT,
        ])
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_tab_page(
    visible: u32, offset: f32, width: f32, content: f32, forward: i32,
) -> f32 {
    ribbon_scroll_limit(ribbon_tab_page_offset(visible, offset, width, forward != 0), width, content)
}

fn ribbon_tab_page_offset(visible: u32, offset: f32, width: f32, forward: bool) -> f32 {
    if width <= 0. {
        return offset;
    }
    let mut start = 0.;
    for (_, label) in visible_ribbon_tabs(visible) {
        let end = start + f32::from(ribbon_tab_width(label));
        if forward {
            // Start the next page with the first tab that was not fully visible.
            if start > offset && end > offset + width {
                return start.min(offset + width);
            }
        } else if start < offset && start >= offset - width {
            return start;
        }
        start = end + f32::from(RIBBON_TAB_SPACING);
    }
    if forward {
        let end = start - f32::from(RIBBON_TAB_SPACING);
        (offset + width).min(end - width).max(offset)
    } else {
        (offset - width).max(0.)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_tab_text(index: i32, caption: i32) -> u64 {
    let Some(&(name, label)) = TABS.get(index as usize) else {
        return 0;
    };
    let text = if caption != 0 { label } else { name };
    (text.as_ptr() as u64) | ((text.len() as u64) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_tab_reveal(
    visible: u32, target: u32, offset: f32, width: f32, content: f32,
) -> f32 {
    let mut start = 0.;
    for (index, label) in visible_ribbon_tabs(visible) {
        let end = start + f32::from(ribbon_tab_width(label));
        if index as u32 == target {
            return ribbon_range_reveal(start, end, offset, width, content);
        }
        start = end + f32::from(RIBBON_TAB_SPACING);
    }
    ribbon_scroll_limit(offset, width, content)
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_range_reveal(
    start: f32, end: f32, offset: f32, width: f32, content: f32,
) -> f32 {
    ribbon_scroll_limit(offset.clamp((end - width).min(start), start), width, content)
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_tab_metrics(index: i32) -> u64 {
    let Some(&(_, label)) = TABS.get(index as usize) else {
        return 0;
    };
    let width = ribbon_tab_width(label) as u8;
    u64::from_le_bytes([
        width,
        RIBBON_HEADER_BUTTON_HEIGHT,
        RIBBON_HEADER_ICON_SIZE,
        RIBBON_CAPTION_SIZE,
        2,
        3,
        2,
        0,
    ])
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_collapsed(current: i32, toggle: i32) -> i32 {
    i32::from(toggle != 0 && current == 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_tab_actions(tab: i32, kind: i32, changed: i32, editor: i32) -> u32 {
    let name = TABS.get(tab as usize).map(|&(name, _)| name);
    let actions = match name {
        Some("ページ レイアウト") if kind == 0 => ui_abi::RIBBON_PRIORITIZE_PRINT_TITLES,
        Some("表示") => ui_abi::RIBBON_SELECT_INITIAL_PHONETIC,
        Some("検索と置換") if editor != 0 => ui_abi::RIBBON_FOCUS_FIND,
        _ => 0,
    };
    actions
        | if kind == 1 && changed != 0 {
            ui_abi::RIBBON_RESET_HEADER
        } else {
            0
        }
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_command_layout(tab: i32, document_kind: i32, expanded: i32) -> u64 {
    let name = TABS.get(tab as usize).map(|&(name, _)| name);
    let sheet_captioned = document_kind == 0 && matches!(name, Some("ページ レイアウト" | "表示"));
    let drawing = document_kind == 0
        && matches!(name, Some("グラフの書式" | "グラフの系列" | "図形の書式" | "画像の書式"));
    let single_data = document_kind == 0 && name == Some("データ")
        && expanded & ui_abi::RIBBON_DRAW_SINGLE != 0;
    let single = drawing && name != Some("グラフの系列")
        && expanded & ui_abi::RIBBON_DRAW_SINGLE != 0;
    let expanded = expanded & ui_abi::RIBBON_DRAW_EXPANDED != 0;
    let can_expand = drawing && (single || name != Some("画像の書式"));
    let fixed_height = drawing || document_kind == 0 && name == Some("データ");
    // Leave room for captions above the overlaid horizontal scrollbar.
    let caption_bottom_padding = 7;
    let height = match name {
        Some("ホーム") => ui_abi::HOME_GROUP_HEIGHT as u8 + 27 + caption_bottom_padding,
        _ if single_data || (single && !expanded) => ui_abi::SINGLE_ROW_DRAW_HEIGHT,
        _ if can_expand && expanded => 164,
        _ if drawing => ui_abi::SHEET_COMMAND_HEIGHT,
        _ if fixed_height => 102,
        _ if sheet_captioned => 160,
        Some("グラフの書式" | "グラフの系列") => 164,
        _ => 144,
    };
    let order = ui_abi::RIBBON_TAB_PREVIOUS
        | (ui_abi::RIBBON_TAB_LIST << 2)
        | (ui_abi::RIBBON_TAB_NEXT << 4);
    let wheel = if matches!(name, Some("ホーム" | "セルの書式")) {
        ui_abi::RIBBON_COMMAND_WHEEL
    } else {
        0
    };
    let (layout, vertical, vertical_thumb, right, bottom) = if name == Some("ホーム") {
        (
            order | ui_abi::RIBBON_COMMAND_HOME,
            0,
            0,
            0,
            caption_bottom_padding,
        )
    } else if single_data {
        // Bound the buttons to the row instead of vertically scrolling their padding.
        (order, 0, 0, 4, 4)
    } else {
        let bottom = if sheet_captioned { caption_bottom_padding } else { 4 };
        (order, 7, 4, 7, bottom)
    };
    u64::from_le_bytes([
        height,
        layout | wheel,
        5,
        3,
        vertical,
        vertical_thumb,
        right,
        bottom
            | (u8::from(can_expand) * ui_abi::RIBBON_COMMAND_DETAILS)
            | (u8::from(fixed_height) * ui_abi::RIBBON_COMMAND_FIXED_HEIGHT),
    ])
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_regions(
    preview: i32,
    collapsed: i32,
    kind: i32,
    width: f32,
    multiple_documents: i32,
) -> u32 {
    use ui_abi::*;
    // Keep room for the common editing tabs when the quick actions share
    // their row. The tab strip scrolls to the remaining tabs as needed.
    let split_width = if kind == 2 || multiple_documents != 0 {
        1040. + if kind == 2 { 150. } else { 0. } + if multiple_documents != 0 { 112. } else { 0. }
    } else {
        920.
    };
    let flags = if preview != 0 {
        RIBBON_HEADER_WRAP
            | if width > 0. && width < 1200. {
                RIBBON_HEADER_COMPACT_PREVIEW
            } else {
                0
            }
            | if kind == 0 {
                RIBBON_HEADER_SHEET_SCOPE
            } else {
                0
            }
    } else if width > 0. && width < split_width {
        RIBBON_HEADER_SPLIT_TABS
    } else {
        0
    };
    let regions = if preview == 0 && collapsed == 0 {
        [
            RIBBON_REGION_HEADER,
            RIBBON_REGION_COMMANDS,
            RIBBON_REGION_DIVIDER,
        ]
    } else {
        [RIBBON_REGION_HEADER, RIBBON_REGION_DIVIDER, 0]
    };
    let flags = if preview == 0 && collapsed == 0 && kind == 0 && width > 0. && width < 1240. {
        flags | RIBBON_COMPACT_SHEET_HOME
    } else {
        flags
    };
    u32::from_le_bytes([flags, regions[0], regions[1], regions[2]])
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_header(mode: i32, flags: i32, page: i32, pages: i32) -> u64 {
    let mut items = 0;
    let mut shift = 0;
    let mut append = |item| {
        items |= (item as u64) << shift;
        shift += ui_abi::HEADER_ITEM_BITS;
    };
    if mode == 1 {
        append(PreviewActions);
        append(Divider);
        if pages != 1 {
            append(PreviousPage);
        }
        append(PageCounter);
        if pages != 1 {
            append(NextPage);
        }
        for item in [PreviewZoom, Edit] {
            append(item);
        }
        if page > 1 {
            items |= PREVIOUS_ENABLED;
        }
        if page < pages {
            items |= NEXT_ENABLED;
        }
        return items;
    }
    for item in [Open, Save, Undo, Redo, Preview, Divider, Tabs] {
        append(item);
    }
    if flags & ui_abi::HEADER_MULTIPLE_DOCUMENTS != 0 {
        append(Documents);
    }
    if mode == 2 {
        append(Slides);
    }
    append(if flags & ui_abi::HEADER_COLLAPSED != 0 {
        Expand
    } else {
        Collapse
    });
    if flags & ui_abi::HEADER_READ_ONLY == 0 {
        items |= ui_abi::HEADER_WRITES_ENABLED;
    }
    items
}

fn header_button_label(item: i32, tooltip: i32) -> &'static str {
    match (item, tooltip != 0) {
        (id, true) if id == Expand as i32 => "リボンを表示 (Ctrl+F1)",
        (id, true) if id == Collapse as i32 => "リボンを最小化 (Ctrl+F1)",
        (id, _) if id == Open as i32 => "開く",
        (id, _) if id == Save as i32 => "保存",
        (id, _) if id == Undo as i32 => "戻す",
        (id, _) if id == Redo as i32 => "やり直す",
        (id, true) if id == Preview as i32 => "印刷プレビュー",
        (id, false) if id == Preview as i32 => "印刷確認",
        (id, _) if id == PreviousPage as i32 => "前ページ",
        (id, _) if id == NextPage as i32 => "次ページ",
        (id, _) if id == Edit as i32 => "編集に戻る",
        (id, _) if id == Expand as i32 => "展開",
        (id, _) if id == Collapse as i32 => "最小化",
        _ => "",
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn header_button_text(item: i32, tooltip: i32) -> u64 {
    let label = header_button_label(item, tooltip);
    (label.as_ptr() as u64) | ((label.len() as u64) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn header_button_metrics(item: i32) -> u64 {
    let caption_width = header_button_label(item, 0).chars().count() as u8 * RIBBON_CAPTION_SIZE;
    let minimum_width = if item == Expand as i32 || item == Collapse as i32 {
        77
    } else {
        54
    };
    u64::from_le_bytes([
        (caption_width + 8).max(minimum_width),
        RIBBON_HEADER_BUTTON_HEIGHT,
        RIBBON_HEADER_ICON_SIZE,
        RIBBON_CAPTION_SIZE,
        2,
        3,
        0,
        0,
    ])
}

const fn line(x: u8, y: u8, end_x: u8, end_y: u8) -> [u8; 5] {
    [1, x, y, end_x, end_y]
}

const fn rectangle(x: u8, y: u8, width: u8, height: u8) -> [u8; 5] {
    [2, x, y, width, height]
}

fn icon_descriptor(commands: &[[u8; 5]]) -> u64 {
    (commands.as_ptr() as u64) | ((core::mem::size_of_val(commands) as u64) << 32)
}

const PAGE: [[u8; 5]; 3] = [
    rectangle(5, 2, 16, 22),
    line(16, 2, 16, 7),
    line(16, 7, 21, 7),
];
static PAGE_TEXT: [[u8; 5]; 6] = [
    PAGE[0],
    PAGE[1],
    PAGE[2],
    line(8, 10, 18, 10),
    line(8, 14, 18, 14),
    line(8, 18, 18, 18),
];
static PAGE_PREVIEW: [[u8; 5]; 3] = [
    rectangle(2, 1, 16, 23),
    [6, 11, 11, 7, 0],
    line(16, 16, 24, 24),
];
static SAVE_DISK: [[u8; 5]; 4] = [
    rectangle(3, 2, 20, 22),
    rectangle(7, 2, 12, 8),
    rectangle(7, 15, 12, 9),
    line(16, 4, 16, 8),
];

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_tab_icon(index: i32) -> u64 {
    icon_descriptor(tab_icon_commands(index))
}

fn tab_icon_commands(index: i32) -> &'static [[u8; 5]] {
    static HOME: [[u8; 5]; 4] = [
        line(2, 12, 13, 3),
        line(13, 3, 24, 12),
        rectangle(5, 12, 16, 11),
        rectangle(11, 16, 4, 7),
    ];
    static ADD: [[u8; 5]; 2] = [line(3, 13, 23, 13), line(13, 3, 13, 23)];
    static BORDERS: [[u8; 5]; 3] = [
        rectangle(3, 3, 20, 20),
        line(13, 3, 13, 23),
        line(3, 13, 23, 13),
    ];
    static PARAGRAPH: [[u8; 5]; 4] = [
        line(3, 5, 22, 5),
        line(3, 10, 22, 10),
        line(3, 15, 22, 15),
        line(3, 20, 13, 20),
    ];
    static FILL: [[u8; 5]; 5] = [
        line(5, 13, 13, 3),
        line(13, 3, 22, 13),
        line(22, 13, 13, 21),
        line(13, 21, 5, 13),
        [8, 3, 23, 21, 3],
    ];
    static HEADINGS: [[u8; 5]; 5] = [
        rectangle(3, 3, 20, 20),
        [7, 3, 3, 20, 5],
        [7, 3, 8, 5, 15],
        line(8, 3, 8, 23),
        line(3, 8, 23, 8),
    ];
    static DATA: [[u8; 5]; 6] = [
        line(2, 6, 12, 6),
        line(2, 12, 10, 12),
        line(2, 18, 7, 18),
        line(19, 3, 19, 23),
        line(14, 18, 19, 23),
        line(24, 18, 19, 23),
    ];
    static CHART: [[u8; 5]; 5] = [
        line(3, 2, 3, 24),
        line(3, 24, 25, 24),
        [7, 7, 14, 4, 9],
        [7, 13, 6, 4, 17],
        [7, 19, 10, 4, 13],
    ];
    static PICTURE: [[u8; 5]; 6] = [
        rectangle(2, 3, 23, 20),
        [6, 18, 8, 2, 0],
        line(4, 20, 10, 12),
        line(10, 12, 15, 17),
        line(15, 17, 20, 13),
        line(20, 13, 24, 20),
    ];
    static SHAPE: [[u8; 5]; 2] = [rectangle(2, 3, 15, 15), [6, 18, 18, 7, 0]];
    static FIND: [[u8; 5]; 2] = [[6, 11, 11, 7, 0], line(16, 16, 24, 24)];
    let commands: &[[u8; 5]] = match index {
        0 => header_icon_commands(Open as i32),
        1 => &HOME,
        2 => &ADD,
        3 => &BORDERS,
        4 => &PARAGRAPH,
        5 => &FILL,
        6 => &PAGE_TEXT,
        7 => &HEADINGS,
        8 => &DATA,
        9 => &PAGE_PREVIEW,
        10 | 11 => &CHART,
        12 => &PICTURE,
        13 => &SHAPE,
        14 => &FIND,
        _ => &[],
    };
    commands
}

const fn history_arrow(from: u8, to: u8, wing: u8) -> [[u8; 5]; 4] {
    [
        line(from, 8, to, 8),
        line(to, 8, to, 21),
        line(from, 8, wing, 3),
        line(from, 8, wing, 13),
    ]
}

const fn page_arrow(tip: u8, tail: u8, wing: u8) -> [[u8; 5]; 3] {
    [
        line(tail, 13, tip, 13),
        line(wing, 6, tip, 13),
        line(wing, 20, tip, 13),
    ]
}

#[unsafe(no_mangle)]
pub extern "C" fn header_icon(item: i32) -> u64 {
    icon_descriptor(header_icon_commands(item))
}

fn header_icon_commands(item: i32) -> &'static [[u8; 5]] {
    // Each record contains an opcode and four byte-sized coordinates.
    // The host reads the result after this call, so the records must have static storage.
    static OPEN: [[u8; 5]; 9] = [
        [3, 2, 8, 0, 0],
        [4, 2, 4, 0, 0],
        [4, 10, 4, 0, 0],
        [4, 13, 7, 0, 0],
        [4, 23, 7, 0, 0],
        [4, 21, 23, 0, 0],
        [4, 2, 23, 0, 0],
        [5, 0, 0, 0, 0],
        line(3, 11, 24, 11),
    ];
    static UNDO: [[u8; 5]; 4] = history_arrow(4, 22, 9);
    static REDO: [[u8; 5]; 4] = history_arrow(22, 4, 17);
    static PREVIOUS: [[u8; 5]; 3] = page_arrow(3, 23, 10);
    static NEXT: [[u8; 5]; 3] = page_arrow(23, 3, 16);
    static EDIT: [[u8; 5]; 2] = [line(5, 5, 21, 21), line(21, 5, 5, 21)];
    static EXPAND: [[u8; 5]; 2] = [line(3, 7, 13, 17), line(13, 17, 23, 7)];
    static COLLAPSE: [[u8; 5]; 2] = [line(3, 17, 13, 7), line(13, 7, 23, 17)];
    let commands: &[[u8; 5]] = match item {
        id if id == Open as i32 => &OPEN,
        id if id == Save as i32 => &SAVE_DISK,
        id if id == Undo as i32 => &UNDO,
        id if id == Redo as i32 => &REDO,
        id if id == Preview as i32 => &PAGE_PREVIEW,
        id if id == PreviousPage as i32 => &PREVIOUS,
        id if id == NextPage as i32 => &NEXT,
        id if id == Edit as i32 => &EDIT,
        id if id == Expand as i32 => &EXPAND,
        id if id == Collapse as i32 => &COLLAPSE,
        _ => &[],
    };
    commands
}

static mut HEADER_RASTER: [u8; ui_abi::HEADER_RASTER_SIDE * ui_abi::HEADER_RASTER_SIDE * 4] =
    [0; ui_abi::HEADER_RASTER_SIDE * ui_abi::HEADER_RASTER_SIDE * 4];

#[unsafe(no_mangle)]
pub extern "C" fn header_raster(item: i32) -> u64 {
    icon_raster(header_icon_commands(item), [51, 65, 81])
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_tab_raster(index: i32, tint: i32) -> u64 {
    let ink = match tint {
        0 => [24, 104, 69],
        1 => [35, 91, 155],
        2 => [166, 66, 40],
        _ => [51, 65, 81],
    };
    icon_raster(tab_icon_commands(index), ink)
}

fn icon_raster(commands: &[[u8; 5]], ink: [u8; 3]) -> u64 {
    let output = core::ptr::addr_of_mut!(HEADER_RASTER);
    // The single-threaded guest owns this buffer until the next export call.
    let bytes = unsafe { &mut *output };
    ui_icon::raster_icon(commands, ink, bytes);
    (output as u64) | ((bytes.len() as u64) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_file(document_kind: i32, entering_save_path: i32) -> u64 {
    use ui_abi::FileGroup::*;
    let (target, output) = match document_kind {
        0 => (SheetTarget, Output),
        2 => (SlideTarget, SlideOutput),
        _ => (DocumentTarget, Output),
    };
    let mut groups = [
        Create, Separator, Storage, Separator, output, Separator, target, Pages, Separator, Path,
    ];
    if entering_save_path != 0 {
        groups.rotate_right(2);
        groups.swap(0, 1);
    }
    groups
        .into_iter()
        .enumerate()
        .fold(0, |plan, (index, group)| {
            plan | ((group as u64) << (index * 4))
        })
}

fn file_commands(document_kind: i32, group: i32) -> &'static [FileCommand] {
    use FileCommand::*;
    match group {
        group if group == FileGroup::Create as i32 => &[NewBook, NewDocument, NewSlides, NewEstimate, NewInvitation, NewInvoice, NewReport, NewMonthlySales],
        group if group == FileGroup::Storage as i32 => &[Open, Browse, Save, SaveAs],
        group if group == FileGroup::Path as i32 => &[OpenPath],
        group if group == FileGroup::Output as i32 && document_kind != 2 => {
            &[Preview, Pdf, Print, Close]
        }
        group if group == FileGroup::SlideOutput as i32 && document_kind == 2 => {
            &[Preview, SlidePdf, HandoutPdf, Print, Close]
        }
        _ => &[],
    }
}

fn file_button_label(command: i32) -> &'static str {
    use FileCommand::*;
    match command {
        id if id == NewBook as i32 => "ブック",
        id if id == NewEstimate as i32 => "見積書",
        id if id == NewInvitation as i32 => "案内状",
        id if id == NewInvoice as i32 => "請求書",
        id if id == NewReport as i32 => "報告書",
        id if id == NewMonthlySales as i32 => "売上月報",
        id if id == NewDocument as i32 => "文書",
        id if id == NewSlides as i32 => "スライド",
        id if id == Open as i32 => "開く",
        id if id == Browse as i32 => "一覧",
        id if id == Save as i32 => "保存",
        id if id == SaveAs as i32 => "名前を付けて",
        id if id == Preview as i32 => "プレビュー",
        id if id == Pdf as i32 => "PDF 出力",
        id if id == SlidePdf as i32 => "スライドPDF",
        id if id == HandoutPdf as i32 => "配布資料PDF",
        id if id == Print as i32 => "印刷",
        id if id == Close as i32 => "文書を閉じる",
        id if id == OpenPath as i32 => "パスから開く",
        _ => "",
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn file_button_text(command: i32) -> u64 {
    let label = file_button_label(command);
    (label.as_ptr() as u64) | ((label.len() as u64) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn file_button_metrics(command: i32) -> u64 {
    let width = (file_button_label(command).chars().count() * usize::from(RIBBON_CAPTION_SIZE) + 12)
        .clamp(54, 255) as u8;
    u64::from_le_bytes([
        width,
        RIBBON_HEADER_BUTTON_HEIGHT,
        RIBBON_HEADER_ICON_SIZE,
        RIBBON_CAPTION_SIZE,
        2,
        3,
        0,
        0,
    ])
}

#[unsafe(no_mangle)]
pub extern "C" fn file_button_icon(command: i32) -> u64 {
    icon_descriptor(file_icon_commands(command))
}

const SHEET_HEADINGS_ICON: [[u8; 5]; 5] = [
    [7, 3, 3, 20, 5],
    [7, 3, 8, 5, 15],
    rectangle(3, 3, 20, 20),
    line(8, 3, 8, 23),
    line(3, 8, 23, 8),
];
const ERASE_ICON: [[u8; 5]; 6] = [
    line(3, 16, 15, 3),
    line(15, 3, 24, 12),
    line(24, 12, 14, 23),
    line(14, 23, 9, 23),
    line(9, 23, 3, 16),
    line(3, 24, 24, 24),
];

const TEXT_FORMAT_ICON: [[u8; 5]; 5] = [
    line(4, 22, 11, 4),
    line(11, 4, 18, 22),
    line(7, 15, 15, 15),
    line(21, 10, 24, 10),
    line(23, 10, 23, 22),
];
const ZERO_ICON: [[u8; 5]; 10] = [
    line(13, 3, 17, 5),
    line(17, 5, 19, 9),
    line(19, 9, 19, 17),
    line(19, 17, 17, 21),
    line(17, 21, 13, 23),
    line(13, 23, 9, 21),
    line(9, 21, 7, 17),
    line(7, 17, 7, 9),
    line(7, 9, 9, 5),
    line(9, 5, 13, 3),
];

#[unsafe(no_mangle)]
pub extern "C" fn toolbar_icon_raster(code: u32) -> u64 {
    use ui_abi::ToolbarIcon::*;
    let Some(icon) = ui_abi::ToolbarIcon::ALL.get(code as usize) else {
        return 0;
    };
    let commands: &[[u8; 5]] = match icon {
        AlignLeft => return home_format_raster(ui_abi::HomeFormat::AlignLeft),
        AlignCenter => return home_format_raster(ui_abi::HomeFormat::AlignCenter),
        AlignRight => return home_format_raster(ui_abi::HomeFormat::AlignRight),
        Bold => return home_format_raster(ui_abi::HomeFormat::Bold),
        Italic => return home_format_raster(ui_abi::HomeFormat::Italic),
        Underline => return home_format_raster(ui_abi::HomeFormat::Underline),
        Strike => return home_format_raster(ui_abi::HomeFormat::Strike),
        Merge => return home_format_raster(ui_abi::HomeFormat::MergeCells),
        Open => header_icon_commands(ui_abi::HeaderItem::Open as i32),
        Save => header_icon_commands(ui_abi::HeaderItem::Save as i32),
        Undo => header_icon_commands(ui_abi::HeaderItem::Undo as i32),
        Redo => header_icon_commands(ui_abi::HeaderItem::Redo as i32),
        MoveLeft => header_icon_commands(ui_abi::HeaderItem::PreviousPage as i32),
        MoveRight => header_icon_commands(ui_abi::HeaderItem::NextPage as i32),
        Close => header_icon_commands(ui_abi::HeaderItem::Edit as i32),
        Expand => header_icon_commands(ui_abi::HeaderItem::Expand as i32),
        FileNew => file_icon_commands(FileCommand::NewDocument as i32),
        Sheet => file_icon_commands(FileCommand::NewBook as i32),
        Print => file_icon_commands(FileCommand::Print as i32),
        Pdf => file_icon_commands(FileCommand::Pdf as i32),
        Preview => file_icon_commands(FileCommand::Preview as i32),
        AlignJustify => &[
            line(3, 5, 22, 5),
            line(3, 10, 22, 10),
            line(3, 15, 22, 15),
            line(3, 20, 13, 20),
        ],
        AutoFit => &[
            line(13, 1, 13, 25),
            line(9, 4, 13, 1),
            line(17, 4, 13, 1),
            line(9, 22, 13, 25),
            line(17, 22, 13, 25),
            rectangle(5, 5, 16, 16),
        ],
        AutoFitWidth => &[
            rectangle(7, 2, 12, 22),
            line(1, 13, 25, 13),
            line(1, 13, 5, 9),
            line(1, 13, 5, 17),
            line(25, 13, 21, 9),
            line(25, 13, 21, 17),
        ],
        OuterBorders => &[rectangle(3, 3, 20, 20)],
        TopBorder => &[rectangle(3, 3, 20, 20), line(3, 4, 23, 4)],
        LeftBorder => &[rectangle(3, 3, 20, 20), line(4, 3, 4, 23)],
        RightBorder => &[rectangle(3, 3, 20, 20), line(22, 3, 22, 23)],
        BottomBorder => &[rectangle(3, 3, 20, 20), line(3, 22, 23, 22)],
        BetweenBorder => &[line(3, 13, 23, 13), line(6, 7, 19, 7), line(6, 19, 19, 19)],
        InsideBorder => &[
            line(4, 3, 4, 23),
            line(9, 7, 22, 7),
            line(9, 13, 22, 13),
            line(9, 19, 22, 19),
        ],
        Borders => &[
            rectangle(3, 3, 20, 20),
            line(13, 3, 13, 23),
            line(3, 13, 23, 13),
        ],
        NoBorders => &[rectangle(3, 3, 20, 20), line(2, 24, 24, 2)],
        SheetHeadings => &SHEET_HEADINGS_ICON,
        TextFormat => &TEXT_FORMAT_ICON,
        Ruby => &[
            line(5, 5, 9, 5),
            line(11, 5, 15, 5),
            line(17, 5, 21, 5),
            rectangle(5, 10, 7, 11),
            rectangle(14, 10, 7, 11),
        ],
        Zero => &ZERO_ICON,
        Copy => &[
            rectangle(3, 3, 15, 17),
            [10, 8, 8, 15, 17],
            rectangle(8, 8, 15, 17),
        ],
        DoubleUnderline => &[[9, 5, 0, b'U', 0], line(4, 23, 22, 23), line(4, 25, 22, 25)],
        TextShadow => &[
            [11, 7, 24, 15, 7],
            [11, 15, 7, 23, 24],
            [11, 10, 17, 20, 17],
            line(4, 21, 12, 4),
            line(12, 4, 20, 21),
            line(7, 15, 17, 15),
        ],
        TextOutline => &[
            line(3, 23, 10, 3),
            line(10, 3, 16, 3),
            line(16, 3, 23, 23),
            line(23, 23, 18, 23),
            line(18, 23, 17, 18),
            line(17, 18, 9, 18),
            line(9, 18, 8, 23),
            line(8, 23, 3, 23),
            line(11, 14, 13, 8),
            line(13, 8, 15, 14),
            line(15, 14, 11, 14),
        ],
        TextSuperscript => &[
            line(3, 10, 12, 20),
            line(12, 10, 3, 20),
            line(16, 5, 19, 3),
            line(19, 3, 22, 4),
            line(22, 4, 22, 6),
            line(22, 6, 16, 11),
            line(16, 11, 22, 11),
        ],
        TextSubscript => &[
            line(3, 7, 12, 17),
            line(12, 7, 3, 17),
            line(16, 16, 19, 14),
            line(19, 14, 22, 15),
            line(22, 15, 22, 17),
            line(22, 17, 16, 22),
            line(16, 22, 22, 22),
        ],
        Fill => &[
            line(5, 13, 13, 3),
            line(13, 3, 22, 13),
            line(22, 13, 13, 21),
            line(13, 21, 5, 13),
            [8, 3, 23, 21, 3],
        ],
        Erase => &ERASE_ICON,
        SortUp => &[
            line(2, 11, 6, 3),
            line(6, 3, 10, 11),
            line(4, 8, 8, 8),
            line(2, 15, 10, 15),
            line(10, 15, 2, 23),
            line(2, 23, 10, 23),
            line(19, 3, 19, 23),
            line(14, 8, 19, 3),
            line(24, 8, 19, 3),
        ],
        SortDown => &[
            line(2, 11, 6, 3),
            line(6, 3, 10, 11),
            line(4, 8, 8, 8),
            line(2, 15, 10, 15),
            line(10, 15, 2, 23),
            line(2, 23, 10, 23),
            line(19, 3, 19, 23),
            line(14, 18, 19, 23),
            line(24, 18, 19, 23),
        ],
        MoveUp => &[line(13, 23, 13, 4), line(6, 11, 13, 4), line(20, 11, 13, 4)],
        MoveDown => &[
            line(13, 4, 13, 23),
            line(6, 16, 13, 23),
            line(20, 16, 13, 23),
        ],
        Find => &[[6, 11, 11, 7, 0], line(16, 16, 24, 24)],
        Chart => &[
            line(3, 2, 3, 24),
            line(3, 24, 25, 24),
            [7, 7, 14, 4, 9],
            [7, 13, 6, 4, 17],
            [7, 19, 10, 4, 13],
        ],
        Picture => &[
            rectangle(2, 3, 23, 20),
            [6, 18, 8, 3, 0],
            line(4, 20, 10, 12),
            line(10, 12, 15, 17),
            line(15, 17, 20, 13),
            line(20, 13, 24, 20),
        ],
        Shape => &[rectangle(2, 3, 15, 15), [6, 18, 18, 7, 0]],
        FlipHorizontal => &[
            line(13, 2, 13, 24),
            line(2, 18, 9, 7),
            line(9, 7, 9, 18),
            line(9, 18, 2, 18),
            line(24, 18, 17, 7),
            line(17, 7, 17, 18),
            line(17, 18, 24, 18),
        ],
        FlipVertical => &[
            line(2, 13, 24, 13),
            line(7, 2, 18, 9),
            line(18, 9, 7, 9),
            line(7, 9, 7, 2),
            line(7, 24, 18, 17),
            line(18, 17, 7, 17),
            line(7, 17, 7, 24),
        ],
        Aggregate => &[
            line(22, 4, 5, 4),
            line(5, 4, 14, 13),
            line(14, 13, 5, 22),
            line(5, 22, 22, 22),
        ],
        Add => &[line(3, 13, 23, 13), line(13, 3, 13, 23)],
        Remove => &[line(3, 13, 23, 13)],
        HideSheet => &[
            rectangle(3, 3, 20, 19),
            line(3, 9, 23, 9),
            line(10, 3, 10, 22),
            line(2, 25, 25, 1),
        ],
    };
    icon_raster(commands, [51, 65, 81])
}

fn home_format_raster(command: ui_abi::HomeFormat) -> u64 {
    icon_raster(home_format_icon_commands(command), [51, 65, 81])
}

static mut RIBBON_ICON_INPUT: [[u8; 5]; ui_abi::RIBBON_ICON_CAPACITY] =
    [[0; 5]; ui_abi::RIBBON_ICON_CAPACITY];

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_icon_input_buffer() -> u32 {
    core::ptr::addr_of_mut!(RIBBON_ICON_INPUT) as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_icon_raster(count: u32) -> u64 {
    let count = count as usize;
    if count > ui_abi::RIBBON_ICON_CAPACITY {
        return 0;
    }
    // The host fills the command buffer in the same thread before calling this export.
    let commands = unsafe {
        core::slice::from_raw_parts(
            core::ptr::addr_of!(RIBBON_ICON_INPUT).cast::<[u8; 5]>(),
            count,
        )
    };
    icon_raster(commands, [51, 65, 81])
}

fn file_icon_commands(command: i32) -> &'static [[u8; 5]] {
    use FileCommand as F;
    static BOOK: [[u8; 5]; 6] = [
        PAGE[0],
        PAGE[1],
        PAGE[2],
        rectangle(8, 10, 10, 10),
        line(8, 15, 18, 15),
        line(13, 10, 13, 20),
    ];
    static SLIDES: [[u8; 5]; 5] = [
        PAGE[0],
        PAGE[1],
        PAGE[2],
        rectangle(7, 10, 12, 8),
        line(10, 20, 17, 20),
    ];
    static SAVE_AS: [[u8; 5]; 5] = [
        SAVE_DISK[0],
        SAVE_DISK[1],
        SAVE_DISK[2],
        SAVE_DISK[3],
        line(16, 22, 25, 13),
    ];
    static PRINTER: [[u8; 5]; 8] = [
        rectangle(7, 2, 12, 7),
        rectangle(7, 15, 12, 9),
        line(3, 9, 23, 9),
        line(3, 9, 3, 20),
        line(23, 9, 23, 20),
        line(3, 20, 7, 20),
        line(19, 20, 23, 20),
        line(9, 18, 17, 18),
    ];
    static PDF: [[u8; 5]; 12] = [
        PAGE[0],
        PAGE[1],
        PAGE[2],
        line(7, 18, 7, 12),
        rectangle(7, 12, 3, 3),
        line(12, 12, 12, 18),
        line(12, 12, 15, 13),
        line(15, 13, 15, 17),
        line(15, 17, 12, 18),
        line(17, 18, 17, 12),
        line(17, 12, 20, 12),
        line(17, 15, 19, 15),
    ];
    static HANDOUT_PDF: [[u8; 5]; 7] = [
        PAGE[0],
        PAGE[1],
        PAGE[2],
        rectangle(7, 10, 12, 4),
        rectangle(7, 17, 12, 4),
        line(9, 12, 15, 12),
        line(9, 19, 15, 19),
    ];
    let commands: &[[u8; 5]] = match command {
        id if id == F::NewBook as i32 => &BOOK,
        id if id == F::NewEstimate as i32 => &PAGE_TEXT,
        id if id == F::NewInvitation as i32 => &PAGE_TEXT,
        id if id == F::NewInvoice as i32 => &PAGE_TEXT,
        id if id == F::NewReport as i32 => &PAGE_TEXT,
        id if id == F::NewMonthlySales as i32 => &BOOK,
        id if id == F::NewDocument as i32 => &PAGE_TEXT,
        id if id == F::NewSlides as i32 => &SLIDES,
        id if id == F::Open as i32 || id == F::OpenPath as i32 || id == F::Browse as i32 => {
            header_icon_commands(Open as i32)
        }
        id if id == F::Save as i32 => header_icon_commands(Save as i32),
        id if id == F::SaveAs as i32 => &SAVE_AS,
        id if id == F::Preview as i32 => &PAGE_PREVIEW,
        id if id == F::Print as i32 => &PRINTER,
        id if id == F::Close as i32 => header_icon_commands(Edit as i32),
        id if id == F::Pdf as i32 || id == F::SlidePdf as i32 => &PDF,
        id if id == F::HandoutPdf as i32 => &HANDOUT_PDF,
        _ => &[],
    };
    commands
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_print(document_kind: i32, partial_breaks: i32, context: i32) -> u64 {
    use ui_abi::PrintGroup::*;
    if document_kind == 2 {
        return 0;
    }
    let chart_sheet = document_kind == 0 && context & ui_abi::PRINT_RIBBON_CHART != 0;
    let prioritize_titles = document_kind == 0 && context & ui_abi::PRINT_RIBBON_TITLES != 0;
    let mut plan = 0;
    let mut shift = 0;
    let mut append = |group| {
        plan |= (group as u64) << shift;
        shift += 4;
    };
    if chart_sheet {
        for group in [
            Output,
            Setup,
            ChartSize,
            Placement,
            PaperSize,
            Margins,
            HeaderFooter,
            HeaderVariants,
            FirstPage,
        ] {
            append(group);
        }
        return plan | ((shift / 4) as u64) << 60;
    }
    if document_kind == 1 {
        for group in [Output, Setup, PaperSize, Margins, Scale] {
            append(group);
        }
        return plan | ((shift / 4) as u64) << 60;
    }
    if prioritize_titles {
        append(RowHeadings);
        append(ColumnHeadings);
    }
    append(Output);
    append(Scale);
    if document_kind == 0 {
        append(Range);
    }
    append(Setup);
    if document_kind == 0 && partial_breaks != 0 {
        append(PartialBreaks);
    }
    for group in [PaperSize, Margins] {
        append(group);
    }
    if document_kind == 0 {
        for group in [
            FitPages,
            RowHeadings,
            ColumnHeadings,
            HeaderFooter,
            HeaderVariants,
            Placement,
            Items,
            FirstPage,
        ] {
            if !prioritize_titles || !matches!(group, RowHeadings | ColumnHeadings) {
                append(group);
            }
        }
    }
    plan | ((shift / 4) as u64) << 60
}

#[unsafe(no_mangle)]
pub extern "C" fn print_group(index: u32, part: u32) -> u64 {
    use ui_abi::{PRINT_GROUP_HEADER_FORMAT, PRINT_GROUP_SEPARATOR, PrintGroup::*};
    if part == 1 {
        return match index {
            id if id == HeaderFooter as u32 => PRINT_GROUP_HEADER_FORMAT,
            id if id == RowHeadings as u32 => 0,
            0..=15 => PRINT_GROUP_SEPARATOR,
            _ => 0,
        };
    }
    let label = match index {
        id if id == ChartSize as u32 => "グラフの印刷サイズ",
        id if id == PartialBreaks as u32 => "部分改ページ",
        id if id == Setup as u32 => "ページ設定",
        id if id == Scale as u32 => "倍率指定 %",
        id if id == PaperSize as u32 => "用紙寸法 mm",
        id if id == Margins as u32 => "個別余白 pt",
        id if id == Range as u32 => "印刷範囲",
        id if id == FitPages as u32 => "印刷ページ数",
        id if id == RowHeadings as u32 => "見出し / 改ページ",
        id if id == ColumnHeadings as u32 => "列見出し",
        id if id == HeaderFooter as u32 => "ヘッダー / フッター",
        id if id == HeaderVariants as u32 => "ページ別ヘッダー",
        id if id == Placement as u32 => "ページ内配置",
        id if id == Items as u32 => "印刷する項目",
        id if id == FirstPage as u32 => "先頭ページ番号",
        id if id == Output as u32 => "印刷",
        _ => "",
    };
    word_decoration_string(label)
}

#[unsafe(no_mangle)]
pub extern "C" fn embedded_chart_print_ribbon(tab: i32, context: u32, part: u32) -> u64 {
    if part == 0 {
        let tab = usize::try_from(tab).ok().and_then(|index| TABS.get(index));
        if !matches!(tab.map(|tab| tab.0), Some("グラフの書式" | "図形の書式"))
            || context & ui_abi::EMBEDDED_CHART_PRINT_SELECTED == 0
            || context & ui_abi::EMBEDDED_CHART_PRINT_CHART_SHEET != 0
        {
            return 0;
        }
        return if context & ui_abi::EMBEDDED_CHART_PRINT_READ_ONLY != 0 {
            ui_abi::EMBEDDED_CHART_PRINT_VISIBLE
        } else {
            ui_abi::EMBEDDED_CHART_PRINT_VISIBLE | ui_abi::EMBEDDED_CHART_PRINT_EDITABLE
        };
    }
    if part == 10 {
        // Four bits for each draft index, plus the automatic placeholder flag.
        return [0_u64, 1, 2, 3, 4, 5, 6 | 16, 7 | 16, 8, 9 | 16, 10, 11]
            .into_iter()
            .enumerate()
            .fold(0, |plan, (index, field)| plan | (field << (5 * index)));
    }
    if part == 11 {
        return 116;
    }
    word_decoration_string(match part {
        1 => "単独印刷のサイズ",
        2 => "単独印刷の用紙",
        3 => "印刷確認",
        4 => "シートと同じ",
        5 => "カスタム",
        6 => "単独印刷の詳細（余白 pt）",
        7 => "適用",
        8 => "シート用紙設定に戻す",
        9 => "自動",
        12 => "単独印刷の給紙・両面",
        13 => "給紙は連動中",
        14 => "給紙を連動",
        15 => "両面は連動中",
        16..=27 => [
            "左",
            "右",
            "上",
            "下",
            "ヘッダー",
            "フッター",
            "横 DPI",
            "縦 DPI",
            "部数",
            "先頭番号",
            "幅 mm",
            "高さ mm",
        ][(part - 16) as usize],
        28 => "両面を連動",
        29 => "シートに戻す",
        _ => "",
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn chart_print_size_plan(current: u32, editable: i32) -> u32 {
    use ui_abi::PrintButton::{ChartActualSize, ChartFillPage, ChartProportional};
    if current == 0 {
        return 0;
    }
    let control = |item: ui_abi::PrintButton| {
        let code = item as u8 + 1;
        code | (u8::from(editable != 0) * ui_abi::RIBBON_CONTROL_ENABLED)
            | (u8::from(u32::from(code) == current) * ui_abi::CHART_PRINT_SIZE_SELECTED)
    };
    u32::from_le_bytes([
        control(ChartFillPage),
        control(ChartProportional),
        control(ChartActualSize),
        0,
    ])
}

#[unsafe(no_mangle)]
pub extern "C" fn print_button_states(
    editable: i32,
    fit_pages: i32,
    scale: f32,
    append_range: i32,
    has_range: i32,
    flags: u32,
) -> u64 {
    use ui_abi::PrintButton::*;
    let bit = |item: ui_abi::PrintButton| 1_u64 << item as u32;
    let mut enabled = if editable != 0 {
        let all = (1 << ui_abi::PrintButton::ALL.len()) - 1;
        all & !(if append_range == 0 { bit(AddSelectionRange) } else { 0 })
            & !(if append_range == 0 || has_range == 0 { bit(ExcludeSelectionRange) } else { 0 })
            & !(if has_range == 0 { bit(ClearSelectionRange) } else { 0 })
    } else {
        bit(Preview) | bit(Print) | bit(Pdf) | bit(HeaderFormat)
    };
    let mut selected = if fit_pages == 0 && scale == 1. {
        bit(ActualSize)
    } else {
        0
    };
    for (index, item) in ui_abi::PrintButton::BREAK_SELECTIONS.into_iter().enumerate() {
        let state = (flags >> (index * 2)) & 3;
        if state == 0 {
            enabled &= !bit(item);
        }
        if state == 2 {
            selected |= bit(item);
        }
    }
    if flags & ui_abi::PrintButton::HAS_BREAKS_FLAG == 0 {
        enabled &= !bit(ResetBreaks);
    }
    if flags & ui_abi::PrintButton::UNSUPPORTED_TITLES_FLAG != 0 {
        enabled &= !(bit(ApplyRepeatTitles) | bit(RepeatSelectedRows) | bit(RepeatSelectedColumns));
    } else {
        enabled &= !bit(ClearUnsupportedTitles);
    }
    enabled | (selected << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn print_button(index: u32, part: u32) -> u64 {
    use ui_abi::PrintButton::*;
    static FILL_PAGE_ICON: [[u8; 5]; 3] = [
        rectangle(3, 3, 20, 20),
        rectangle(6, 6, 14, 14),
        line(6, 16, 20, 16),
    ];
    static PROPORTIONAL_ICON: [[u8; 5]; 2] = [rectangle(3, 3, 20, 20), rectangle(6, 8, 14, 10)];
    static RANGE_ICON: [[u8; 5]; 3] = [
        rectangle(3, 3, 20, 20),
        line(13, 3, 13, 23),
        line(3, 13, 23, 13),
    ];
    static EXPAND_PRINT_AREA_ICON: [[u8; 5]; 7] = [
        rectangle(2, 2, 10, 10),
        line(13, 7, 22, 7), line(18, 3, 22, 7), line(18, 11, 22, 7),
        line(7, 13, 7, 22), line(3, 18, 7, 22), line(11, 18, 7, 22),
    ];
    static LAST_DATA_COLUMN_ICON: [[u8; 5]; 5] = [
        rectangle(2, 3, 4, 18), line(8, 12, 18, 12),
        line(13, 7, 18, 12), line(13, 17, 18, 12), line(21, 3, 21, 21),
    ];
    static LAST_DATA_ROW_ICON: [[u8; 5]; 5] = [
        rectangle(3, 2, 18, 4), line(12, 8, 12, 18),
        line(7, 13, 12, 18), line(17, 13, 12, 18), line(3, 21, 21, 21),
    ];
    static EXCLUDE_RANGE_ICON: [[u8; 5]; 2] = [rectangle(3, 3, 14, 14), line(13, 20, 23, 20)];
    static ADD_RANGE_ICON: [[u8; 5]; 3] = [
        rectangle(3, 3, 14, 14),
        line(13, 20, 23, 20),
        line(18, 15, 18, 25),
    ];
    static FIT_WIDE: [[u8; 5]; 8] = [
        line(3, 4, 3, 20), line(21, 4, 21, 20), line(6, 12, 18, 12),
        line(6, 12, 9, 9), line(6, 12, 9, 15), line(18, 12, 15, 9),
        line(18, 12, 15, 15), line(4, 5, 20, 5),
    ];
    static FIT_ICON: [[u8; 5]; 4] = [
        rectangle(3, 3, 20, 20),
        line(7, 7, 7, 17),
        line(7, 7, 17, 7),
        line(7, 7, 16, 16),
    ];
    static DEFAULT_SHOW_ICON: [[u8; 5]; 3] = [
        rectangle(3, 4, 20, 16),
        line(9, 8, 9, 16),
        line(9, 16, 16, 12),
    ];
    let Some(item) = ui_abi::PrintButton::ALL.get(index as usize) else {
        return 0;
    };
    let label = match item {
        Scale => "倍率適用",
        ActualSize => "原寸 100%",
        PaperDimensions => "寸法を適用",
        Preview => "プレビュー",
        Print => "印刷",
        Pdf => "PDF 出力",
        HeaderFormat => "ヘッダー書式",
        ChartFillPage => "用紙いっぱい",
        ChartProportional => "縦横比を維持",
        ChartActualSize => "実寸",
        ApplySettings | ApplyBreaks | ApplyRepeatTitles => "適用",
        LastDataRow => "最終行",
        LastDataColumn => "最終列",
        ExpandPrintArea => "縦横",
        SelectionRange => "選択を指定",
        AddSelectionRange => "選択を追加",
        ExcludeSelectionRange => "選択を除外",
        ClearSelectionRange => "範囲を解除",
        BreakBeforeRow | PartialBreakBeforeRow => "行の前",
        BreakBeforeColumn | PartialBreakBeforeColumn => "列の前",
        ResetBreaks => "全解除",
        RepeatSelectedRows => "選択行",
        RepeatSelectedColumns => "選択列",
        ClearUnsupportedTitles => "未対応見出しを解除",
        ApplyFitPages => "ページ適用",
        FitOneWide => "横1枚",
        FitOnePage => "1枚に収める",
        DefaultSlideShow => "既定",
    };
    match part {
        0 => word_decoration_string(label),
        1 => u64::from_le_bytes(compact_command_metrics(label, 40)),
        2 => file_button_icon(match item {
            Scale | PaperDimensions | ApplySettings | ApplyBreaks | ApplyRepeatTitles => {
                FileCommand::Save
            }
            ActualSize | Preview => FileCommand::Preview,
            Print => FileCommand::Print,
            Pdf => FileCommand::Pdf,
            HeaderFormat => FileCommand::NewBook,
            ChartFillPage => return icon_descriptor(&FILL_PAGE_ICON),
            ChartProportional => return icon_descriptor(&PROPORTIONAL_ICON),
            ChartActualSize => FileCommand::NewDocument,
            ExpandPrintArea => return icon_descriptor(&EXPAND_PRINT_AREA_ICON),
            LastDataColumn => return icon_descriptor(&LAST_DATA_COLUMN_ICON),
            LastDataRow => return icon_descriptor(&LAST_DATA_ROW_ICON),
            SelectionRange => return icon_descriptor(&RANGE_ICON),
            AddSelectionRange => return icon_descriptor(&ADD_RANGE_ICON),
            ExcludeSelectionRange => return icon_descriptor(&EXCLUDE_RANGE_ICON),
            ClearSelectionRange => FileCommand::Close,
            BreakBeforeRow | BreakBeforeColumn | PartialBreakBeforeRow | PartialBreakBeforeColumn => {
                FileCommand::NewBook
            }
            ResetBreaks => FileCommand::Close,
            RepeatSelectedRows | RepeatSelectedColumns => {
                return icon_descriptor(&SHEET_HEADINGS_ICON);
            }
            ClearUnsupportedTitles => return icon_descriptor(&ERASE_ICON),
            ApplyFitPages => return icon_descriptor(&FIT_ICON),
            FitOneWide => return icon_descriptor(&FIT_WIDE),
            FitOnePage => return icon_descriptor(&PROPORTIONAL_ICON),
            DefaultSlideShow => return icon_descriptor(&DEFAULT_SHOW_ICON),
        } as i32),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn file_print_label(index: u32) -> u64 {
    use ui_abi::FilePrintLabel::*;
    word_decoration_string(match index {
        id if id == Resolution as u32 => "印刷解像度 DPI",
        id if id == AutomaticResolution as u32 => "自動",
        id if id == Feed as u32 => "給紙・両面",
        id if id == CustomTray as u32 => "トレイ {id}",
        _ => "",
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn print_field(index: u32, part: u32) -> u64 {
    use ui_abi::PrintField::*;
    let Some(item) = ui_abi::PrintField::ALL.get(index as usize) else {
        return 0;
    };
    let (label, width, hint) = match item {
        Range => (
            "範囲の指定なし",
            145,
            "複数範囲はカンマで区切ります（例 A1:F20,H:J,22:25）。空欄で適用すると指定を解除します。",
        ),
        LegacyRange => ("未対応のXLS印刷範囲", 145, ""),
        FitWide => ("横", 65, "空欄または0は横のページ数を制限しません"),
        FitTall => ("縦", 65, "空欄または0は縦のページ数を制限しません"),
        RepeatRows => ("繰り返す行 1:2", 165, ""),
        RepeatColumns => ("繰り返す列 A:B", 165, ""),
        RowBreaks => ("改ページ行 20,40", 165, ""),
        ColumnBreaks => ("改ページ列 C,F", 165, ""),
        Scale => ("0 / 10〜400", 128, "0 は自動"),
        PaperWidth => ("幅", 100, ""),
        PaperHeight => ("高さ", 100, ""),
        MarginLeft => ("左", 85, ""),
        MarginRight => ("右", 85, ""),
        MarginTop => ("上", 85, ""),
        MarginBottom => ("下", 85, ""),
        MarginHeader => ("ヘッダー", 85, ""),
        MarginFooter => ("フッター", 85, ""),
        Copies => ("部数", 68, ""),
        FirstPage => ("自動", 88, "空欄で前シートから連番"),
        HorizontalDpi => ("水平", 76, ""),
        VerticalDpi => ("垂直", 76, ""),
        Header => ("ヘッダー", 190, ""),
        Footer => ("フッター（&P = ページ）", 220, ""),
        HeaderFont => ("フォント", 167, ""),
        HeaderSize => ("pt", 66, ""),
        PaperSource => ("給紙トレイ", 136, ""),
        Duplex => ("片面・両面", 136, ""),
        HeaderVariant => ("ページ種別", 130, ""),
        HeaderColor => ("#RRGGBB", 100, ""),
        OutputPages => ("全ページ", 112, "例 2-4、奇数、逆順 偶数"),
        OutputLocale => (
            "字形は自動",
            112,
            "印刷と PDF の言語タグを入力して Enter（例 ja-JP）。空欄で自動に戻ります。",
        ),
        SlideRange => ("例 1,3-5", 128, ""),
        SlideScope => ("出力対象", 128, ""),
        SlideShow => ("文書の再生設定", 128, ""),
        SheetScope => ("印刷対象", 192, ""),
        SheetScopeCompact => ("印刷対象", 176, ""),
        SheetMenu => ("追加・解除（{count}件）", 230, ""),
        SheetMenuCompact => ("シート {count}件", 156, ""),
        PartialBreaks => (
            "B20:F20, C2:C8",
            205,
            "指定した行の下、または列の右で区切ります。空欄で適用すると部分改ページを解除します。",
        ),
    };
    match part {
        0 => word_decoration_string(label),
        1 => {
            let (caption, text_size, [vertical, horizontal]) = match item {
                Copies | OutputPages => (14, 16, [4, 6]),
                SheetScopeCompact | SheetMenuCompact => (13, ui_abi::RIBBON_FIELD_TEXT_SIZE, [4, 4]),
                _ => (13, ui_abi::RIBBON_FIELD_TEXT_SIZE, ui_abi::RIBBON_FIELD_PADDING),
            };
            u64::from_le_bytes([width, caption, 0, text_size, vertical, horizontal, 0, 0])
        }
        3 => word_decoration_string(hint),
        n if n >= 4 => {
            let choices: &[(u16, &str)] = match item {
                PaperSource => &[
                    (0, "既定のトレイ"),
                    (1, "上段"),
                    (2, "下段"),
                    (3, "中段"),
                    (4, "手差し"),
                    (5, "封筒"),
                    (6, "封筒手差し"),
                    (7, "自動給紙"),
                    (8, "連続用紙"),
                    (9, "小型用紙"),
                    (10, "大型用紙"),
                    (11, "大容量"),
                    (14, "カセット"),
                ],
                Duplex => &[(0, "既定の印刷面"), (1, "片面"), (2, "長辺とじ"), (3, "短辺とじ")],
                _ => return 0,
            };
            choices.get(((n - 4) / 2) as usize).map_or(0, |&(code, label)| {
                if n.is_multiple_of(2) {
                    u64::from(code) + 1
                } else {
                    word_decoration_string(label)
                }
            })
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn print_item(kind: u32, part: u32) -> u64 {
    use ui_abi::{PrintItem, PrintItemChoice, PrintItemChoice::*};
    let (label, width, choices): (&str, u8, &[(PrintItemChoice, &str)]) = match kind {
        k if k == PrintItem::Errors as u32 => (
            "エラー",
            112,
            &[
                (ErrorDisplayed, "そのまま"),
                (ErrorBlank, "空欄"),
                (ErrorDash, "--"),
                (ErrorNotAvailable, "#N/A"),
            ],
        ),
        k if k == PrintItem::Notes as u32 => (
            "注釈",
            145,
            &[
                (NoteNone, "印刷しない"),
                (NoteAsDisplayed, "画面どおり"),
                (NoteAtEnd, "シートの末尾"),
            ],
        ),
        _ => return 0,
    };
    match part {
        0 => word_decoration_string(label),
        1 => u64::from_le_bytes([width, 0, 0, 15, 5, 6, 0, 0]),
        n => choices
            .get(((n - 2) / 2) as usize)
            .map_or(0, |&(choice, label)| {
                if n.is_multiple_of(2) {
                    choice as u64
                } else {
                    word_decoration_string(label)
                }
            }),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn print_toggle(index: u32, part: u32) -> u64 {
    use ui_abi::PrintToggle::*;
    let Some(item) = ui_abi::PrintToggle::ALL.get(index as usize) else {
        return 0;
    };
    let (label, size, text_size) = match item {
        Landscape => ("横向き", 16, 14),
        Monochrome => ("白黒で印刷", 16, 14),
        Draft => ("下書き印刷", 16, 14),
        Fit => ("ページ数に合わせる", 16, 14),
        DifferentFirst => ("先頭別", 16, 14),
        DifferentOddEven => ("奇偶別", 16, 14),
        MarginGuides => ("余白線", 16, 14),
        CenterHorizontal => ("左右中央", 16, 14),
        CenterVertical => ("上下中央", 16, 14),
        OverThenDown => ("右→下の順序", 16, 14),
        Headings => ("行番号・列記号", 16, 14),
        Grid => ("枠線", 16, 14),
        IgnoreArea => ("範囲を無視", 18, 16),
        IncludeHiddenSlides => ("非表示を含める", 16, 14),
        SheetScreenGrid => ("画面に表示", 18, ui_abi::RIBBON_FIELD_TEXT_SIZE),
        SheetPrintGrid => ("印刷に含める", 18, ui_abi::RIBBON_FIELD_TEXT_SIZE),
        FixedTopMargin => ("上余白を固定", 16, 14),
        FixedBottomMargin => ("下余白を固定", 16, 14),
    };
    match part {
        0 => word_decoration_string(label),
        1 => u64::from_le_bytes([size, text_size, 0, 0, 0, 0, 0, 0]),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn print_target_options(
    chart_sheet: i32,
    chart_available: i32,
    current: u32,
) -> u32 {
    use ui_abi::PrintTarget::*;
    let current =
        if chart_sheet != 0 && (current == Selection as u32 || current == SelectedChart as u32) {
            CurrentSheet as u32
        } else {
            current
        };
    let mut mask = (1 << CurrentSheet as u8) | (1 << Workbook as u8) | (1 << ChosenSheets as u8);
    if chart_sheet == 0 {
        mask |= 1 << Selection as u8;
        if chart_available != 0 {
            mask |= 1 << SelectedChart as u8;
        }
    }
    if current == ChosenSheets as u32 {
        mask |= ui_abi::PRINT_TARGET_SHEET_MENU;
    }
    if current == Workbook as u32
        || current == ChosenSheets as u32
        || (current == CurrentSheet as u32 && chart_sheet == 0)
    {
        mask |= ui_abi::PRINT_TARGET_IGNORE_AREA;
    }
    mask | (current << ui_abi::PRINT_TARGET_CURRENT_SHIFT)
}

#[unsafe(no_mangle)]
pub extern "C" fn print_target_label(index: u32) -> u64 {
    use ui_abi::PrintTarget::*;
    word_decoration_string(match ui_abi::PrintTarget::ALL.get(index as usize) {
        Some(CurrentSheet) => "現在のシート",
        Some(Workbook) => "ブック全体",
        Some(ChosenSheets) => "指定したシート",
        Some(Selection) => "選択範囲",
        Some(SelectedChart) => "選択したグラフ",
        None => "",
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn slide_print_target_options(saved_show: i32) -> u32 {
    if saved_show != 0 { 0b1111 } else { 0b0111 }
}

#[unsafe(no_mangle)]
pub extern "C" fn slide_print_target_label(index: u32) -> u64 {
    use ui_abi::SlidePrintTarget::*;
    word_decoration_string(match ui_abi::SlidePrintTarget::ALL.get(index as usize) {
        Some(All) => "すべてのスライド",
        Some(Current) => "現在のスライド",
        Some(Range) => "番号を指定",
        Some(SavedShow) => "保存済みショー",
        None => "",
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn dimension_groups() -> u64 {
    use ui_abi::DimensionCommand::*;
    [
        InsertRows,
        DeleteRows,
        FormulaRows,
        FormulaColumns,
        InsertColumns,
        DeleteColumns,
        GroupRows,
        UngroupRows,
        GroupColumns,
        UngroupColumns,
        ToggleRows,
        ToggleColumns,
        HideRows,
        ShowRows,
        HideColumns,
        ShowColumns,
    ]
    .into_iter()
    .enumerate()
    .fold(0, |layout, (index, item)| {
        layout | ((item as u64) << (index * 4))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn dimension_enabled(editable: i32, rows: u32, columns: u32) -> u32 {
    use ui_abi::DimensionCommand::*;
    if editable == 0 {
        return 0;
    }
    let [row_max, row_depth, row_adjacent, _] = rows.to_le_bytes();
    let [col_max, col_depth, col_adjacent, _] = columns.to_le_bytes();
    ui_abi::DimensionCommand::ALL
        .into_iter()
        .fold(0, |mask, command| {
            let enabled = match command {
                GroupRows => row_max < 7,
                GroupColumns => col_max < 7,
                UngroupRows => row_max > 0,
                UngroupColumns => col_max > 0,
                ToggleRows => row_adjacent > row_depth,
                ToggleColumns => col_adjacent > col_depth,
                _ => true,
            };
            mask | (u32::from(enabled) << command as u8)
        })
}

#[unsafe(no_mangle)]
pub extern "C" fn dimension_button(index: u32, part: u32) -> u64 {
    use ui_abi::DimensionCommand::*;
    static PLUS: [[u8; 5]; 2] = [line(4, 12, 20, 12), line(12, 4, 12, 20)];
    static MINUS: [[u8; 5]; 1] = [line(4, 12, 20, 12)];
    static OUTLINE: [[u8; 5]; 3] = [
        rectangle(3, 6, 8, 12),
        rectangle(13, 6, 8, 12),
        line(15, 12, 19, 12),
    ];
    static HIDE: [[u8; 5]; 2] = [rectangle(3, 5, 18, 14), line(4, 20, 20, 4)];
    static SHOW: [[u8; 5]; 2] = [rectangle(3, 5, 18, 14), rectangle(10, 9, 4, 6)];
    let (label, icon): (&str, &[[u8; 5]]) = match ui_abi::DimensionCommand::ALL.get(index as usize)
    {
        Some(InsertRows) => ("行を挿入", &PLUS),
        Some(FormulaRows) => ("式付き行", &PLUS),
        Some(FormulaColumns) => ("式付き列", &PLUS),
        Some(DeleteRows) => ("行を削除", &MINUS),
        Some(InsertColumns) => ("列を挿入", &PLUS),
        Some(DeleteColumns) => ("列を削除", &MINUS),
        Some(GroupRows) => ("行をグループ化", &PLUS),
        Some(UngroupRows) => ("行グループ解除", &MINUS),
        Some(GroupColumns) => ("列をグループ化", &PLUS),
        Some(UngroupColumns) => ("列グループ解除", &MINUS),
        Some(ToggleRows) => ("行を折りたたむ／展開", &OUTLINE),
        Some(ToggleColumns) => ("列を折りたたむ／展開", &OUTLINE),
        Some(HideRows) => ("行を隠す", &HIDE),
        Some(ShowRows) => ("行を表示", &SHOW),
        Some(HideColumns) => ("列を隠す", &HIDE),
        Some(ShowColumns) => ("列を表示", &SHOW),
        None => return 0,
    };
    match part {
        0 => word_decoration_string(label),
        1 => {
            let mut metrics = compact_command_metrics(label, 56);
            metrics[1] = 52;
            u64::from_le_bytes(metrics)
        }
        2 => icon_descriptor(icon),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn clipboard_commands(flags: u32) -> u64 {
    use ui_abi::{
        CLIPBOARD_CAN_CUT, CLIPBOARD_COPIED_CELLS, CLIPBOARD_READ_ONLY, CLIPBOARD_SHEET,
        ClipboardButton::*, RIBBON_CONTROL_ENABLED,
    };
    let editable = flags & CLIPBOARD_READ_ONLY == 0;
    let command = |item, enabled| (item as u8 + 1) | (u8::from(enabled) * RIBBON_CONTROL_ENABLED);
    let cut = (flags & CLIPBOARD_CAN_CUT != 0).then_some(command(Cut, editable));
    let partial_paste = (flags & CLIPBOARD_SHEET != 0).then(|| {
        let enabled = editable && flags & CLIPBOARD_COPIED_CELLS != 0;
        [command(PasteStyles, enabled), command(PasteValues, editable), command(PasteTransposed, editable), command(PasteFormulas, enabled)]
    });
    [command(Paste, editable), command(Copy, true)]
        .into_iter()
        .chain(cut)
        .chain(partial_paste.into_iter().flatten())
        .enumerate()
        .fold(0, |plan, (index, item)| plan | (u64::from(item) << (index * 8)))
}

#[unsafe(no_mangle)]
pub extern "C" fn clipboard_button(index: u32, part: u32) -> u64 {
    use ui_abi::ClipboardButton::*;
    static FORMULAS: [[u8; 5]; 7] = [
        line(15, 4, 12, 3),
        line(12, 3, 10, 5),
        line(10, 5, 7, 19),
        line(7, 19, 4, 21),
        line(5, 10, 14, 10),
        line(13, 13, 21, 21),
        line(21, 13, 13, 21),
    ];
    static TRANSPOSE: [[u8; 5]; 7] = [
        rectangle(3, 3, 20, 6),
        line(10, 3, 10, 9),
        line(16, 3, 16, 9),
        rectangle(3, 9, 7, 14),
        line(3, 16, 10, 16),
        line(21, 12, 14, 19),
        line(14, 19, 21, 19),
    ];
    static PASTE: [[u8; 5]; 5] = [
        rectangle(4, 5, 18, 19),
        rectangle(9, 2, 8, 6),
        line(8, 12, 18, 12),
        line(8, 16, 18, 16),
        line(8, 20, 18, 20),
    ];
    static COPY: [[u8; 5]; 4] = [
        rectangle(8, 8, 15, 17),
        line(3, 3, 18, 3),
        line(3, 3, 3, 20),
        line(3, 20, 8, 20),
    ];
    static VALUES: [[u8; 5]; 10] = [
        rectangle(4, 5, 18, 18),
        rectangle(9, 2, 8, 5),
        line(7, 13, 10, 10), line(10, 10, 10, 19),
        line(7, 19, 12, 19),
        line(14, 11, 16, 10), line(16, 10, 19, 12),
        line(19, 12, 19, 14), line(19, 14, 14, 19), line(14, 19, 19, 19),
    ];
    static CUT: [[u8; 5]; 4] = [
        rectangle(3, 16, 6, 6),
        rectangle(17, 16, 6, 6),
        line(8, 16, 20, 3),
        line(18, 16, 6, 3),
    ];
    let (label, icon, min_width, help): (&str, &[[u8; 5]], u8, &str) = match ui_abi::ClipboardButton::ALL.get(index as usize) {
        Some(Paste) => ("貼り付け", &PASTE, 68, "貼り付け"),
        Some(Copy) => ("コピー", &COPY, 68, "コピー"),
        Some(Cut) => ("切り取り", &CUT, 68, "切り取り"),
        Some(PasteFormulas) => ("数式貼付", &FORMULAS, 48, "貼り付け先の書式を残して数式と定数を貼り付けます"),
        Some(PasteStyles) => ("書式貼付", &TEXT_FORMAT_ICON, 48, "アプリでコピーしたセルの書式を貼り付けます"),
        Some(PasteTransposed) => ("行列入替", &TRANSPOSE, 48, "行と列を入れ替えて貼り付けます。外部テキストは値として貼り付けます"),
        Some(PasteValues) => ("値貼付", &VALUES, 48, "値と計算結果、または外部のテキストを貼り付けます（Ctrl+Shift+V）"),
        None => return 0,
    };
    match part {
        0 => word_decoration_string(label),
        1 => u64::from_le_bytes(compact_command_metrics(label, min_width)),
        2 => icon_descriptor(icon),
        3 => word_decoration_string(help),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn slide_structure_commands(index: u32, count: u32, flags: u32) -> u64 {
    use ui_abi::{ItemStructureButton::*, RIBBON_CONTROL_ENABLED};
    let editable = flags & 1 == 0;
    let selected = index < count;
    let hidden = flags & 2 != 0;
    let command =
        |item, enabled| (item as u8 + 1) | (u8::from(editable && enabled) * RIBBON_CONTROL_ENABLED);
    u64::from_le_bytes([
        command(Add, true),
        command(Remove, selected && count > 1),
        command(MoveEarlier, selected && index > 0),
        command(MoveLater, selected && index + 1 < count),
        command(if hidden { Show } else { Hide }, selected),
        command(Duplicate, selected),
        0,
        0,
    ])
}

#[unsafe(no_mangle)]
pub extern "C" fn slide_structure_button(index: u32, part: u32) -> u64 {
    structure_button(index, part, false)
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_structure_commands(flags: u32) -> u32 {
    use ui_abi::RIBBON_CONTROL_ENABLED;
    let editable = flags & 1 == 0;
    u32::from_le_bytes([
        1 | (u8::from(editable) * RIBBON_CONTROL_ENABLED),
        2 | (u8::from(editable && flags & 2 != 0) * RIBBON_CONTROL_ENABLED),
        (ui_abi::ItemStructureButton::Duplicate as u8 + 1) | (u8::from(editable) * RIBBON_CONTROL_ENABLED),
        0,
    ])
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_tab_menu(available: u32) -> u64 {
    use ui_abi::{SHEET_MENU_EDIT, SHEET_MENU_REVEAL};
    let available = available as u8;
    let enabled = if available & SHEET_MENU_EDIT != 0 {
        available
    } else {
        0
    };
    let height = if enabled & SHEET_MENU_REVEAL != 0 {
        194
    } else {
        150
    };
    u64::from_le_bytes([enabled, height, 19, 8, 10, 7, 32, 1])
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_tab_menu_rows(enabled: u32) -> u32 {
    use ui_abi::*;
    let reveal = if enabled & u32::from(SHEET_MENU_REVEAL) != 0 {
        SHEET_MENU_REVEAL_ROW
    } else {
        0
    };
    u32::from_le_bytes([
        SHEET_MENU_NAME_ROW,
        SHEET_MENU_MOVE_ROW,
        SHEET_MENU_STRUCTURE_ROW,
        reveal,
    ])
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_tab_drop_target(
    source: u32,
    target: u32,
    width: f32,
    dx: f32,
    dy: f32,
    copy_x: f32,
) -> u64 {
    let copy = copy_x >= 0.;
    if (!copy && source == target) || !width.is_finite() || width <= 0. || sheet_tab_drag_started(dx, dy) == 0 {
        return 0;
    }
    let extent = width.min(if copy { 3. } else { 2. });
    let after = if copy { copy_x >= width / 2. } else { source < target };
    let x = if after {
        width - extent
    } else {
        0.
    };
    u64::from(x.to_bits()) | (u64::from(extent.to_bits()) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_tab_drag_started(dx: f32, dy: f32) -> i32 {
    i32::from(dx * dx + dy * dy >= 36.)
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_tab_edge_scroll(offset: f32, width: f32, content: f32, x: f32) -> f32 {
    if !(0. <= x && x < width) {
        return offset;
    }
    let edge = 24_f32.min(width / 3.);
    let delta = if x < edge {
        -16.
    } else if x >= width - edge {
        16.
    } else {
        0.
    };
    ribbon_scroll_limit(offset + delta, width, content)
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_tab_menu_open(selected: i32, spreadsheet: i32, read_only: i32) -> u32 {
    if selected == 0 || spreadsheet == 0 {
        return 0;
    }
    ui_abi::SHEET_MENU_OPEN
        | if read_only == 0 {
            ui_abi::SHEET_MENU_FOCUS_NAME
        } else {
            0
        }
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_tab_menu_axis(
    viewport: f32,
    desired: f32,
    status: f32,
    vertical: i32,
) -> u64 {
    let available = if vertical != 0 {
        (viewport - status - 2.).max(0.)
    } else {
        viewport.max(0.)
    };
    let extent = desired.min(available);
    let space = available - extent;
    let start = if vertical != 0 {
        space
    } else {
        90_f32.min(space)
    };
    u64::from(start.to_bits()) | (u64::from(extent.to_bits()) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_tab_style(flags: u32) -> u64 {
    let active = flags & 1 != 0;
    let underline = if active { 2 } else { u8::from(flags & 2 != 0) };
    u64::from_le_bytes([11, 2, 8, underline, 12, 24, 104, 69])
}

#[unsafe(no_mangle)]
pub extern "C" fn sheet_structure_button(index: u32, part: u32) -> u64 {
    if index > 1 && index != ui_abi::ItemStructureButton::Duplicate as u32 {
        return 0;
    }
    structure_button(index, part, true)
}

fn structure_button(index: u32, part: u32, sheet: bool) -> u64 {
    use ui_abi::ItemStructureButton::*;
    const ADD: [[u8; 5]; 3] = [
        rectangle(3, 4, 18, 15),
        line(8, 11, 16, 11),
        line(12, 7, 12, 15),
    ];
    const DUPLICATE: [[u8; 5]; 2] = [rectangle(3, 3, 13, 12), rectangle(8, 8, 13, 12)];
    const REMOVE: [[u8; 5]; 2] = [rectangle(3, 4, 18, 15), line(8, 11, 16, 11)];
    const EARLIER: [[u8; 5]; 3] = [line(6, 12, 20, 12), line(5, 12, 11, 6), line(5, 12, 11, 18)];
    const LATER: [[u8; 5]; 3] = [
        line(4, 12, 18, 12),
        line(19, 12, 13, 6),
        line(19, 12, 13, 18),
    ];
    const HIDE: [[u8; 5]; 2] = [rectangle(3, 4, 18, 15), line(4, 21, 20, 3)];
    const SHOW: [[u8; 5]; 3] = [
        rectangle(3, 4, 18, 15),
        line(7, 12, 11, 15),
        line(11, 15, 17, 8),
    ];
    let (label, icon): (&str, &[[u8; 5]]) =
        match ui_abi::ItemStructureButton::ALL.get(index as usize) {
            Some(Add) => (
                if sheet {
                    "新規シート"
                } else {
                    "新規スライド"
                },
                &ADD,
            ),
            Some(Duplicate) => ("複製", &DUPLICATE),
            Some(Remove) => ("削除", &REMOVE),
            Some(MoveEarlier) => ("前へ移動", &EARLIER),
            Some(MoveLater) => ("後へ移動", &LATER),
            Some(Hide) => ("非表示", &HIDE),
            Some(Show) => ("再表示", &SHOW),
            None => return 0,
        };
    match part {
        0 => word_decoration_string(label),
        1 => u64::from_le_bytes(compact_command_metrics(label, 48)),
        2 => icon_descriptor(icon),
        _ => 0,
    }
}

static mut SLIDE_OPTION_PREFIX: [u8; 64] = [0; 64];

#[unsafe(no_mangle)]
pub extern "C" fn slide_option_prefix(index: u64, flags: u32) -> u64 {
    let mut number = index.saturating_add(1);
    let mut digits = [0u8; 20];
    let mut start = digits.len();
    loop {
        start -= 1;
        digits[start] = b'0' + (number % 10) as u8;
        number /= 10;
        if number == 0 {
            break;
        }
    }
    let hidden = if flags & 1 != 0 {
        "〔非表示〕"
    } else {
        ""
    };
    let untitled = if flags & 2 != 0 { "無題" } else { "" };
    let ptr = core::ptr::addr_of_mut!(SLIDE_OPTION_PREFIX).cast::<u8>();
    let mut length = 0;
    for part in [
        &digits[start..],
        b" ",
        hidden.as_bytes(),
        untitled.as_bytes(),
    ] {
        // The largest prefix is 20 decimal digits, one space, and 21 UTF-8 bytes.
        unsafe { core::ptr::copy_nonoverlapping(part.as_ptr(), ptr.add(length), part.len()) };
        length += part.len();
    }
    (ptr as u64) | ((length as u64) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn slide_picker(part: u32) -> u64 {
    match part {
        0 => word_decoration_string("スライド"),
        1 => {
            let [menu_low, menu_high] = 340u16.to_le_bytes();
            u64::from_le_bytes([140, 14, 5, 8, menu_low, menu_high, 0, 0])
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn slide_picker_select(index: u64, count: u64) -> u64 {
    if index < count { index + 1 } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "C" fn slide_handout_commands(flags: u32) -> u64 {
    use ui_abi::{RIBBON_CONTROL_ENABLED, RIBBON_FIELD_TEXT_SIZE, SlideHandoutButton::*};
    let editable = flags & 1 == 0;
    let single = flags & 2 != 0;
    let ordered = flags & 64 != 0;
    let command =
        |item, enabled| (item as u8 + 1) | (u8::from(editable && enabled) * RIBBON_CONTROL_ENABLED);
    let selected = ((flags >> 2) as u8 & 0b011)
        | if single { (flags >> 2) as u8 & 4 } else { 0 }
        | if ordered { (flags >> 2) as u8 & 8 } else { 0 }
        | ((flags >> 3) as u8 & 16);
    u64::from_le_bytes([
        command(Frame, true),
        command(Hidden, true),
        command(Fit, single),
        command(Vertical, ordered),
        command(RightToLeft, true),
        selected | (4 << 5),
        208,
        RIBBON_FIELD_TEXT_SIZE,
    ])
}

#[unsafe(no_mangle)]
pub extern "C" fn slide_handout_button(index: u32, part: u32) -> u64 {
    use ui_abi::SlideHandoutButton::*;
    static FRAME: [[u8; 5]; 1] = [rectangle(3, 4, 18, 15)];
    static HIDDEN: [[u8; 5]; 2] = [rectangle(3, 4, 18, 15), line(4, 21, 20, 3)];
    static FIT: [[u8; 5]; 4] = [
        rectangle(3, 3, 18, 18),
        line(7, 7, 17, 17),
        line(7, 7, 12, 7),
        line(12, 17, 17, 17),
    ];
    static VERTICAL: [[u8; 5]; 4] = [
        rectangle(3, 3, 11, 7),
        rectangle(3, 14, 11, 7),
        line(18, 4, 18, 19),
        line(18, 19, 21, 15),
    ];
    static RIGHT_TO_LEFT: [[u8; 5]; 5] = [
        rectangle(3, 3, 7, 8),
        rectangle(14, 3, 7, 8),
        line(20, 17, 4, 17),
        line(4, 17, 8, 13),
        line(4, 17, 8, 21),
    ];
    let (label, width, icon): (&str, u8, &[[u8; 5]]) =
        match ui_abi::SlideHandoutButton::ALL.get(index as usize) {
            Some(Frame) => ("枠線", 36, &FRAME),
            Some(Hidden) => ("非表示も印刷", 58, &HIDDEN),
            Some(Fit) => ("用紙に合わせる", 66, &FIT),
            Some(Vertical) => ("縦に並べる", 58, &VERTICAL),
            Some(RightToLeft) => ("右から左", 52, &RIGHT_TO_LEFT),
            None => return 0,
        };
    match part {
        0 => word_decoration_string(label),
        1 => u64::from_le_bytes(compact_command_metrics(label, width)),
        2 => icon_descriptor(icon),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pivot_value_option(aggregate: u32, slot: u32, label: u32) -> u64 {
    let options: &[(u64, &str)] = if aggregate == 0 {
        &[
            (1, "通常"),
            (2, "総計に対する比率"),
            (3, "列集計に対する比率"),
            (4, "行集計に対する比率"),
            (5, "指数"),
        ]
    } else {
        &[
            (1, "合計"),
            (2, "平均"),
            (3, "個数"),
            (4, "数値の個数"),
            (5, "最小値"),
            (6, "最大値"),
            (7, "積"),
            (8, "標本分散"),
            (9, "母分散"),
            (10, "標本標準偏差"),
            (11, "母標準偏差"),
        ]
    };
    options.get(slot as usize).map_or(0, |&(id, text)| {
        if label == 0 { id } else { word_decoration_string(text) }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn slide_handout_options(colors: u32) -> u64 {
    // Each nonzero nibble is a one-based index into the matching option list.
    if colors != 0 { 0x321 } else { 0x9_8765_4321 }
}

#[unsafe(no_mangle)]
pub extern "C" fn slide_handout_option_label(colors: u32, index: u32) -> u64 {
    let labels: &[&str] = if colors != 0 {
        &["カラー", "グレー印刷", "白黒印刷"]
    } else {
        &[
            "フルページのスライド",
            "用紙1枚に2スライド",
            "3スライド＋メモ欄",
            "用紙1枚に4スライド",
            "用紙1枚に6スライド",
            "用紙1枚に9スライド",
            "ノートページ",
            "配布資料（1スライド）",
            "アウトライン",
        ]
    };
    labels
        .get(index as usize)
        .map_or(0, |label| word_decoration_string(label))
}

#[unsafe(no_mangle)]
pub extern "C" fn data_group_plan(available: u32, page: u32) -> u64 {
    use ui_abi::DataGroup::*;
    if page >= 2 {
        return 0;
    }
    let narrow = available & ui_abi::DATA_PAGE_NARROW != 0;
    let page_kind = available >> ui_abi::DATA_PAGE_SHIFT;
    let visible = |group: ui_abi::DataGroup| {
        use ui_abi::DataPage;
        match group {
            Sort | Filter | Cleanup => page_kind == DataPage::Edit as u32,
            Summary => page_kind == DataPage::Summary as u32,
            Names | Table => page_kind == (if narrow { DataPage::Sheet } else { DataPage::Edit }) as u32,
            Sheet => page_kind == DataPage::Sheet as u32,
            Validation => page_kind == DataPage::Validation as u32,
            _ => page_kind == DataPage::Pivot as u32,
        }
    };
    let mut plan = [0; 8];
    for (slot, group) in plan.iter_mut().zip(
        ui_abi::DataGroup::ALL
            .into_iter()
            .filter(|group| available & (1 << *group as u32) != 0)
            .filter(|group| page_kind == 0 || visible(*group))
            .skip(page as usize * 8),
    ) {
        let separator = matches!(
            group,
            PivotPrint | SelectedPivot | PivotCaches | Sort | Filter | Cleanup | Summary
        );
        *slot = (group as u8 + 1) | (u8::from(separator) * ui_abi::DATA_GROUP_SEPARATOR);
    }
    u64::from_le_bytes(plan)
}

#[unsafe(no_mangle)]
pub extern "C" fn data_group_metrics() -> u32 {
    u32::from_le_bytes([74, 13, 2, 74])
}

#[unsafe(no_mangle)]
pub extern "C" fn data_group_label(index: u32) -> u64 {
    use ui_abi::DataGroup::*;
    let label = match ui_abi::DataGroup::ALL.get(index as usize) {
        Some(PivotPrint) => "ピボットの印刷",
        Some(Table) => "テーブル",
        Some(Names) => "名前",
        Some(SelectedPivot) => "シートのピボットテーブル",
        Some(PivotName) => "ピボット設定",
        Some(PivotError) => "エラー表示",
        Some(PivotMissing) => "空白表示",
        Some(PivotValues) => "値フィールド",
        Some(PivotCaches) => "ピボットキャッシュ（ブック全体）",
        Some(Sort) => "並べ替え",
        Some(Filter) => "フィルター",
        Some(Cleanup) => "データ整理",
        Some(Summary) => "集計",
        Some(Sheet) => "シート",
        Some(Validation) => "入力規則",
        None => return 0,
    };
    word_decoration_string(label)
}

#[unsafe(no_mangle)]
pub extern "C" fn data_controls(read_only: i32, active: i32, section: i32) -> u64 {
    use ui_abi::{DataControl::*, DataSection, RIBBON_CONTROL_ENABLED};
    let enable_sort = u8::from(read_only == 0) * RIBBON_CONTROL_ENABLED;
    let editable = |item| (item as u8 + 1) | enable_sort;
    let has = |flag| active as u8 & flag != 0;
    let control = |item, enabled| (item as u8 + 1) | (u8::from(enabled) * RIBBON_CONTROL_ENABLED);
    if section == DataSection::Table as i32 {
        if read_only != 0 || !has(ui_abi::DATA_TABLE_HAS_PACKAGE) {
            return 0;
        }
        return u64::from(control(ResizeTable, has(ui_abi::DATA_TABLE_HAS_ROWS)));
    }
    if section == DataSection::PivotValues as i32 {
        return u64::from_le_bytes([
            editable(PivotValueField),
            editable(PivotValueAggregate),
            editable(PivotValueDisplay),
            0,
            0,
            0,
            0,
            0,
        ]);
    }
    if section == DataSection::PivotIdentity as i32 {
        return u64::from_le_bytes([
            editable(PivotName),
            control(ApplyPivotName, read_only == 0 && active != 0),
            editable(PivotStyle),
            0,
            0,
            0,
            0,
            0,
        ]);
    }
    if section == DataSection::PivotPrint as i32 {
        return u64::from_le_bytes([
            editable(PivotPrintTitles),
            editable(PivotPrintItems),
            editable(PivotItemPageBreak),
            control(PreviewPivot, true),
            0,
            0,
            0,
            0,
        ]);
    }
    if section == DataSection::PivotStyleOptions as i32 {
        return u64::from_le_bytes([
            control(PivotStyleRowHeaders, read_only == 0 && active != 0),
            control(PivotStyleColumnHeaders, read_only == 0 && active != 0),
            control(PivotStyleRowStripes, read_only == 0 && active != 0),
            control(PivotStyleColumnStripes, read_only == 0 && active != 0),
            0,
            0,
            0,
            0,
        ]);
    }
    if section == DataSection::PivotErrorCaption as i32
        || section == DataSection::PivotMissingCaption as i32
    {
        let caption = if section == DataSection::PivotErrorCaption as i32 {
            PivotErrorCaption
        } else {
            PivotMissingCaption
        };
        return u64::from_le_bytes([
            editable(caption),
            editable(ApplyPivotCaption),
            editable(ResetPivotCaption),
            0,
            0,
            0,
            0,
            0,
        ]);
    }
    if section == DataSection::SelectedPivot as i32 {
        let refresh = read_only == 0 && has(ui_abi::DATA_PIVOT_CAN_REFRESH);
        let source = read_only == 0 && has(ui_abi::DATA_PIVOT_EDIT_SOURCE);
        let schedule = if has(ui_abi::DATA_PIVOT_SCHEDULED) {
            PivotUnschedule
        } else {
            PivotSchedule
        };
        return u64::from_le_bytes([
            control(PivotTableChoice, true),
            control(PivotRefresh, refresh),
            control(PivotSource, has(ui_abi::DATA_PIVOT_HAS_SOURCE)),
            control(
                PivotDetails,
                read_only == 0 && has(ui_abi::DATA_PIVOT_DETAIL_CELL),
            ),
            control(schedule, refresh),
            if source {
                control(PivotSourceRange, true)
            } else {
                0
            },
            if source {
                control(ApplyPivotSourceRange, true)
            } else {
                0
            },
            if source {
                control(ResetPivotSourceRange, has(ui_abi::DATA_PIVOT_SOURCE_DRAFT))
            } else {
                0
            },
        ]);
    }
    if section == DataSection::PivotCaches as i32 {
        return u64::from_le_bytes([
            control(CacheCompare, true),
            editable(CacheRefresh),
            control(
                CacheSchedule,
                read_only == 0 && has(ui_abi::DATA_CACHE_CAN_SCHEDULE),
            ),
            control(
                CacheUnschedule,
                read_only == 0 && has(ui_abi::DATA_CACHE_CAN_UNSCHEDULE),
            ),
            0,
            0,
            0,
            0,
        ]);
    }
    if section == DataSection::Sheet as i32 {
        let movement = |item, direction| {
            let enabled = u8::from(read_only == 0 && active as u8 & direction != 0);
            (item as u8 + 1) | (enabled * RIBBON_CONTROL_ENABLED)
        };
        return u64::from_le_bytes([
            editable(SheetName),
            editable(RenameSheet),
            movement(MoveSheetLeft, ui_abi::DATA_SHEET_CAN_MOVE_LEFT),
            movement(MoveSheetRight, ui_abi::DATA_SHEET_CAN_MOVE_RIGHT),
            0,
            0,
            0,
            0,
        ]);
    }
    if section == DataSection::PivotFields as i32 {
        return u64::from_le_bytes([
            editable(PivotRows),
            editable(PivotValues),
            editable(PivotColumns),
            editable(PivotAggregate),
            editable(PivotDisplay),
            0,
            0,
            0,
        ]);
    }
    if section == DataSection::PivotFilters as i32 {
        let wrap = if active != 0 {
            PivotItemsPerRow
        } else {
            PivotItemsPerColumn
        };
        return u64::from_le_bytes([
            editable(PivotFilterColumns),
            editable(PivotFilterValue),
            editable(PivotFilterCells),
            editable(wrap),
            editable(PivotAcross),
            0,
            0,
            0,
        ]);
    }
    if section == DataSection::Summary as i32 {
        return u64::from_le_bytes([
            (SummaryRange as u8 + 1) | enable_sort,
            (SummaryDetails as u8 + 1) | enable_sort,
            (Summarize as u8 + 1) | enable_sort,
            (CreatePivot as u8 + 1) | enable_sort,
            (LinkedSummary as u8 + 1) | enable_sort,
            (RefreshLinkedSummary as u8 + 1) | enable_sort,
            0,
            0,
        ]);
    }
    u64::from_le_bytes([
        (Ascending as u8 + 1) | enable_sort,
        (Descending as u8 + 1) | enable_sort,
        (KeyColumn as u8 + 1) | enable_sort,
        (Header as u8 + 1) | enable_sort,
        (SortReading as u8 + 1) | enable_sort,
        (FilterQuery as u8 + 1) | RIBBON_CONTROL_ENABLED,
        (if active != 0 {
            FilterActive
        } else {
            FilterInactive
        }) as u8
            + 1,
        ((if active != 0 {
            ClearFilter
        } else {
            ApplyFilter
        }) as u8
            + 1)
            | RIBBON_CONTROL_ENABLED,
    ])
}

#[unsafe(no_mangle)]
pub extern "C" fn pivot_print_button_state(editable: i32, current: i32) -> u32 {
    let available = matches!(current, 0 | 1);
    u32::from(editable != 0 && available) | (u32::from(current == 1) << 1)
}

#[unsafe(no_mangle)]
pub extern "C" fn data_button(index: u32, part: u32) -> u64 {
    use ui_abi::DataControl::*;
    const fn sort_icon(tip: u8, arm: u8) -> [[u8; 5]; 9] {
        [
            line(2, 10, 6, 2),
            line(6, 2, 10, 10),
            line(4, 7, 8, 7),
            line(2, 15, 10, 15),
            line(10, 15, 2, 23),
            line(2, 23, 10, 23),
            line(19, 3, 19, 23),
            line(14, arm, 19, tip),
            line(24, arm, 19, tip),
        ]
    }
    static UP: [[u8; 5]; 9] = sort_icon(3, 8);
    static DOWN: [[u8; 5]; 9] = sort_icon(23, 18);
    static FILTER: [[u8; 5]; 6] = [
        line(3, 4, 23, 4),
        line(23, 4, 16, 13),
        line(16, 13, 16, 20),
        line(16, 20, 11, 23),
        line(11, 23, 11, 13),
        line(11, 13, 3, 4),
    ];
    let button_metrics = [32, 29, 17, 8, 1, 2, 0, 0];
    let pivot_input = |width| [width, 0, 0, 11, 2, 10, 0, 0];
    let sheet_action = [46, 29, 17, 8, 1, 2, 0, 0];
    let compact = [29, 25, 14, 8, 1, 3, 0, 0];
    static APPLY: [[u8; 5]; 2] = [line(5, 14, 11, 20), line(11, 20, 22, 6)];
    static RESET: [[u8; 5]; 5] = [
        line(4, 10, 17, 10),
        line(17, 10, 22, 15),
        line(22, 15, 16, 21),
        line(4, 10, 10, 4),
        line(4, 10, 10, 16),
    ];
    static RENAME: [[u8; 5]; 5] = [
        rectangle(3, 3, 15, 20),
        line(7, 8, 14, 8),
        line(7, 12, 12, 12),
        line(11, 19, 23, 7),
        line(11, 19, 10, 22),
    ];
    static LEFT: [[u8; 5]; 3] = [line(4, 13, 23, 13), line(4, 13, 11, 6), line(4, 13, 11, 20)];
    static RIGHT: [[u8; 5]; 3] = [
        line(3, 13, 22, 13),
        line(22, 13, 15, 6),
        line(22, 13, 15, 20),
    ];
    static SUM: [[u8; 5]; 4] = [
        line(22, 4, 5, 4),
        line(5, 4, 14, 13),
        line(14, 13, 5, 22),
        line(5, 22, 22, 22),
    ];
    static LOOKUP: [[u8; 5]; 5] = [
        line(5, 5, 15, 5),
        line(15, 5, 15, 15),
        line(15, 15, 5, 15),
        line(5, 15, 5, 5),
        line(15, 15, 23, 23),
    ];
    static DETAILS: [[u8; 5]; 4] = [
        rectangle(4, 3, 17, 21),
        line(8, 8, 17, 8),
        line(8, 13, 17, 13),
        line(8, 18, 17, 18),
    ];
    static SCHEDULE: [[u8; 5]; 4] = [
        rectangle(3, 5, 20, 18),
        line(3, 10, 23, 10),
        line(8, 2, 8, 7),
        line(18, 2, 18, 7),
    ];
    static CANCEL: [[u8; 5]; 3] = [
        rectangle(3, 5, 20, 18),
        line(8, 9, 18, 19),
        line(18, 9, 8, 19),
    ];
    let (label, icon, metrics): (&str, &[[u8; 5]], [u8; 8]) =
        match ui_abi::DataControl::ALL.get(index as usize) {
            Some(Ascending) => ("昇順", &UP, button_metrics),
            Some(Descending) => ("降順", &DOWN, button_metrics),
            Some(KeyColumn) => ("キー列（例 A,-B）", &[], [116, 0, 0, 11, 3, 0, 0, 0]),
            Some(Header) => ("先頭行は見出し", &[], [0, 0, 0, 10, 0, 0, 0, 0]),
            Some(SortReading) => ("読み順", &[], [0, 0, 0, 11, 0, 0, 0, 0]),
            Some(FilterQuery) => ("行の絞り込み", &[], [110, 0, 0, 12, 4, 0, 0, 0]),
            Some(FilterInactive) => ("すべての行", &[], [0, 0, 0, 9, 0, 0, 0, 0]),
            Some(FilterActive) => ("適用中", &[], [0, 0, 0, 9, 0, 0, 0, 0]),
            Some(ApplyFilter) => ("適用", &FILTER, button_metrics),
            Some(ClearFilter) => ("解除", &FILTER, button_metrics),
            Some(SummaryRange) => ("範囲 A1:B6", &[], [112, 0, 0, 12, 4, 0, 0, 0]),
            Some(SummaryDetails) => ("統計も出力", &[], [0, 0, 0, 12, 0, 0, 0, 0]),
            Some(Summarize) => ("項目別集計", &SUM, [46, 29, 17, 8, 1, 2, 0, 0]),
            Some(RefreshLinkedSummary) => ("連動更新", &SUM, [46, 29, 17, 8, 1, 2, 0, 0]),
            Some(LinkedSummary) => ("連動合計", &SUM, [46, 29, 17, 8, 1, 2, 0, 0]),
            Some(CreatePivot) => ("ピボット作成", &SUM, [54, 29, 17, 8, 1, 2, 0, 0]),
            Some(PivotRows) => ("分類列", &[], pivot_input(42)),
            Some(PivotValues) => ("値列", &[], pivot_input(42)),
            Some(PivotColumns) => ("列方向", &[], pivot_input(42)),
            Some(PivotAggregate) => ("集計方法", &[], [112, 0, 0, 10, 3, 0, 0, 0]),
            Some(PivotDisplay) => ("表示方法", &[], [112, 0, 0, 10, 3, 0, 0, 0]),
            Some(PivotFilterColumns) => ("フィルター列（例 C,E）", &[], pivot_input(76)),
            Some(PivotFilterValue) => ("先頭列の項目文字列", &[], pivot_input(78)),
            Some(PivotFilterCells) => ("項目セル（例 C2,E4）", &[], pivot_input(78)),
            Some(PivotItemsPerColumn) => ("列あたりの件数", &[], pivot_input(44)),
            Some(PivotItemsPerRow) => ("行あたりの件数", &[], pivot_input(44)),
            Some(PivotAcross) => ("横から並べる", &[], [0, 13, 0, 10, 0, 0, 0, 0]),
            Some(SheetName) => ("シート名", &[], [100, 0, 0, 12, 4, 0, 0, 0]),
            Some(RenameSheet) => ("名前を変更", &RENAME, sheet_action),
            Some(MoveSheetLeft) => ("左へ移動", &LEFT, [38, 29, 17, 8, 1, 2, 0, 0]),
            Some(MoveSheetRight) => ("右へ移動", &RIGHT, [38, 29, 17, 8, 1, 2, 0, 0]),
            Some(PivotRefresh) => ("再集計", &SUM, button_metrics),
            Some(PivotSource) => ("元データへ", &LOOKUP, sheet_action),
            Some(PivotSourceRange) => ("元データ範囲", &[], [95, 0, 0, 11, 3, 0, 0, 0]),
            Some(ApplyPivotSourceRange) => ("範囲適用", &APPLY, sheet_action),
            Some(ResetPivotSourceRange) => ("入力を戻す", &RESET, sheet_action),
            Some(PivotDetails) => ("明細を表示", &DETAILS, sheet_action),
            Some(PivotSchedule) => ("次回更新を予約", &SCHEDULE, [62, 29, 17, 8, 1, 2, 0, 0]),
            Some(PivotUnschedule) => ("予約を解除", &CANCEL, sheet_action),
            Some(CacheCompare) => ("元データ照合", &LOOKUP, [54, 29, 17, 8, 1, 2, 0, 0]),
            Some(CacheRefresh) => ("一括再集計", &SUM, sheet_action),
            Some(CacheSchedule) => ("次回更新", &SCHEDULE, [38, 29, 17, 8, 1, 2, 0, 0]),
            Some(CacheUnschedule) => ("予約解除", &CANCEL, [38, 29, 17, 8, 1, 2, 0, 0]),
            Some(PivotName) => ("ピボット名", &[], [140, 0, 0, 11, 3, 0, 0, 0]),
            Some(PivotStyle) => ("ピボット書式", &[], [155, 0, 0, 11, 3, 0, 0, 0]),
            Some(PivotStyleRowHeaders) => ("行見出し", &[], [75, 0, 0, 11, 3, 0, 0, 0]),
            Some(PivotStyleColumnHeaders) => ("列見出し", &[], [75, 0, 0, 11, 3, 0, 0, 0]),
            Some(PivotStyleRowStripes) => ("行の縞", &[], [75, 0, 0, 11, 3, 0, 0, 0]),
            Some(PivotStyleColumnStripes) => ("列の縞", &[], [75, 0, 0, 11, 3, 0, 0, 0]),
            Some(ApplyPivotName | ApplyPivotCaption) => ("適用", &APPLY, compact),
            Some(PivotErrorCaption) => ("空欄で非表示", &[], [125, 0, 0, 11, 3, 0, 0, 0]),
            Some(PivotMissingCaption) => ("空白セルの表示文字列", &[], [125, 0, 0, 11, 3, 0, 0, 0]),
            Some(ResetPivotCaption) => ("既定", &RESET, compact),
            Some(PivotPrintTitles) => ("印刷タイトル", &DETAILS, [56, 29, 17, 8, 1, 2, 0, 0]),
            Some(PivotPrintItems) => ("親項目を印刷", &DETAILS, [62, 29, 17, 8, 1, 2, 0, 0]),
            Some(PivotItemPageBreak) => ("最上位で改ページ", &DETAILS, [76, 29, 17, 8, 1, 2, 0, 0]),
            Some(PreviewPivot) => ("表をプレビュー", &LOOKUP, [64, 29, 17, 8, 1, 2, 0, 0]),
            Some(PivotTableChoice) => ("ピボットを選択", &[], [180, 0, 0, 11, 3, 10, 0, 0]),
            Some(PivotValueField) => ("値フィールド", &[], [135, 0, 0, 11, 3, 0, 0, 0]),
            Some(PivotValueAggregate) => ("集計方法", &[], [135, 0, 0, 11, 3, 0, 0, 0]),
            Some(PivotValueDisplay) => ("表示方法", &[], [135, 0, 0, 11, 3, 0, 0, 0]),
            Some(PivotValueFormatHeading) => ("値の表示形式", &[], [0, 0, 0, 10, 0, 0, 0, 0]),
            Some(PivotValueFormatPreset) => ("ユーザー定義", &[], [135, 0, 0, 11, 3, 0, 0, 0]),
            Some(PivotValueFormatCode) => ("書式コード", &[], [135, 0, 0, 11, 3, 0, 0, 0]),
            Some(PivotPageItems) => ("複数選択", &[], [250, 0, 0, 13, 4, 12, 0, 0]),
            Some(PivotPageApply) => ("適用", &[], pivot_input(38)),
            Some(ResizeTable) => ("選択範囲に変更", &DETAILS, [62, 29, 17, 8, 1, 2, 0, 0]),
            None => return 0,
        };
    match part {
        0 => word_decoration_string(label),
        1 if !icon.is_empty() => u64::from_le_bytes(compact_command_metrics(label, metrics[0])),
        1 => u64::from_le_bytes(metrics),
        2 if !icon.is_empty() => icon_descriptor(icon),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_search(kind: i32, has_query: i32, read_only: i32) -> u64 {
    use ui_abi::SearchControl::*;
    ui_abi::SearchControl::ALL
        .into_iter()
        .filter(|item| match item {
            ReplaceArea | ReplaceSheet | ReplaceBook | WholeCell | SkipFormulas | BookSearch | SheetWidth | VisibleCells | IgnoreCase | Wildcards => kind == 0,
            ReplaceAll => kind != 0,
            SlideWidth => kind == 2,
            ReplaceSelection | WordControls | WordWidth => kind == 1,
            _ => true,
        })
        .fold(0, |plan, item| {
            let enabled = match item {
                FindNext => has_query != 0,
                Replacement => read_only == 0,
                ReplaceSelection | ReplaceAll | ReplaceArea | ReplaceSheet | ReplaceBook => read_only == 0 && has_query != 0,
                Query | WordControls | WordWidth | SheetWidth | SlideWidth | WholeCell | SkipFormulas | BookSearch | VisibleCells | IgnoreCase | Wildcards => true,
            };
            // Two bits per control in ABI order: absent, disabled, enabled.
            plan | ((1 + u64::from(enabled)) << (item as u32 * 2))
        })
}

#[unsafe(no_mangle)]
pub extern "C" fn search_button(index: u32, part: u32) -> u64 {
    use ui_abi::SearchControl::*;
    let Some(item) = ui_abi::SearchControl::ALL.get(index as usize) else {
        return 0;
    };
    let input = |label| match part {
        0 => word_decoration_string(label),
        1 => u64::from_le_bytes([164, 0, 0, 14, 5, 7, 0, 0]),
        _ => 0,
    };
    let (label, icon): (&str, &[[u8; 5]]) = match item {
        Query => return input("検索する文字列"),
        Replacement => return input("置換後の文字列"),
        WholeCell | SkipFormulas | BookSearch | WordWidth | SheetWidth | SlideWidth | VisibleCells | IgnoreCase | Wildcards => {
            let (label, hint) = match item {
                WordWidth | SheetWidth | SlideWidth => ("全半角を無視", "英数字・記号・空白・カタカナの全角と半角を同じ文字として検索・置換します"),
                BookSearch => ("ブック内を検索", "表示シートを順に検索します。非表示シートは一致数だけを表示します"),
                Wildcards => ("ワイルドカード", "? は1文字、* は0文字以上。~?、~*、~~ は記号そのものを検索します"),
                IgnoreCase => ("大小文字を無視", "英字などの大文字と小文字を区別せずに検索・置換します"),
                VisibleCells => ("表示セルのみ", "非表示のシート・行・列と絞り込みで隠れた行を検索・置換から除きます"),
                WholeCell => ("完全一致", "セル全体が一致する場合だけ検索・置換します"),
                _ => ("数式を除外", "数式とその計算結果を検索・置換の対象から外します"),
            };
            return match part {
                0 => word_decoration_string(label),
                1 => u64::from_le_bytes([0, 17, 0, 13, 0, 0, 0, 0]),
                3 => word_decoration_string(hint),
                _ => 0,
            };
        }
        WordControls => {
            return match part {
                0 => word_decoration_string("区切り記号"),
                1 => u64::from_le_bytes([0, 17, 0, 13, 0, 0, 0, 0]),
                3 => word_decoration_string(
                    r"\t タブ、\n 段落内改行、\f 改ページ、\\ バックスラッシュ",
                ),
                _ => 0,
            };
        }
        FindNext => ("次を検索", &FIND),
        ReplaceSelection => ("選択を置換", &REPLACE),
        ReplaceAll => ("全置換", &REPLACE),
        ReplaceArea => ("範囲置換", &REPLACE),
        ReplaceSheet => ("シート置換", &REPLACE),
        ReplaceBook => ("ブック置換", &REPLACE),
    };
    match part {
        0 => word_decoration_string(label),
        1 => u64::from_le_bytes(compact_command_metrics(label, 40)),
        2 => icon_descriptor(icon),
        3 if matches!(item, FindNext) => word_decoration_string("次を検索（F3）／前を検索（Shift+F3）"),
        _ => 0,
    }
}

static FIND: [[u8; 5]; 2] = [[6, 11, 11, 7, 0], line(16, 16, 24, 24)];
static REPLACE: [[u8; 5]; 4] = [FIND[0], FIND[1], line(2, 23, 11, 23), line(2, 23, 5, 20)];

#[unsafe(no_mangle)]
pub extern "C" fn word_table_panel_rows(active: u32, count: u32, height: u32, headers: u32) -> u64 {
    if height > 0 {
        // Keep the rows stationary while clicking between cells on one page.
        let capacity = (height.saturating_sub(52) / 29).clamp(1, 128);
        let pinned = if headers < capacity { headers } else { 0 };
        let rows = capacity - pinned;
        let page = active.min(count.saturating_sub(1)).saturating_sub(pinned) / rows;
        let start = if page == 0 { 0 } else { pinned + page * rows };
        let end = if page == 0 { capacity } else { start.saturating_add(rows) };
        return u64::from(start) | (u64::from(end.min(count)) << 32);
    }
    let start = active.saturating_sub(1).min(count.saturating_sub(4));
    let end = start.saturating_add(4).min(count);
    u64::from(start) | (u64::from(end) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn word_table_panel_spec(part: u32) -> u64 {
    match part {
        0 => {
            let label = "表のセル";
            label.as_ptr() as u64 | ((label.len() as u64) << 32)
        }
        1 => u64::from_le_bytes([112, 28, 24, 13, 12, 1, 3, 0]),
        2 => u64::from_le_bytes([222, 237, 249, 248, 250, 252, 0, 0]),
        3 => u64::from_le_bytes([31, 42, 54, 179, 196, 207, 0, 0]),
        4 => u64::from_le_bytes([238, 243, 247, 0, 0, 0, 0, 0]),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn word_insert_states(editable: i32, paragraph: i32, selected: u32) -> u64 {
    use ui_abi::WordInsertControl::{
        self, AppendParagraph, InsertTable, PageBreak, TableColumns, TableRows,
    };
    let all = (1 << WordInsertControl::ALL.len()) - 1;
    let insert = AppendParagraph.bit()
        | PageBreak.bit()
        | TableRows.bit()
        | TableColumns.bit()
        | InsertTable.bit()
        | WordInsertControl::PasteTable.bit()
        | WordInsertControl::InlinePicture.bit() | WordInsertControl::EditInlinePicture.bit();
    let visible = if paragraph != 0 { all } else { insert };
    let enabled = if editable == 0 {
        0
    } else if paragraph == 0 {
        visible & !(InsertTable.bit() | WordInsertControl::PasteTable.bit() | WordInsertControl::InlinePicture.bit() | WordInsertControl::EditInlinePicture.bit())
    } else {
        visible
    };
    u64::from(visible)
        | (u64::from(enabled) << 16)
        | (u64::from(selected & visible & !insert) << 32)
}

#[unsafe(no_mangle)]
pub extern "C" fn word_insert_label(index: u32, hint: i32) -> u64 {
    use ui_abi::WordInsertControl::*;
    let Some(control) = ui_abi::WordInsertControl::ALL.get(index as usize) else {
        return 0;
    };
    if hint != 0 {
        return word_decoration_string(match control {
            TableRows => "行数",
            TableColumns => "列数",
            _ => "",
        });
    }
    word_decoration_string(match control {
        AppendParagraph => "末尾に段落",
        PageBreak => "改ページ",
        BreakBefore => "現在の段落の前で改ページ",
        KeepNext => "次の段落と分離しない",
        KeepLines => "段落内で改ページしない",
        WidowControl => "段落の先頭・末尾の1行を分離しない",
        SuppressLineNumbers => "行番号を抑制",
        TableRows => "行",
        TableColumns => "列",
        InsertTable => "表を挿入",
        PasteTable => "表貼付",
        InlinePicture => "行内画像",
        EditInlinePicture => "画像編集",
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn view_button(index: u32, part: u32) -> u64 {
    use ui_abi::ViewButton::*;
    let Some(item) = ui_abi::ViewButton::ALL.get(index as usize) else {
        return 0;
    };
    let label = match item {
        Preview => "印刷プレビュー",
        Edit => "編集画面",
        Collapse => "リボン最小化",
        SlideNotes => "発表者ノート",
        SlideCanvas => "スライド表示",
        Close => "文書を閉じる",
        Open => "ファイルを開く",
        FreezePanes => "行・列を固定",
        UnfreezePanes => "固定解除",
        FreezeTopRow => "先頭行を固定",
        FreezeFirstColumn => "先頭列を固定",
        PrintGuides => "印刷ガイド",
        AutoPageBreaks => "自動改ページ線",
    };
    match part {
        0 => word_decoration_string(label),
        1 => u64::from_le_bytes(compact_command_metrics(label, 40)),
        2 => match item {
            Preview => icon_descriptor(&PAGE_PREVIEW),
            Edit => icon_descriptor(&PAGE_TEXT),
            Collapse => header_icon(ui_abi::HeaderItem::Collapse as i32),
            SlideNotes => {
                static NOTES: [[u8; 5]; 4] = [
                    rectangle(2, 3, 22, 12),
                    line(2, 19, 24, 19),
                    line(2, 23, 17, 23),
                    line(9, 7, 17, 7),
                ];
                icon_descriptor(&NOTES)
            }
            SlideCanvas => {
                static DISPLAY: [[u8; 5]; 3] = [
                    rectangle(2, 4, 22, 15),
                    line(13, 19, 13, 23),
                    line(8, 23, 18, 23),
                ];
                icon_descriptor(&DISPLAY)
            }
            Close => header_icon(ui_abi::HeaderItem::Edit as i32),
            Open => header_icon(ui_abi::HeaderItem::Open as i32),
            FreezePanes => {
                static PANE: [[u8; 5]; 3] = [
                    rectangle(3, 4, 23, 22),
                    line(3, 10, 23, 10),
                    line(9, 4, 9, 22),
                ];
                icon_descriptor(&PANE)
            }
            UnfreezePanes => icon_descriptor(&RUBY_REMOVE_ICON),
            FreezeTopRow => {
                static ROW: [[u8; 5]; 2] = [rectangle(3, 4, 23, 22), line(3, 10, 23, 10)];
                icon_descriptor(&ROW)
            }
            FreezeFirstColumn => {
                static COLUMN: [[u8; 5]; 2] = [rectangle(3, 4, 23, 22), line(9, 4, 9, 22)];
                icon_descriptor(&COLUMN)
            }
            PrintGuides => icon_descriptor(&PAGE_TEXT),
            AutoPageBreaks => {
                static BREAK: [[u8; 5]; 5] = [
                    rectangle(3, 2, 23, 24),
                    line(5, 13, 8, 13),
                    line(10, 13, 13, 13),
                    line(15, 13, 18, 13),
                    line(20, 13, 22, 13),
                ];
                icon_descriptor(&BREAK)
            }
        },
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_view_groups(kind: u32, flags: u32) -> u64 {
    use ui_abi::ViewGroup::*;
    use ui_abi::view_flags::{CHART_SHEET, RUBY_EDITOR_OPEN};
    let sheets = kind == 0;
    let ruby = sheets && flags & CHART_SHEET == 0;
    let editor_open = ruby && flags & RUBY_EDITOR_OPEN != 0;
    let leading = editor_open.then_some(RubyEditor);
    let button = (ruby && !editor_open).then_some(RubyButton);
    let sheet_groups = [WorkbookHeadings, ColumnDirection, DisplayItems, Objects, Gridlines, SheetVisibility];
    leading
        .into_iter()
        .chain([Scale])
        .chain(button)
        .chain(ruby.then_some(SheetProtection))
        .chain((kind == 1).then_some(WordOutline))
        .chain([Workspace, DocumentFonts, Window])
        .chain(sheets.then_some(sheet_groups).into_iter().flatten())
        .enumerate()
        .fold(0, |packed, (index, group)| packed | ((group as u64 + 1) << (index * 4)))
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_view_commands(kind: u32, flags: u32, rows: u32, columns: u32) -> u64 {
    use ui_abi::ViewButton::*;
    use ui_abi::view_flags::*;
    let preview = flags & PREVIEW != 0;
    let first = if preview { Edit } else { Preview };
    let items: &[ui_abi::ViewButton] = if flags & WINDOW != 0 {
        &[Close, Open]
    } else if kind == 0 && !preview {
        &[
            first,
            PrintGuides,
            AutoPageBreaks,
            Collapse,
            FreezePanes,
            FreezeTopRow,
            FreezeFirstColumn,
            UnfreezePanes,
        ]
    } else if kind == 0 {
        &[first, PrintGuides, AutoPageBreaks, Collapse]
    } else if kind == 2 {
        &[first, Collapse, SlideCanvas, SlideNotes]
    } else {
        &[first, Collapse]
    };
    let frozen = (rows, columns);
    let editable = flags & CAN_CHANGE_PANES != 0;
    let mut plan = [0; 8];
    for (&item, entry) in items.iter().zip(&mut plan) {
        let (enabled, selected) = match item {
            FreezePanes => (
                editable && flags & SELECTION_AFTER_A1 != 0,
                !matches!(frozen, (0, 0) | (1, 0) | (0, 1)),
            ),
            FreezeTopRow => (editable, frozen == (1, 0)),
            FreezeFirstColumn => (editable, frozen == (0, 1)),
            UnfreezePanes => (editable && frozen != (0, 0), false),
            SlideNotes => (true, flags & NOTES_VISIBLE != 0),
            SlideCanvas => (true, flags & SLIDE_CANVAS_VISIBLE != 0),
            PrintGuides => (true, flags & PRINT_GUIDES_VISIBLE != 0),
            AutoPageBreaks => (
                flags & CAN_CHANGE_AUTO_PAGE_BREAKS != 0,
                flags & AUTO_PAGE_BREAKS_VISIBLE != 0,
            ),
            _ => (true, false),
        };
        *entry = (item as u8 + 1) | (u8::from(enabled) * ENABLED) | (u8::from(selected) * SELECTED);
    }
    u64::from_le_bytes(plan)
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_file_commands(document_kind: i32, group: i32) -> u64 {
    file_commands(document_kind, group)
        .iter()
        .enumerate()
        .fold(0, |plan, (index, command)| {
            plan | ((*command as u64) << (index * 8))
        })
}

#[unsafe(no_mangle)]
pub extern "C" fn file_path_submit(saving: i32) -> i32 {
    if saving != 0 {
        FileCommand::Save as i32
    } else {
        FileCommand::OpenPath as i32
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ribbon_file_activate(document_kind: i32, command: i32) -> i32 {
    for group in [
        FileGroup::Create,
        FileGroup::Storage,
        FileGroup::Output,
        FileGroup::SlideOutput,
        FileGroup::Path,
    ] {
        for item in file_commands(document_kind, group as i32) {
            if *item as i32 == command {
                return if *item == FileCommand::SlidePdf {
                    FileCommand::Pdf as i32
                } else {
                    command
                };
            }
        }
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn show_target(action: u32, position: u32, count: u32) -> u32 {
    use ui_abi::ShowAction::*;
    // One-based position. Zero exits the show.
    if count == 0 || position >= count || action == Exit as u32 {
        return 0;
    }
    match action {
        n if n == First as u32 => 1,
        n if n == Last as u32 => count,
        n if n == Back as u32 => position.max(1),
        n if n == Next as u32 && position + 1 == count => 0,
        n if n == Next as u32 => position + 2,
        n if n == Black as u32 => position + 1,
        _ => position + 1,
    }
}
