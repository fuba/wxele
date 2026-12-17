#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum HeaderItem {
    Open = 1,
    Save,
    Undo,
    Redo,
    Divider,
    Tabs,
    Documents,
    PreviousPage,
    PageCounter,
    NextPage,
    Edit,
    Slides,
    Expand,
    Collapse,
    PreviewActions,
    PreviewZoom,
    Preview,
}

// The low 60 bits hold up to twelve ordered five-bit header codes, zero-padded.
pub const HEADER_ITEM_BITS: usize = 5;
pub const HEADER_RASTER_SIDE: usize = 52;
pub const RIBBON_ICON_CAPACITY: usize = 128;
pub const UI_SCALE_PERCENTAGES: [u8; 4] = [85, 100, 115, 130];

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum ToolbarIcon {
    AlignLeft,
    AlignCenter,
    AlignRight,
    Bold,
    Italic,
    Underline,
    Strike,
    Merge,
    Open,
    Save,
    Undo,
    Redo,
    MoveLeft,
    MoveRight,
    Close,
    Expand,
    FileNew,
    Sheet,
    Print,
    Pdf,
    Preview,
    AlignJustify,
    AutoFit,
    AutoFitWidth,
    OuterBorders,
    BottomBorder,
    BetweenBorder,
    InsideBorder,
    Borders,
    NoBorders,
    SheetHeadings,
    TextFormat,
    Ruby,
    Zero,
    Copy,
    DoubleUnderline,
    TextShadow,
    TextOutline,
    TextSuperscript,
    TextSubscript,
    Fill,
    Erase,
    SortUp,
    SortDown,
    MoveUp,
    MoveDown,
    Find,
    Chart,
    Picture,
    Shape,
    FlipHorizontal,
    FlipVertical,
    Aggregate,
    Add,
    Remove,
    HideSheet,
    TopBorder,
    LeftBorder,
    RightBorder,
}

impl ToolbarIcon {
    pub const ALL: [Self; 59] = [
        Self::AlignLeft,
        Self::AlignCenter,
        Self::AlignRight,
        Self::Bold,
        Self::Italic,
        Self::Underline,
        Self::Strike,
        Self::Merge,
        Self::Open,
        Self::Save,
        Self::Undo,
        Self::Redo,
        Self::MoveLeft,
        Self::MoveRight,
        Self::Close,
        Self::Expand,
        Self::FileNew,
        Self::Sheet,
        Self::Print,
        Self::Pdf,
        Self::Preview,
        Self::AlignJustify,
        Self::AutoFit,
        Self::AutoFitWidth,
        Self::OuterBorders,
        Self::BottomBorder,
        Self::BetweenBorder,
        Self::InsideBorder,
        Self::Borders,
        Self::NoBorders,
        Self::SheetHeadings,
        Self::TextFormat,
        Self::Ruby,
        Self::Zero,
        Self::Copy,
        Self::DoubleUnderline,
        Self::TextShadow,
        Self::TextOutline,
        Self::TextSuperscript,
        Self::TextSubscript,
        Self::Fill,
        Self::Erase,
        Self::SortUp,
        Self::SortDown,
        Self::MoveUp,
        Self::MoveDown,
        Self::Find,
        Self::Chart,
        Self::Picture,
        Self::Shape,
        Self::FlipHorizontal,
        Self::FlipVertical,
        Self::Aggregate,
        Self::Add,
        Self::Remove,
        Self::HideSheet,
        Self::TopBorder,
        Self::LeftBorder,
        Self::RightBorder,
    ];
}
pub const PREVIEW_FIT_PAGE: u32 = 0;
pub const PREVIEW_FIT_WIDTH: u32 = 1;
pub const PREVIEW_PAGE_INPUT_CAPACITY: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum PreviewScroll {
    None,
    Vertical,
    Both,
    Horizontal,
}

impl PreviewScroll {
    pub fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(Self::None),
            1 => Some(Self::Vertical),
            2 => Some(Self::Both),
            3 => Some(Self::Horizontal),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
#[repr(u32)]
pub enum PreviewLabel {
    PageInput,
    PageHint,
    Location,
    EmptyCounter = 4,
    EmptyPreview,
    FitPage,
    FitWidth,
    OutputPages,
    OutputPagesHint,
    ClearOutputPagesHint,
    CompactPrevious,
    CompactNext,
    CompactEdit,
    CurrentOutputPage,
    CurrentOutputPageHint,
    BothPages,
    OddPages,
    EvenPages,
    TogglePageOrder,
    ExcludeCurrentPage,
    FromCurrentPage,
    ThroughCurrentPage,
}
impl PreviewLabel {
    pub const COUNT: usize = Self::ThroughCurrentPage as usize + 1;
}
pub const PREVIEW_CAN_OUTPUT: u32 = 1;
pub const PREVIEW_SHOW_PAGE_RANGE: u32 = 2;
pub const PREVIEW_CAN_CLEAR_PAGE_RANGE: u32 = 4;
pub const RUBY_EDIT_READING: u32 = 1;
pub const RUBY_EDIT_BASE: u32 = 2;
pub const RUBY_APPLY: u32 = 4;
pub const RUBY_PREVIOUS: u32 = 8;
pub const RUBY_NEXT: u32 = 16;

pub const NAMES_OPEN: u32 = 1;
pub const NAMES_EDITABLE: u32 = 2;
pub const NAMES_SELECTED: u32 = 4;
pub const NAMES_VALID: u32 = 8;
pub const NAMES_CONTEXT: u32 = 16;
#[derive(Clone, Copy)]
#[repr(u8)]
pub enum NameControl {
    Open,
    Choice,
    New,
    Name,
    Scope,
    Formula,
    Hidden,
    Selection,
    Apply,
    Remove,
    Close,
}
impl NameControl {
    pub const ALL: [Self; 11] = [
        Self::Open,
        Self::Choice,
        Self::New,
        Self::Name,
        Self::Scope,
        Self::Formula,
        Self::Hidden,
        Self::Selection,
        Self::Apply,
        Self::Remove,
        Self::Close,
    ];
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum WordRubyControl {
    Group,
    Focus,
    Reading,
    Base,
    Apply,
    Remove,
    AlignCenter,
    AlignStart,
    AlignEnd,
    AlignDistributeLetter,
    AlignDistributeSpace,
    AlignRightVertical,
    Previous,
    Next,
    AlignmentPicker,
    SizePicker,
    SizeDefault,
}

impl WordRubyControl {
    pub const ALL: [Self; 17] = [
        Self::Group,
        Self::Focus,
        Self::Reading,
        Self::Base,
        Self::Apply,
        Self::Remove,
        Self::AlignCenter,
        Self::AlignStart,
        Self::AlignEnd,
        Self::AlignDistributeLetter,
        Self::AlignDistributeSpace,
        Self::AlignRightVertical,
        Self::Previous,
        Self::Next,
        Self::AlignmentPicker,
        Self::SizePicker,
        Self::SizeDefault,
    ];
}
pub const SHEET_RUBY_EDITABLE: u32 = 1;
pub const SHEET_RUBY_TEXT_CELL: u32 = 2;
pub const SHEET_RUBY_HAS_READING: u32 = 4;
pub const SHEET_RUBY_HAS_RANGE_READINGS: u32 = 8;
pub const SHEET_RUBY_HAS_DRAFT: u32 = 16;
pub const SHEET_RUBY_FORMATTING: u32 = 32;
pub const SHEET_RUBY_MULTIPLE_READINGS: u32 = 64;
pub const SHEET_RUBY_CAN_MOVE_PREVIOUS: u32 = 128;
pub const SHEET_RUBY_CAN_MOVE_NEXT: u32 = 256;
pub const SHEET_RUBY_NAVIGATION: u32 = 512;
pub const SHEET_RUBY_HOME: u32 = 1024;
pub const SHEET_RUBY_CHART_SHEET: u32 = 2048;
pub const SHEET_RUBY_MIXED_VISIBILITY: u32 = 4096;
pub const RUBY_POSITION_BATCH: usize = 256;

pub const TRENDLINE_TYPES: [&str; 6] = ["線形", "指数", "対数", "累乗", "多項式", "移動平均"];
pub const TRENDLINE_EDITABLE: u32 = 1;
pub const TRENDLINE_SELECTED: u32 = 2;
pub const TRENDLINE_CUSTOM_DASH: u32 = 4;
pub const TRENDLINE_HAS_LABEL: u32 = 8;

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum TrendlineControl {
    Group,
    Apply,
    Remove,
    Name,
    Order,
    Period,
    Forward,
    Backward,
    Intercept,
    Color,
    Width,
    CustomDash,
    Curve,
    Kind,
    Dash,
    Equation,
    RSquared,
    LabelLayout,
    LabelNumberFormat,
}

impl TrendlineControl {
    pub const ALL: [Self; 19] = [
        Self::Group,
        Self::Apply,
        Self::Remove,
        Self::Name,
        Self::Order,
        Self::Period,
        Self::Forward,
        Self::Backward,
        Self::Intercept,
        Self::Color,
        Self::Width,
        Self::CustomDash,
        Self::Curve,
        Self::Kind,
        Self::Dash,
        Self::Equation,
        Self::RSquared,
        Self::LabelLayout,
        Self::LabelNumberFormat,
    ];

    pub fn bit(self) -> u32 {
        1 << self as u8
    }
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum SheetRubyControl {
    Show,
    Base,
    Occurrence,
    Reading,
    Apply,
    Remove,
    Alignment,
    TextKind,
    Size,
    Font,
    Color,
    ResetFormat,
    ChooseReading,
    PreviousCell,
    NextCell,
    Emphasis,
    SetDefault,
    HomeEdit,
    HomeShow,
    HomeMixed,
    HomeAutoFit,
}

impl SheetRubyControl {
    pub const ALL: [Self; 21] = [
        Self::Show,
        Self::Base,
        Self::Occurrence,
        Self::Reading,
        Self::Apply,
        Self::Remove,
        Self::Alignment,
        Self::TextKind,
        Self::Size,
        Self::Font,
        Self::Color,
        Self::ResetFormat,
        Self::ChooseReading,
        Self::PreviousCell,
        Self::NextCell,
        Self::Emphasis,
        Self::SetDefault,
        Self::HomeEdit,
        Self::HomeShow,
        Self::HomeMixed,
        Self::HomeAutoFit,
    ];
}
pub const HEADER_ITEM_CAPACITY: usize = 60 / HEADER_ITEM_BITS;
pub const PREVIOUS_ENABLED: u64 = 1 << 60;
pub const NEXT_ENABLED: u64 = 1 << 61;
pub const HEADER_WRITES_ENABLED: u64 = 1 << 62;
pub const GRID_AXIS_CAPACITY: usize = 64;
pub const SHEET_RUBY_PREVIEW_SPEC: u32 = u32::MAX;
pub const GRID_WHEEL_HORIZONTAL: i32 = 1;
pub const GRID_WHEEL_ZOOM: i32 = 2;
pub const GRID_WHEEL_ROW_SCROLLBAR: i32 = 3;
pub const GRID_WHEEL_COLUMN_SCROLLBAR: i32 = 4;
pub const SHEET_COMMAND_HEIGHT: u8 = 111;
pub const SINGLE_ROW_DRAW_HEIGHT: u8 = 55;
pub const RIBBON_DRAW_EXPANDED: i32 = 1;
pub const RIBBON_DRAW_SINGLE: i32 = 2;
pub const HOME_GROUP_HEIGHT: u32 = 102;
pub const RIBBON_COMMAND_HOME: u8 = 1 << 6;
pub const RIBBON_COMMAND_WHEEL: u8 = 1 << 7;
pub const RIBBON_COMMAND_DETAILS: u8 = 1 << 6;
pub const RIBBON_COMMAND_FIXED_HEIGHT: u8 = 1 << 7;
pub const RIBBON_RESET_HEADER: u32 = 1 << 0;
pub const RIBBON_PRIORITIZE_PRINT_TITLES: u32 = 1 << 1;
pub const RIBBON_SELECT_INITIAL_PHONETIC: u32 = 1 << 2;
pub const RIBBON_FOCUS_FIND: u32 = 1 << 3;
pub const CELL_UNDERLINES: [&str; 5] = [
    "none",
    "single",
    "double",
    "singleAccounting",
    "doubleAccounting",
];
pub const RIBBON_COMMAND_TEXT_SIZE: u8 = 15;
pub const RIBBON_TAB_PREVIOUS: u8 = 1;
pub const RIBBON_TAB_LIST: u8 = 2;
pub const RIBBON_TAB_NEXT: u8 = 3;
pub const RIBBON_REGION_HEADER: u8 = 1;
pub const RIBBON_REGION_COMMANDS: u8 = 2;
pub const RIBBON_REGION_DIVIDER: u8 = 3;
pub const RIBBON_HEADER_WRAP: u8 = 1;
pub const RIBBON_HEADER_SHEET_SCOPE: u8 = 2;
pub const RIBBON_HEADER_SPLIT_TABS: u8 = 4;
pub const RIBBON_HEADER_COMPACT_PREVIEW: u8 = 8;
pub const RIBBON_COMPACT_SHEET_HOME: u8 = 16;
pub const WORKSPACE_PRINT_WARNING: u32 = 1;
pub const WORKSPACE_PRINT_SETTINGS: u32 = 2;
pub const WORKSPACE_CELL_PALETTE: u32 = 4;
pub const STATUS_SHEET: u8 = 1;
pub const STATUS_NOTICE: u8 = 2;
pub const STATUS_PREVIEW: u8 = 3;
pub const STATUS_RUBY: u8 = 4;
pub const STATUS_WARNINGS: u8 = 5;
pub const STATUS_CHARACTERS: u8 = 6;
pub const WORKSPACE_REGION_RIBBON: usize = 1;
pub const WORKSPACE_REGION_PRINT_WARNING: usize = 2;
pub const WORKSPACE_REGION_PALETTE: usize = 3;
pub const WORKSPACE_REGION_CLOSE: usize = 4;
pub const CLOSE_SAVE: u8 = 1;
pub const CLOSE_DISCARD: u8 = 2;
pub const CLOSE_CANCEL: u8 = 3;
pub const CLOSE_DANGER: u8 = 0x80;
pub const WORKSPACE_REGION_CONTENT: usize = 5;
pub const WORKSPACE_REGION_WARNINGS: usize = 6;
pub const WORKSPACE_REGION_STATUS: usize = 7;
pub const SHEET_MENU_EDIT: u8 = 1;
pub const SHEET_MENU_LEFT: u8 = 2;
pub const SHEET_MENU_RIGHT: u8 = 4;
pub const SHEET_MENU_HIDE_REMOVE: u8 = 8;
pub const SHEET_MENU_REVEAL: u8 = 16;
pub const SHEET_MENU_NAME_ROW: u8 = 1;
pub const SHEET_MENU_MOVE_ROW: u8 = 2;
pub const SHEET_MENU_STRUCTURE_ROW: u8 = 3;
pub const SHEET_MENU_REVEAL_ROW: u8 = 4;
pub const SHEET_MENU_OPEN: u32 = 1;
pub const SHEET_MENU_FOCUS_NAME: u32 = 2;
pub const ACCESSORY_BROWSER: u32 = 1 << 0;
pub const ACCESSORY_PREVIEW: u32 = 1 << 1;
pub const ACCESSORY_CHART_SHEET: u32 = 1 << 2;
pub const ACCESSORY_READ_ONLY: u32 = 1 << 3;
pub const ACCESSORY_UNRESOLVED_TITLES: u32 = 1 << 4;
pub const ACCESSORY_PAGE_LAYOUT: u32 = 1 << 5;
pub const ACCESSORY_PALETTE_REQUESTED: u32 = 1 << 6;
pub const RIBBON_COMMAND_ICON_SIZE: u8 = 24;
pub const RIBBON_COMMAND_HEIGHT: u8 = 60;
pub const RIBBON_FIELD_TEXT_SIZE: u8 = 15;
pub const RIBBON_FIELD_PADDING: [u8; 2] = [6, 8];
pub const GRID_CONTEXT_KEEP: u32 = 1;
pub const GRID_CONTEXT_MENU_WIDTH: f32 = 176.;
pub const GRID_FILTER_MENU_WIDTH: f32 = 276.;
pub const GRID_HEADING_DRAG_UPDATE: u32 = 1;
pub const GRID_HEADING_DRAG_SCROLL: u32 = 2;
pub const GRID_HEADING_DRAG_TRACK: u32 = 4;
pub const GRID_BREAK_PIN_WHOLE: u32 = 1;
pub const GRID_BREAK_PIN_PARTIAL: u32 = 2;
pub const GRID_BREAK_MOVE_WHOLE: u32 = 3;
pub const GRID_BREAK_MOVE_PARTIAL: u32 = 4;
pub const GRID_PAGE_LABEL_HEIGHT: f32 = 18.;
pub const GRID_HANDLE_CLEAR_CLICK: u32 = 1;
pub const GRID_HANDLE_APPLY_DRAG: u32 = 2;
pub const GRID_HANDLE_DOUBLE_CLICK: u32 = 3;
pub const MIN_COLUMN_WIDTH: f32 = 4.;
pub const MAX_COLUMN_WIDTH: f32 = (255. * 7. + 5.) * 0.75;
pub const GRID_CELL_RELEASE_DRAG: u32 = 1;
pub const GRID_CELL_RELEASE_SELECT: u32 = 2;
pub const GRID_CELL_RELEASE_EDIT: u32 = 3;
pub const GRID_POINTER_DRAGGING: i32 = 1;
pub const GRID_POINTER_SHIFT: i32 = 1 << 1;
pub const GRID_POINTER_FORMULA: i32 = 1 << 2;
pub const GRID_POINTER_COMMAND: i32 = 1 << 3;
pub const GRID_CELL_DRAG_EXTEND: u32 = 1;
pub const GRID_COMMIT_APPLY: u32 = 1;
pub const GRID_COMMIT_ENTER: u32 = 2;
pub const GRID_COMMIT_TAB: u32 = 3;
pub const GRID_COMMIT_BACKTAB: u32 = 4;
pub const GRID_COMMIT_BACKENTER: u32 = 5;
pub const GRID_FILL_HANDLE_SIZE: f32 = 6.;
pub const GRID_INLINE_PADDING: [u16; 2] = [3, 4];
pub const FORMULA_RUBY_ADD: u8 = 1;
pub const FORMULA_RUBY_VISIBLE: u8 = 2;
pub const FORMULA_RUBY_HIDDEN: u8 = 3;
pub const FORMULA_RUBY_COLUMN: u8 = 4;
pub const FORMULA_LIST_CHOICE: u8 = 5;
pub const FORMULA_AGGREGATE: u8 = 6;
// IDs after FORMULA_AGGREGATE include the SUBTOTAL function offsets.
pub const FORMULA_RUBY_UPDATE: u8 = 20;
// The discriminant doubles as the Excel SUBTOTAL function number.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickAggregate {
    Average = 1,
    Count = 2,
    CountA = 3,
    Max = 4,
    Min = 5,
    Sum = 9,
}
pub const FUNCTION_BASE: u8 = 32;
pub const FUNCTION_GUIDES: &[(&str, &str)] = &[
    ("SUMIFS", "合計範囲,条件範囲1,条件1,…"),
    ("COUNTIFS", "条件範囲1,条件1,…"),
    ("AVERAGEIFS", "平均範囲,条件範囲1,条件1,…"),
    ("SUMIF", "条件範囲,条件,[合計範囲]"),
    ("COUNTIF", "条件範囲,条件"),
    ("AVERAGEIF", "条件範囲,条件,[平均範囲]"),
    ("IF", "条件,真の場合,[偽の場合]"),
    ("IFERROR", "値,エラー時の値"),
    ("VLOOKUP", "検索値,範囲,列番号,[近似一致]"),
    ("HLOOKUP", "検索値,範囲,行番号,[近似一致]"),
    ("INDEX", "範囲,行番号,[列番号]"),
    ("MATCH", "検索値,範囲,[照合の型]"),
    ("ROUND", "数値,桁数"),
    ("ROUNDUP", "数値,桁数"),
    ("ROUNDDOWN", "数値,桁数"),
    ("AGGREGATE", "集計方法,オプション,参照または配列,[順位など]"),
    ("SUBTOTAL", "集計方法,参照1,…"),
    ("TEXT", "値,表示形式"),
    ("DATE", "年,月,日"),
    ("SUM", "数値1,…"),
    ("AVERAGE", "数値1,…"),
    ("COUNT", "値1,…"),
    ("COUNTA", "値1,…"),
    ("MAX", "数値1,…"),
    ("MIN", "数値1,…"),
    ("XLOOKUP", "検索値,検索範囲,戻り範囲,[見つからない場合],[一致モード],[検索モード]"),
    ("XMATCH", "検索値,検索範囲,[一致モード],[検索モード]"),
    ("IFNA", "値,未検出時の値"),
    ("IFS", "条件1,結果1,…"),
    ("AND", "論理式1,…"),
    ("OR", "論理式1,…"),
    ("NOT", "論理式"),
    ("ISBLANK", "値"),
    ("ISERROR", "値"),
    ("ISNUMBER", "値"),
    ("ISTEXT", "値"),
    ("MAXIFS", "最大範囲,条件範囲1,条件1,…"),
    ("MINIFS", "最小範囲,条件範囲1,条件1,…"),
    ("SUMPRODUCT", "配列1,…"),
    ("COUNTBLANK", "範囲"),
    ("LARGE", "範囲,順位"),
    ("SMALL", "範囲,順位"),
    ("MEDIAN", "数値1,…"),
    ("RANK.EQ", "数値,範囲,[順序]"),
    ("ABS", "数値"),
    ("INT", "数値"),
    ("MOD", "数値,除数"),
    ("TRUNC", "数値,[桁数]"),
    ("PRODUCT", "数値1,…"),
    ("YEAR", "日付"),
    ("MONTH", "日付"),
    ("DAY", "日付"),
    ("DAYS", "終了日,開始日"),
    ("DATEVALUE", "日付文字列"),
    ("EDATE", "開始日,月数"),
    ("EOMONTH", "開始日,月数"),
    ("WEEKDAY", "日付,[種類]"),
    ("WEEKNUM", "日付,[種類]"),
    ("WORKDAY", "開始日,日数,[祭日]"),
    ("WORKDAY.INTL", "開始日,日数,[週末],[祭日]"),
    ("NETWORKDAYS", "開始日,終了日,[祭日]"),
    ("NETWORKDAYS.INTL", "開始日,終了日,[週末],[祭日]"),
    ("TIME", "時,分,秒"),
    ("HOUR", "時刻"),
    ("MINUTE", "時刻"),
    ("SECOND", "時刻"),
    ("TEXTJOIN", "区切り文字,空白を無視,文字列1,…"),
    ("CONCAT", "文字列1,…"),
    ("CONCATENATE", "文字列1,…"),
    ("LEFT", "文字列,[文字数]"),
    ("RIGHT", "文字列,[文字数]"),
    ("MID", "文字列,開始位置,文字数"),
    ("LEN", "文字列"),
    ("TRIM", "文字列"),
    ("CLEAN", "文字列"),
    ("FIND", "検索文字列,対象,[開始位置]"),
    ("SEARCH", "検索文字列,対象,[開始位置]"),
    ("SUBSTITUTE", "文字列,検索文字列,置換文字列,[置換対象]"),
    ("REPLACE", "文字列,開始位置,文字数,置換文字列"),
    ("VALUE", "文字列"),
    ("EXACT", "文字列1,文字列2"),
    ("UPPER", "文字列"),
    ("LOWER", "文字列"),
    ("ROWS", "範囲"),
    ("COLUMNS", "範囲"),
    ("ROW", "[参照]"),
    ("COLUMN", "[参照]"),
    ("OFFSET", "基準,行数,列数,[高さ],[幅]"),
    ("INDIRECT", "参照文字列,[参照形式]"),
    ("FILTER", "配列,条件,[空の場合]"),
    ("SORT", "配列,[並べ替え位置],[順序],[列方向]"),
    ("UNIQUE", "配列,[列方向],[重複なしのみ]"),
    ("SORTBY", "配列,基準配列1,[順序1],…"),
    ("SEQUENCE", "行数,[列数],[開始値],[増分]"),
    ("VSTACK", "配列1,…"),
    ("HSTACK", "配列1,…"),
    ("TAKE", "配列,行数,[列数]"),
    ("DROP", "配列,行数,[列数]"),
    ("CHOOSECOLS", "配列,列番号1,…"),
    ("CHOOSEROWS", "配列,行番号1,…"),
    ("TOCOL", "配列,[無視する値],[列ごとにスキャン]"),
    ("TOROW", "配列,[無視する値],[列ごとにスキャン]"),
    ("EXPAND", "配列,行数,[列数],[埋める値]"),
    ("WRAPROWS", "ベクトル,折り返す数,[埋める値]"),
    ("WRAPCOLS", "ベクトル,折り返す数,[埋める値]"),
    ("TEXTSPLIT", "文字列,列区切り文字,[行区切り文字],[空白を無視],[比較方法],[埋める値]"),
    ("TRANSPOSE", "配列"),
    ("TODAY", ""),
    ("NOW", ""),
    ("DATEDIF", "開始日,終了日,単位"),
    ("DAYS360", "開始日,終了日,[方式]"),
    ("YEARFRAC", "開始日,終了日,[基準]"),
    ("ISOWEEKNUM", "日付"),
    ("TIMEVALUE", "時刻文字列"),
    ("PHONETIC", "参照"),
    ("ASC", "文字列"),
    ("DBCS", "文字列"),
    ("PROPER", "文字列"),
    ("REPT", "文字列,繰り返し回数"),
    ("CHAR", "数値"),
    ("CODE", "文字列"),
    ("UNICHAR", "コードポイント"),
    ("UNICODE", "文字列"),
    ("NUMBERVALUE", "文字列,[小数点],[桁区切り]"),
    ("TEXTBEFORE", "文字列,区切り文字,[出現位置],[比較方法],[末尾も対象],[見つからない場合]"),
    ("TEXTAFTER", "文字列,区切り文字,[出現位置],[比較方法],[末尾も対象],[見つからない場合]"),
    ("PMT", "利率,期間,現在価値,[将来価値],[支払期日]"),
    ("IPMT", "利率,期,期間,現在価値,[将来価値],[支払期日]"),
    ("PPMT", "利率,期,期間,現在価値,[将来価値],[支払期日]"),
    ("PV", "利率,期間,定期支払額,[将来価値],[支払期日]"),
    ("FV", "利率,期間,定期支払額,[現在価値],[支払期日]"),
    ("NPER", "利率,定期支払額,現在価値,[将来価値],[支払期日]"),
    ("RATE", "期間,定期支払額,現在価値,[将来価値],[支払期日],[推定値]"),
    ("NPV", "割引率,値1,…"),
    ("XNPV", "割引率,値,日付"),
    ("IRR", "値,[推定値]"),
    ("XIRR", "値,日付,[推定値]"),
    ("MIRR", "値,資金調達率,再投資収益率"),
    ("CUMIPMT", "利率,期間,現在価値,開始期,終了期,支払期日"),
    ("CUMPRINC", "利率,期間,現在価値,開始期,終了期,支払期日"),
    ("SLN", "取得価額,残存価額,耐用年数"),
    ("SYD", "取得価額,残存価額,耐用年数,期"),
    ("DDB", "取得価額,残存価額,耐用年数,期,[率]"),
    ("MROUND", "数値,倍数"),
    ("QUOTIENT", "分子,分母"),
    ("CEILING", "数値,基準値"),
    ("CEILING.MATH", "数値,[基準値],[モード]"),
    ("CEILING.PRECISE", "数値,[基準値]"),
    ("FLOOR", "数値,基準値"),
    ("FLOOR.MATH", "数値,[基準値],[モード]"),
    ("FLOOR.PRECISE", "数値,[基準値]"),
    ("STDEV.S", "数値1,…"),
    ("STDEV.P", "数値1,…"),
    ("VAR.S", "数値1,…"),
    ("VAR.P", "数値1,…"),
    ("RANK.AVG", "数値,参照,[順序]"),
    ("PERCENTILE.INC", "配列,比率"),
    ("PERCENTILE.EXC", "配列,比率"),
    ("QUARTILE.INC", "配列,戻り値"),
    ("QUARTILE.EXC", "配列,戻り値"),
];
pub const GRID_CELL_DRAG_CLEAR_CLICK: u32 = 2;
pub const GRID_CONTEXT_COMMIT: u32 = 2;
pub const RIBBON_CHART_SHEET: i32 = 1 << 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WordDecoration {
    Group = 0,
    DoubleStrike,
    ClearDoubleStrike,
    Highlight,
    UnderlineColor,
    Position,
    PositionHint,
    HorizontalInVertical,
    ClearHorizontalInVertical,
    CharacterSpacing,
    CharacterSpacingHint,
    UnderlineStyle,
}

pub const WORD_DECORATION_ENABLED: u64 = 1 << 60;

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum ChartSourceControl {
    Group,
    Title,
    ApplyTitle,
    Range,
    GroupedRange,
    ScatterRange,
    BubbleRange,
    PieRange,
    DoughnutRange,
    ApplyRange,
    Reset,
    AxisLabels,
    PieGeometry,
    FirstSliceAngle,
    HoleSize,
    SeriesLabels,
    LabelValue,
    LabelCategory,
    LabelSeriesName,
    LabelXValue,
    LabelYValue,
    LabelBubbleSize,
    AxisTitle,
}

impl ChartSourceControl {
    pub const COUNT: usize = Self::AxisTitle as usize + 1;
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum ChartSourceKind {
    Other,
    Scatter,
    Bubble,
    Pie,
    Doughnut,
    Cartesian,
}

pub const CHART_SOURCE_EDIT: u32 = 1 << 8;
pub const CHART_SOURCE_GROUPED_SERIES: u32 = 1 << 9;
pub const CHART_SOURCE_AXIS_LABELS: u32 = 1 << 10;
pub const CHART_SOURCE_FIRST_SLICE_ANGLE: u32 = 1 << 11;
pub const CHART_SOURCE_HOLE_SIZE: u32 = 1 << 12;

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum ChartDisplayUnitControl {
    Group,
    Unit,
    XAxis,
    YAxis,
    Apply,
    ShowName,
    Name,
    ApplyName,
}

impl ChartDisplayUnitControl {
    pub const COUNT: usize = Self::ApplyName as usize + 1;
}

pub const CHART_UNIT_ROW: u32 = 1;
pub const CHART_UNIT_EDIT: u32 = 2;
pub const CHART_UNIT_TOGGLE: u32 = 4;
pub const CHART_UNIT_CHECKED: u32 = 8;
pub const CHART_UNIT_EDIT_NAME: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum CellAppearance {
    Heading = 1,
    Accent,
    Attention,
    Input,
    Good,
    Bad,
    Total,
    Note,
}

impl CellAppearance {
    pub const ALL: [Self; 8] = [
        Self::Heading,
        Self::Accent,
        Self::Attention,
        Self::Input,
        Self::Good,
        Self::Bad,
        Self::Total,
        Self::Note,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum HomeFormat {
    Bold = 1,
    Italic,
    Underline,
    Strike,
    Fill,
    TextColor,
    Superscript,
    Subscript,
    Baseline,
    AlignLeft,
    AlignCenter,
    AlignRight,
    AlignTop,
    AlignMiddle,
    AlignBottom,
    Wrap,
    Shrink,
    MergeCells,
    UnmergeCells,
    Borders,
}

impl HomeFormat {
    pub const ALL: [Self; 20] = [
        Self::Bold,
        Self::Italic,
        Self::Underline,
        Self::Strike,
        Self::Fill,
        Self::TextColor,
        Self::Superscript,
        Self::Subscript,
        Self::Baseline,
        Self::AlignLeft,
        Self::AlignCenter,
        Self::AlignRight,
        Self::AlignTop,
        Self::AlignMiddle,
        Self::AlignBottom,
        Self::Wrap,
        Self::Shrink,
        Self::MergeCells,
        Self::UnmergeCells,
        Self::Borders,
    ];
}

#[derive(Clone, Copy)]
#[repr(i32)]
pub enum HomeFormatGroup {
    Font,
    Horizontal,
    Vertical,
    TextFit,
    Script,
    SingleRowFont,
}

pub const HOME_READ_ONLY: u32 = 1;
pub const HOME_WORD_SELECTION: u32 = 1 << 1;
pub const HOME_CELL_RANGE: u32 = 1 << 2;
pub const SHEET_HOME_FORMAT_EDITABLE: u32 = 1;
pub const SHEET_HOME_FORMAT_MIXED: u32 = 1 << 1;
pub const SHEET_DIMENSION_EDIT: u32 = 1;
pub const SHEET_DIMENSION_APPLY_ROW: u32 = 1 << 1;
pub const SHEET_DIMENSION_APPLY_COLUMN: u32 = 1 << 2;

#[derive(Clone, Copy)]
#[repr(u32)]
pub enum CellLayoutPicker {
    Vertical,
    ReadingOrder,
    Rotation,
    Angle,
    Indent,
}
pub const HOME_BOLD: u32 = 1 << 3;
pub const HOME_ITALIC: u32 = 1 << 4;
pub const HOME_UNDERLINE: u32 = 1 << 5;
pub const HOME_STRIKE: u32 = 1 << 6;
pub const HOME_WRAP_ON: u32 = 1 << 7;
pub const HOME_WRAP_MIXED: u32 = 1 << 8;
pub const HOME_SHRINK_ON: u32 = 1 << 9;
pub const HOME_SHRINK_MIXED: u32 = 1 << 10;
pub const HOME_CAN_MERGE: u32 = 1 << 11;
pub const HOME_CAN_UNMERGE: u32 = 1 << 12;
pub const HOME_BOLD_MIXED: u32 = 1 << 13;
pub const HOME_ITALIC_MIXED: u32 = 1 << 14;
pub const HOME_UNDERLINE_MIXED: u32 = 1 << 15;
pub const HOME_STRIKE_MIXED: u32 = 1 << 16;
pub const HOME_CELL_SUPERSCRIPT: u32 = 1 << 17;
pub const HOME_CELL_SUBSCRIPT: u32 = 1 << 18;
pub const HOME_CELL_SCRIPT_MIXED: u32 = 1 << 19;

pub const HOME_ENABLED: u64 = 1;
pub const HOME_SELECTED: u64 = 2;
pub const HOME_MIXED: u64 = 4;
pub const HOME_STATE_BITS: usize = 3;

pub const KEY_F1: u32 = 0x11_0000;
pub const KEY_DELETE: u32 = 0x11_0001;
pub const KEY_ESCAPE: u32 = 0x11_0002;
pub const KEY_F2: u32 = 0x11_0003;
pub const KEY_BACKSPACE: u32 = 0x11_0010;
pub const KEY_TAB: u32 = 0x11_0004;
pub const KEY_ARROW_UP: u32 = 0x11_0005;
pub const KEY_ARROW_DOWN: u32 = 0x11_0006;
pub const KEY_ARROW_LEFT: u32 = 0x11_0007;
pub const KEY_ARROW_RIGHT: u32 = 0x11_0008;
pub const KEY_PAGE_UP: u32 = 0x11_0009;
pub const KEY_PAGE_DOWN: u32 = 0x11_000a;
pub const KEY_HOME: u32 = 0x11_000b;
pub const KEY_END: u32 = 0x11_000c;
pub const KEY_F3: u32 = 0x11_000f;
pub const KEY_F4: u32 = 0x11_000d;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum WordShortcut {
    Default,
    Bold,
    Italic,
    Underline,
    Left,
    Center,
    Right,
    Justify,
    PageBreak,
    SingleSpace,
    OneAndHalfSpace,
    DoubleSpace,
    SoftBreak,
}

pub const KEY_F5: u32 = 0x11_000e;
pub const MOD_CONTROL: u32 = 1;
pub const MOD_COMMAND: u32 = 1 << 1;
pub const MOD_SHIFT: u32 = 1 << 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Shortcut {
    None,
    ToggleRibbon,
    Save,
    SaveAs,
    Open,
    Undo,
    Redo,
    Preview,
    Find,
    ToggleFormulas,
    ClearCellContents,
    CancelCellDraft,
    CutCells,
    CopyCells,
    PasteCells,
    EditCell,
    CommitCellAcross,
    MoveCellSelection,
    FormatCells,
    PreviewPreviousPage,
    PreviewNextPage,
    PreviewFirstPage,
    PreviewLastPage,
    MoveSheet,
    CycleFormulaReference,
    FillDown,
    FillRight,
    SelectRegion,
    RefreshPivot,
    RefreshAllPivots,
    CellBold,
    CellItalic,
    CellUnderline,
    PasteValues,
    RepeatSearch,
    InsertToday,
    InsertCurrentTime,
    HideRows,
    ShowRows,
    HideColumns,
    ShowColumns,
    FormatGrouped,
    FormatTime,
    FormatDate,
    FormatYen,
    FormatPercent,
    FormatScientific,
    NextCorner,
    RevealCell,
    CollapseRange,
    NewDocumentTab,
    CloseDocumentTab,
    CycleDocumentTab,
    SelectSheetRows,
    SelectSheetColumns,
    InsertSheetDimension,
    DeleteSheetDimension,
    FirstPrecedent,
    FirstDependent,
    PreviousReference,
    NextReference,
    OutlineCells,
    ClearCellBorders,
}

#[derive(Clone, Copy)]
#[repr(i32)]
pub enum GridPointerEvent {
    Press = 1,
    Move,
    Release,
    Cancel,
    Other,
}

#[derive(Clone, Copy)]
#[repr(i32)]
pub enum GridTarget {
    None,
    Cell,
    Drawing,
    Outline,
    PreviewPage,
    PageBreak,
    ActivePageBreak,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum GridPointerAction {
    None,
    SelectCell,
    ExtendSelection,
    SelectDrawing,
    FinishSelection,
    ToggleOutline,
    SelectPreviewPage,
    BeginPageBreakDrag,
    UpdatePageBreakDrag,
    FinishPageBreakDrag,
    CancelPageBreakDrag,
    CapturePageBreakDrag,
    ShiftSelectCell,
    SelectFormulaCell,
    AppendFormulaCell,
    AddSelection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum GridContextCommand {
    Edit,
    Cut,
    Copy,
    Paste,
    Clear,
    Format,
    Phonetics,
    Insert,
    Delete,
    AutoFit,
    Hide,
    Show,
    ShowPhonetics,
    HidePhonetics,
    ClearFormatting,
    PivotDetails,
    Group,
    Ungroup,
    ToggleGroup,
    FilterColumn,
    InsertFormulas,
    PasteStyles,
    PasteValues,
    PasteTransposed,
    PasteFormulas,
    InsertCopiedRows,
    InsertCopiedColumns,
    PasteNonBlankValues,
    PasteTransposedValues,
    FreezeThrough,
    UnfreezeAxis,
    // Extended heading command appended by the host, outside the packed base menu.
    RepeatFrozenAxis,
    PasteWidths,
    PasteHeights,
    PasteLayout,
    PasteValueFormat,
    PasteFormulaFormat,
    CopyVisibleValues,
    PasteVisibleValues,
    SelectVisibleCells,
}

impl GridContextCommand {
    pub const CODE_BITS: u32 = 6;
    pub const ENABLED: u64 = 1 << (Self::CODE_BITS - 1);
    pub const INDEX_MASK: u64 = Self::ENABLED - 1;
    pub const ALL: [Self; 40] = [
        Self::Edit,
        Self::Cut,
        Self::Copy,
        Self::Paste,
        Self::Clear,
        Self::Format,
        Self::Phonetics,
        Self::Insert,
        Self::Delete,
        Self::AutoFit,
        Self::Hide,
        Self::Show,
        Self::ShowPhonetics,
        Self::HidePhonetics,
        Self::ClearFormatting,
        Self::PivotDetails,
        Self::Group,
        Self::Ungroup,
        Self::ToggleGroup,
        Self::FilterColumn,
        Self::InsertFormulas,
        Self::PasteStyles,
        Self::PasteValues,
        Self::PasteTransposed,
        Self::PasteFormulas,
        Self::InsertCopiedRows,
        Self::InsertCopiedColumns,
        Self::PasteNonBlankValues,
        Self::PasteTransposedValues,
        Self::FreezeThrough,
        Self::UnfreezeAxis,
        Self::RepeatFrozenAxis,
        Self::PasteWidths,
        Self::PasteHeights,
        Self::PasteLayout,
        Self::PasteValueFormat,
        Self::PasteFormulaFormat,
        Self::CopyVisibleValues,
        Self::PasteVisibleValues,
        Self::SelectVisibleCells,
    ];
}

pub const GRID_CONTEXT_ROW_HEADING: i32 = 1;
pub const GRID_CONTEXT_COLUMN_HEADING: i32 = 2;
pub const GRID_CONTEXT_HEADING_MASK_SHIFT: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WorkspacePane {
    Files = 1,
    PrintPreview,
    Spreadsheet,
    Word,
    Slides,
    SlideNotes,
    ReadOnlySlideNotes,
    SlideCanvas,
}

pub const WORKSPACE_FILES: i32 = 1;
pub const WORKSPACE_PREVIEW: i32 = 1 << 1;
pub const WORKSPACE_NOTES: i32 = 1 << 2;
pub const WORKSPACE_NOTES_EDITABLE: i32 = 1 << 3;
pub const WORKSPACE_SLIDE_CANVAS: i32 = 1 << 4;

#[cfg(not(target_arch = "wasm32"))]
impl WorkspacePane {
    pub fn from_code(code: u8) -> Self {
        [
            Self::Files,
            Self::PrintPreview,
            Self::Spreadsheet,
            Self::Word,
            Self::Slides,
            Self::SlideNotes,
            Self::ReadOnlySlideNotes,
            Self::SlideCanvas,
        ][usize::from(code) - 1]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SectionGroup {
    LineNumbers = 1,
    TabInterval,
    TabStops,
    SectionBreak,
    PageNumber,
    PageAlignment,
    Columns,
    SlideSize,
    SlidePaper,
    SlideMargins,
    SlidePrint,
    SlidePdf,
    SlideTarget,
    SlideHandout,
    Gutter,
}

#[cfg(not(target_arch = "wasm32"))]
impl SectionGroup {
    pub fn from_code(code: u64) -> Self {
        [
            Self::LineNumbers,
            Self::TabInterval,
            Self::TabStops,
            Self::SectionBreak,
            Self::PageNumber,
            Self::PageAlignment,
            Self::Columns,
            Self::SlideSize,
            Self::SlidePaper,
            Self::SlideMargins,
            Self::SlidePrint,
            Self::SlidePdf,
            Self::SlideTarget,
            Self::SlideHandout,
            Self::Gutter,
        ][code as usize - 1]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PrintGroup {
    // The print plan stores the number of entries in its high nibble,
    // allowing zero to represent a group in the lower nibbles.
    ChartSize = 0,
    PartialBreaks = 1,
    Setup,
    Scale,
    PaperSize,
    Margins,
    Range,
    FitPages,
    RowHeadings,
    ColumnHeadings,
    HeaderFooter,
    HeaderVariants,
    Placement,
    Items,
    FirstPage,
    Output,
}

pub const PRINT_GROUP_SEPARATOR: u64 = 1;
pub const PRINT_GROUP_HEADER_FORMAT: u64 = 1 << 1;
pub const PRINT_RIBBON_CHART: i32 = 1;
pub const PRINT_RIBBON_TITLES: i32 = 1 << 1;

pub const RIBBON_CONTROL_ENABLED: u8 = 0x80;
pub const CHART_PRINT_SIZE_SELECTED: u8 = 0x40;
pub const EMBEDDED_CHART_PRINT_SELECTED: u32 = 1;
pub const EMBEDDED_CHART_PRINT_CHART_SHEET: u32 = 1 << 1;
pub const EMBEDDED_CHART_PRINT_READ_ONLY: u32 = 1 << 2;
pub const EMBEDDED_CHART_PRINT_VISIBLE: u64 = 1;
pub const EMBEDDED_CHART_PRINT_EDITABLE: u64 = 1 << 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DimensionCommand {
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
}

impl DimensionCommand {
    pub const ALL: [Self; 16] = [
        Self::InsertRows,
        Self::DeleteRows,
        Self::FormulaRows,
        Self::FormulaColumns,
        Self::InsertColumns,
        Self::DeleteColumns,
        Self::GroupRows,
        Self::UngroupRows,
        Self::GroupColumns,
        Self::UngroupColumns,
        Self::ToggleRows,
        Self::ToggleColumns,
        Self::HideRows,
        Self::ShowRows,
        Self::HideColumns,
        Self::ShowColumns,
    ];
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum ClipboardButton {
    Paste,
    Copy,
    Cut,
    PasteStyles,
    PasteValues,
    PasteTransposed,
    PasteFormulas,
}

impl ClipboardButton {
    pub const ALL: [Self; 7] = [
        Self::Paste,
        Self::Copy,
        Self::Cut,
        Self::PasteStyles,
        Self::PasteValues,
        Self::PasteTransposed,
        Self::PasteFormulas,
    ];
}

pub const CLIPBOARD_READ_ONLY: u32 = 1;
pub const CLIPBOARD_CAN_CUT: u32 = 2;
pub const CLIPBOARD_SHEET: u32 = 4;
pub const CLIPBOARD_COPIED_CELLS: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ItemStructureButton {
    Add,
    Remove,
    MoveEarlier,
    MoveLater,
    Hide,
    Show,
    Duplicate,
}

impl ItemStructureButton {
    pub const ALL: [Self; 7] = [
        Self::Add,
        Self::Remove,
        Self::MoveEarlier,
        Self::MoveLater,
        Self::Hide,
        Self::Show,
        Self::Duplicate,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SlideHandoutButton {
    Frame,
    Hidden,
    Fit,
    Vertical,
    RightToLeft,
}

impl SlideHandoutButton {
    pub const ALL: [Self; 5] = [
        Self::Frame,
        Self::Hidden,
        Self::Fit,
        Self::Vertical,
        Self::RightToLeft,
    ];
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum DataControl {
    Ascending,
    Descending,
    KeyColumn,
    Header,
    FilterQuery,
    FilterInactive,
    FilterActive,
    ApplyFilter,
    ClearFilter,
    SummaryRange,
    SummaryDetails,
    Summarize,
    CreatePivot,
    PivotRows,
    PivotValues,
    PivotColumns,
    PivotAggregate,
    PivotDisplay,
    PivotFilterColumns,
    PivotFilterValue,
    PivotFilterCells,
    PivotItemsPerColumn,
    PivotItemsPerRow,
    PivotAcross,
    SheetName,
    RenameSheet,
    MoveSheetLeft,
    MoveSheetRight,
    PivotRefresh,
    PivotSource,
    PivotDetails,
    PivotSchedule,
    PivotUnschedule,
    CacheCompare,
    CacheRefresh,
    CacheSchedule,
    CacheUnschedule,
    PivotName,
    ApplyPivotName,
    PivotErrorCaption,
    PivotMissingCaption,
    ApplyPivotCaption,
    ResetPivotCaption,
    PivotTableChoice,
    PivotValueField,
    PivotValueAggregate,
    PivotValueDisplay,
    ResizeTable,
    PivotPageItems,
    PivotPageApply,
    PivotSourceRange,
    ApplyPivotSourceRange,
    ResetPivotSourceRange,
    PivotPrintTitles,
    PreviewPivot,
    PivotItemPageBreak,
    PivotPrintItems,
    PivotStyle,
    PivotStyleRowHeaders,
    PivotStyleColumnHeaders,
    PivotStyleRowStripes,
    PivotStyleColumnStripes,
    PivotValueFormatHeading,
    PivotValueFormatPreset,
    PivotValueFormatCode,
    SortReading,
    LinkedSummary,
    RefreshLinkedSummary,
}

impl DataControl {
    pub const ALL: [Self; 68] = [
        Self::Ascending,
        Self::Descending,
        Self::KeyColumn,
        Self::Header,
        Self::FilterQuery,
        Self::FilterInactive,
        Self::FilterActive,
        Self::ApplyFilter,
        Self::ClearFilter,
        Self::SummaryRange,
        Self::SummaryDetails,
        Self::Summarize,
        Self::CreatePivot,
        Self::PivotRows,
        Self::PivotValues,
        Self::PivotColumns,
        Self::PivotAggregate,
        Self::PivotDisplay,
        Self::PivotFilterColumns,
        Self::PivotFilterValue,
        Self::PivotFilterCells,
        Self::PivotItemsPerColumn,
        Self::PivotItemsPerRow,
        Self::PivotAcross,
        Self::SheetName,
        Self::RenameSheet,
        Self::MoveSheetLeft,
        Self::MoveSheetRight,
        Self::PivotRefresh,
        Self::PivotSource,
        Self::PivotDetails,
        Self::PivotSchedule,
        Self::PivotUnschedule,
        Self::CacheCompare,
        Self::CacheRefresh,
        Self::CacheSchedule,
        Self::CacheUnschedule,
        Self::PivotName,
        Self::ApplyPivotName,
        Self::PivotErrorCaption,
        Self::PivotMissingCaption,
        Self::ApplyPivotCaption,
        Self::ResetPivotCaption,
        Self::PivotTableChoice,
        Self::PivotValueField,
        Self::PivotValueAggregate,
        Self::PivotValueDisplay,
        Self::ResizeTable,
        Self::PivotPageItems,
        Self::PivotPageApply,
        Self::PivotSourceRange,
        Self::ApplyPivotSourceRange,
        Self::ResetPivotSourceRange,
        Self::PivotPrintTitles,
        Self::PreviewPivot,
        Self::PivotItemPageBreak,
        Self::PivotPrintItems,
        Self::PivotStyle,
        Self::PivotStyleRowHeaders,
        Self::PivotStyleColumnHeaders,
        Self::PivotStyleRowStripes,
        Self::PivotStyleColumnStripes,
        Self::PivotValueFormatHeading,
        Self::PivotValueFormatPreset,
        Self::PivotValueFormatCode,
        Self::SortReading,
        Self::LinkedSummary,
        Self::RefreshLinkedSummary,
    ];
}

#[derive(Clone, Copy)]
#[repr(i32)]
pub enum DataSection {
    SortAndFilter,
    Summary,
    PivotFields,
    PivotFilters,
    Sheet,
    SelectedPivot,
    PivotCaches,
    PivotIdentity,
    PivotErrorCaption,
    PivotMissingCaption,
    PivotValues,
    Table,
    PivotStyleOptions,
    PivotPrint,
}

pub const DATA_SHEET_CAN_MOVE_LEFT: u8 = 1;
pub const DATA_SHEET_CAN_MOVE_RIGHT: u8 = 2;
pub const DATA_PIVOT_CAN_REFRESH: u8 = 1;
pub const DATA_PIVOT_HAS_SOURCE: u8 = 2;
pub const DATA_PIVOT_DETAIL_CELL: u8 = 4;
pub const DATA_PIVOT_SCHEDULED: u8 = 8;
pub const DATA_PIVOT_EDIT_SOURCE: u8 = 16;
pub const DATA_PIVOT_SOURCE_DRAFT: u8 = 32;
pub const DATA_CACHE_CAN_SCHEDULE: u8 = 1;
pub const DATA_CACHE_CAN_UNSCHEDULE: u8 = 2;
pub const DATA_TABLE_HAS_PACKAGE: u8 = 1;
pub const DATA_TABLE_HAS_ROWS: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DataGroup {
    PivotPrint,
    Names,
    Table,
    SelectedPivot,
    PivotName,
    PivotError,
    PivotMissing,
    PivotValues,
    PivotCaches,
    Sort,
    Filter,
    Cleanup,
    Summary,
    Sheet,
    Validation,
}

impl DataGroup {
    pub const ALL: [Self; 15] = [
        Self::PivotPrint,
        Self::Names,
        Self::Table,
        Self::SelectedPivot,
        Self::PivotName,
        Self::PivotError,
        Self::PivotMissing,
        Self::PivotValues,
        Self::PivotCaches,
        Self::Sort,
        Self::Filter,
        Self::Cleanup,
        Self::Summary,
        Self::Sheet,
        Self::Validation,
    ];
}

pub const COLUMN_DELIMITERS: [(&str, char); 7] = [
    ("カンマ", ','), ("タブ", '\t'), ("空白", ' '), ("全角空白", '　'),
    ("セミコロン", ';'), ("縦棒", '|'), ("読点", '、'),
];
pub const DATA_GROUP_SEPARATOR: u8 = 0x80;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum DataPage {
    #[default]
    Edit = 1,
    Summary,
    Sheet,
    Pivot,
    Validation,
}

pub const DATA_PAGE_SHIFT: u32 = 24;
pub const DATA_PAGE_NARROW: u32 = 1 << 23;

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum SearchControl {
    Query,
    FindNext,
    Replacement,
    ReplaceSelection,
    ReplaceAll,
    WordControls,
    ReplaceArea,
    ReplaceSheet,
    ReplaceBook,
    WholeCell,
    SkipFormulas,
    BookSearch,
    WordWidth,
    SheetWidth,
    SlideWidth,
    VisibleCells,
    IgnoreCase,
    Wildcards,
}

impl SearchControl {
    pub const ALL: [Self; 18] = [
        Self::Query,
        Self::FindNext,
        Self::Replacement,
        Self::ReplaceSelection,
        Self::ReplaceAll,
        Self::WordControls,
        Self::ReplaceArea,
        Self::ReplaceSheet,
        Self::ReplaceBook,
        Self::WholeCell,
        Self::SkipFormulas,
        Self::BookSearch,
        Self::WordWidth,
        Self::SheetWidth,
        Self::SlideWidth,
        Self::VisibleCells,
        Self::IgnoreCase,
        Self::Wildcards,
    ];
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum WordInsertControl {
    AppendParagraph,
    PageBreak,
    BreakBefore,
    KeepNext,
    KeepLines,
    WidowControl,
    SuppressLineNumbers,
    TableRows,
    TableColumns,
    InsertTable,
    InlinePicture,
    EditInlinePicture,
    PasteTable,
}

impl WordInsertControl {
    pub const ALL: [Self; 13] = [
        Self::AppendParagraph,
        Self::PageBreak,
        Self::BreakBefore,
        Self::KeepNext,
        Self::KeepLines,
        Self::WidowControl,
        Self::SuppressLineNumbers,
        Self::TableRows,
        Self::TableColumns,
        Self::InsertTable,
        Self::InlinePicture,
        Self::EditInlinePicture,
        Self::PasteTable,
    ];

    pub const fn bit(self) -> u32 {
        1 << self as u32
    }
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum ViewButton {
    Preview,
    Edit,
    Collapse,
    SlideNotes,
    Close,
    Open,
    FreezePanes,
    UnfreezePanes,
    FreezeTopRow,
    FreezeFirstColumn,
    PrintGuides,
    AutoPageBreaks,
    SlideCanvas,
}

impl ViewButton {
    pub const ALL: [Self; 13] = [
        Self::Preview,
        Self::Edit,
        Self::Collapse,
        Self::SlideNotes,
        Self::Close,
        Self::Open,
        Self::FreezePanes,
        Self::UnfreezePanes,
        Self::FreezeTopRow,
        Self::FreezeFirstColumn,
        Self::PrintGuides,
        Self::AutoPageBreaks,
        Self::SlideCanvas,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ViewGroup {
    Scale,
    RubyButton,
    RubyEditor,
    Workspace,
    DocumentFonts,
    Window,
    WorkbookHeadings,
    ColumnDirection,
    DisplayItems,
    Objects,
    Gridlines,
    SheetVisibility,
    WordOutline,
    SheetProtection,
}

impl ViewGroup {
    pub const ALL: [Self; 14] = [
        Self::Scale,
        Self::RubyButton,
        Self::RubyEditor,
        Self::Workspace,
        Self::DocumentFonts,
        Self::Window,
        Self::WorkbookHeadings,
        Self::ColumnDirection,
        Self::DisplayItems,
        Self::Objects,
        Self::Gridlines,
        Self::SheetVisibility,
        Self::WordOutline,
        Self::SheetProtection,
    ];
}

pub mod view_flags {
    pub const PREVIEW: u32 = 1;
    pub const WINDOW: u32 = 2;
    pub const NOTES_VISIBLE: u32 = 4;
    pub const CAN_CHANGE_PANES: u32 = 8;
    pub const SELECTION_AFTER_A1: u32 = 16;
    pub const PRINT_GUIDES_VISIBLE: u32 = 32;
    pub const AUTO_PAGE_BREAKS_VISIBLE: u32 = 64;
    pub const CAN_CHANGE_AUTO_PAGE_BREAKS: u32 = 128;
    pub const SLIDE_CANVAS_VISIBLE: u32 = 256;
    pub const CHART_SHEET: u32 = 512;
    pub const RUBY_EDITOR_OPEN: u32 = 1024;
    pub const COMMAND_MASK: u8 = 15;
    pub const ENABLED: u8 = 16;
    pub const SELECTED: u8 = 32;
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum PrintButton {
    Scale,
    ActualSize,
    PaperDimensions,
    Preview,
    Print,
    Pdf,
    HeaderFormat,
    ChartFillPage,
    ChartProportional,
    ChartActualSize,
    ApplySettings,
    SelectionRange,
    AddSelectionRange,
    ExcludeSelectionRange,
    ApplyFitPages,
    ApplyBreaks,
    DefaultSlideShow,
    ClearSelectionRange,
    BreakBeforeRow,
    BreakBeforeColumn,
    PartialBreakBeforeRow,
    PartialBreakBeforeColumn,
    ResetBreaks,
    ApplyRepeatTitles,
    RepeatSelectedRows,
    RepeatSelectedColumns,
    ClearUnsupportedTitles,
    FitOneWide,
    FitOnePage,
    LastDataRow,
    LastDataColumn,
    ExpandPrintArea,
}

impl PrintButton {
    pub const BREAK_SELECTIONS: [Self; 4] = [
        Self::BreakBeforeRow,
        Self::BreakBeforeColumn,
        Self::PartialBreakBeforeRow,
        Self::PartialBreakBeforeColumn,
    ];
    pub const HAS_BREAKS_FLAG: u32 = 1 << (2 * Self::BREAK_SELECTIONS.len());
    pub const UNSUPPORTED_TITLES_FLAG: u32 = Self::HAS_BREAKS_FLAG << 1;
    pub const ALL: [Self; 32] = [
        Self::Scale,
        Self::ActualSize,
        Self::PaperDimensions,
        Self::Preview,
        Self::Print,
        Self::Pdf,
        Self::HeaderFormat,
        Self::ChartFillPage,
        Self::ChartProportional,
        Self::ChartActualSize,
        Self::ApplySettings,
        Self::SelectionRange,
        Self::AddSelectionRange,
        Self::ExcludeSelectionRange,
        Self::ApplyFitPages,
        Self::ApplyBreaks,
        Self::DefaultSlideShow,
        Self::ClearSelectionRange,
        Self::BreakBeforeRow,
        Self::BreakBeforeColumn,
        Self::PartialBreakBeforeRow,
        Self::PartialBreakBeforeColumn,
        Self::ResetBreaks,
        Self::ApplyRepeatTitles,
        Self::RepeatSelectedRows,
        Self::RepeatSelectedColumns,
        Self::ClearUnsupportedTitles,
        Self::FitOneWide,
        Self::FitOnePage,
        Self::LastDataRow,
        Self::LastDataColumn,
        Self::ExpandPrintArea,
    ];
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum PrintField {
    Range,
    LegacyRange,
    FitWide,
    FitTall,
    RepeatRows,
    RepeatColumns,
    RowBreaks,
    ColumnBreaks,
    Scale,
    PaperWidth,
    PaperHeight,
    MarginLeft,
    MarginRight,
    MarginTop,
    MarginBottom,
    MarginHeader,
    MarginFooter,
    Copies,
    FirstPage,
    HorizontalDpi,
    VerticalDpi,
    Header,
    Footer,
    HeaderFont,
    HeaderSize,
    HeaderColor,
    OutputPages,
    SlideRange,
    SlideScope,
    SlideShow,
    PartialBreaks,
    PaperSource,
    Duplex,
    HeaderVariant,
    OutputLocale,
    SheetScope,
    SheetScopeCompact,
    SheetMenu,
    SheetMenuCompact,
}

#[derive(Clone, Copy)]
#[repr(u32)]
pub enum FilePrintLabel {
    Resolution,
    AutomaticResolution,
    Feed,
    CustomTray,
}

#[derive(Clone, Copy)]
#[repr(u32)]
pub enum PrintItem {
    Errors,
    Notes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum PrintItemChoice {
    ErrorDisplayed = 1,
    ErrorBlank,
    ErrorDash,
    ErrorNotAvailable,
    NoteNone,
    NoteAsDisplayed,
    NoteAtEnd,
}

#[cfg(not(target_arch = "wasm32"))]
impl PrintItemChoice {
    pub fn from_code(code: u64) -> Self {
        [
            Self::ErrorDisplayed,
            Self::ErrorBlank,
            Self::ErrorDash,
            Self::ErrorNotAvailable,
            Self::NoteNone,
            Self::NoteAsDisplayed,
            Self::NoteAtEnd,
        ][(code - 1) as usize]
    }
}

impl PrintField {
    pub const ALL: [Self; 39] = [
        Self::Range,
        Self::LegacyRange,
        Self::FitWide,
        Self::FitTall,
        Self::RepeatRows,
        Self::RepeatColumns,
        Self::RowBreaks,
        Self::ColumnBreaks,
        Self::Scale,
        Self::PaperWidth,
        Self::PaperHeight,
        Self::MarginLeft,
        Self::MarginRight,
        Self::MarginTop,
        Self::MarginBottom,
        Self::MarginHeader,
        Self::MarginFooter,
        Self::Copies,
        Self::FirstPage,
        Self::HorizontalDpi,
        Self::VerticalDpi,
        Self::Header,
        Self::Footer,
        Self::HeaderFont,
        Self::HeaderSize,
        Self::HeaderColor,
        Self::OutputPages,
        Self::SlideRange,
        Self::SlideScope,
        Self::SlideShow,
        Self::PartialBreaks,
        Self::PaperSource,
        Self::Duplex,
        Self::HeaderVariant,
        Self::OutputLocale,
        Self::SheetScope,
        Self::SheetScopeCompact,
        Self::SheetMenu,
        Self::SheetMenuCompact,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PrintTarget {
    CurrentSheet,
    Workbook,
    ChosenSheets,
    Selection,
    SelectedChart,
}

impl PrintTarget {
    pub const ALL: [Self; 5] = [
        Self::CurrentSheet,
        Self::Workbook,
        Self::ChosenSheets,
        Self::Selection,
        Self::SelectedChart,
    ];
}

pub const PRINT_TARGET_SHEET_MENU: u32 = 1 << 8;
pub const PRINT_TARGET_IGNORE_AREA: u32 = 1 << 9;
pub const PRINT_TARGET_CURRENT_SHIFT: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SlidePrintTarget {
    All,
    Current,
    Range,
    SavedShow,
}

impl SlidePrintTarget {
    pub const ALL: [Self; 4] = [Self::All, Self::Current, Self::Range, Self::SavedShow];
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum PrintToggle {
    Landscape,
    Monochrome,
    Draft,
    Fit,
    DifferentFirst,
    DifferentOddEven,
    CenterHorizontal,
    CenterVertical,
    OverThenDown,
    Headings,
    Grid,
    IgnoreArea,
    IncludeHiddenSlides,
    SheetScreenGrid,
    SheetPrintGrid,
    FixedTopMargin,
    FixedBottomMargin,
    MarginGuides,
}

impl PrintToggle {
    pub const ALL: [Self; 18] = [
        Self::Landscape,
        Self::Monochrome,
        Self::Draft,
        Self::Fit,
        Self::DifferentFirst,
        Self::DifferentOddEven,
        Self::CenterHorizontal,
        Self::CenterVertical,
        Self::OverThenDown,
        Self::Headings,
        Self::Grid,
        Self::IgnoreArea,
        Self::IncludeHiddenSlides,
        Self::SheetScreenGrid,
        Self::SheetPrintGrid,
        Self::FixedTopMargin,
        Self::FixedBottomMargin,
        Self::MarginGuides,
    ];
}

#[cfg(not(target_arch = "wasm32"))]
impl PrintGroup {
    pub fn from_code(code: u64) -> Self {
        [
            Self::ChartSize,
            Self::PartialBreaks,
            Self::Setup,
            Self::Scale,
            Self::PaperSize,
            Self::Margins,
            Self::Range,
            Self::FitPages,
            Self::RowHeadings,
            Self::ColumnHeadings,
            Self::HeaderFooter,
            Self::HeaderVariants,
            Self::Placement,
            Self::Items,
            Self::FirstPage,
            Self::Output,
        ][code as usize]
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl HeaderItem {
    pub fn from_code(code: u64) -> Self {
        [
            Self::Open,
            Self::Save,
            Self::Undo,
            Self::Redo,
            Self::Divider,
            Self::Tabs,
            Self::Documents,
            Self::PreviousPage,
            Self::PageCounter,
            Self::NextPage,
            Self::Edit,
            Self::Slides,
            Self::Expand,
            Self::Collapse,
            Self::PreviewActions,
            Self::PreviewZoom,
            Self::Preview,
        ][code as usize - 1]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FileGroup {
    Create = 1,
    Separator,
    Storage,
    SheetTarget,
    DocumentTarget,
    SlideTarget,
    Pages,
    Output,
    SlideOutput,
    Path,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FileCommand {
    NewBook = 1,
    NewDocument,
    NewSlides,
    Open,
    Browse,
    Save,
    SaveAs,
    Preview,
    Pdf,
    SlidePdf,
    HandoutPdf,
    Print,
    Close,
    OpenPath,
    NewEstimate,
    NewInvitation,
    NewInvoice,
    NewReport,
    NewMonthlySales,
}

#[cfg(not(target_arch = "wasm32"))]
impl FileCommand {
    pub fn from_code(code: u64) -> Self {
        [
            Self::NewBook,
            Self::NewDocument,
            Self::NewSlides,
            Self::Open,
            Self::Browse,
            Self::Save,
            Self::SaveAs,
            Self::Preview,
            Self::Pdf,
            Self::SlidePdf,
            Self::HandoutPdf,
            Self::Print,
            Self::Close,
            Self::OpenPath,
            Self::NewEstimate,
            Self::NewInvitation,
            Self::NewInvoice,
            Self::NewReport,
            Self::NewMonthlySales,
        ][code as usize - 1]
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl FileGroup {
    pub fn from_code(code: u64) -> Self {
        [
            Self::Create,
            Self::Separator,
            Self::Storage,
            Self::SheetTarget,
            Self::DocumentTarget,
            Self::SlideTarget,
            Self::Pages,
            Self::Output,
            Self::SlideOutput,
            Self::Path,
        ][code as usize - 1]
    }
}
pub const HEADER_COLLAPSED: i32 = 1 << 0;
pub const HEADER_MULTIPLE_DOCUMENTS: i32 = 1 << 1;
pub const HEADER_READ_ONLY: i32 = 1 << 2;
pub const GRID_OUTLINE_BUTTON_SIZE: f32 = 12.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum ShowAction {
    First,
    Last,
    Back,
    Next,
    Black,
    Exit,
}
