//! Dimensions are in points before applying the page orientation.
const fn mm(width: f32, height: f32) -> [f32; 2] {
    [width * 72. / 25.4, height * 72. / 25.4]
}

pub const PAPERS: &[(&str, u32, [f32; 2])] = &[
    ("A4", 9, [595.28, 841.89]),
    ("A3", 8, [841.89, 1190.55]),
    ("A5", 11, [148. * 72. / 25.4, 210. * 72. / 25.4]),
    ("A2", 66, [420. * 72. / 25.4, 594. * 72. / 25.4]),
    ("Letter", 1, [612., 792.]),
    ("Legal", 5, [612., 1008.]),
    ("Tabloid", 3, [792., 1224.]),
    ("Ledger", 4, [1224., 792.]),
    ("Executive", 7, [522., 756.]),
    ("Statement", 6, [396., 612.]),
    ("A6", 70, mm(105., 148.)),
    ("B4 (ISO)", 42, mm(250., 353.)),
    ("B4 (JIS)", 12, mm(257., 364.)),
    ("B5 (JIS)", 13, mm(182., 257.)),
    ("B6 (JIS)", 88, mm(128., 182.)),
    ("Folio", 14, [612., 936.]),
    ("はがき", 43, mm(100., 148.)),
    ("往復はがき", 69, mm(200., 148.)),
    ("はがき (回転)", 81, mm(148., 100.)),
    ("往復はがき (回転)", 82, mm(148., 200.)),
    ("封筒 DL", 27, mm(110., 220.)),
    ("封筒 C5", 28, mm(162., 229.)),
    ("封筒 C3", 29, mm(324., 458.)),
    ("封筒 C4", 30, mm(229., 324.)),
    ("封筒 C6", 31, mm(114., 162.)),
    ("封筒 C65", 32, mm(114., 229.)),
    ("封筒 #9", 19, [279., 639.]),
    ("封筒 #10", 20, [297., 684.]),
    // Additional standard media, in paper ID order.
    ("Letter Small", 2, [612., 792.]),
    ("A4 Small", 10, mm(210., 297.)),
    ("Quarto", 15, mm(215., 275.)),
    ("10 × 14 in", 16, [720., 1008.]),
    ("11 × 17 in", 17, [792., 1224.]),
    ("Note", 18, [612., 792.]),
    ("封筒 #11", 21, [324., 747.]),
    ("封筒 #12", 22, [342., 792.]),
    ("封筒 #14", 23, [360., 828.]),
    ("ANSI C", 24, [1224., 1584.]),
    ("ANSI D", 25, [1584., 2448.]),
    ("ANSI E", 26, [2448., 3168.]),
    ("封筒 B4", 33, mm(250., 353.)),
    ("封筒 B5", 34, mm(176., 250.)),
    ("封筒 B6", 35, mm(176., 125.)),
    ("封筒 110 × 230 mm", 36, mm(110., 230.)),
    ("封筒 Monarch", 37, [279., 540.]),
    ("封筒 #6¾", 38, [261., 468.]),
    ("米国連続用紙", 39, [1071., 792.]),
    ("ドイツ標準連続用紙", 40, [612., 864.]),
    ("ドイツ Legal 連続用紙", 41, [612., 936.]),
    ("9 × 11 in", 44, [648., 792.]),
    ("10 × 11 in", 45, [720., 792.]),
    ("15 × 11 in", 46, [1080., 792.]),
    ("招待状用封筒", 47, mm(220., 220.)),
    ("Letter Extra", 50, [684., 864.]),
    ("Legal Extra", 51, [684., 1080.]),
    ("Tabloid Extra", 52, [841.68, 1296.]),
    ("A4 Extra", 53, [667.44, 913.68]),
    ("Letter Transverse", 54, [612., 792.]),
    ("A4 Transverse", 55, mm(210., 297.)),
    ("Letter Extra Transverse", 56, [684., 864.]),
    ("Super A", 57, mm(227., 356.)),
    ("Super B", 58, mm(305., 487.)),
    ("Letter Plus", 59, [612., 913.68]),
    ("A4 Plus", 60, mm(210., 330.)),
    ("A5 Transverse", 61, mm(148., 210.)),
    ("B5 (JIS) Transverse", 62, mm(182., 257.)),
    ("A3 Extra", 63, mm(322., 445.)),
    ("A5 Extra", 64, mm(174., 235.)),
    ("B5 (ISO) Extra", 65, mm(201., 276.)),
    ("A3 Transverse", 67, mm(297., 420.)),
    ("A3 Extra Transverse", 68, mm(322., 445.)),
    ("角形2号", 71, mm(240., 332.)),
    ("角形3号", 72, mm(216., 277.)),
    ("長形3号", 73, mm(120., 235.)),
    ("長形4号", 74, mm(90., 205.)),
    ("Letter (回転)", 75, [792., 612.]),
    ("A3 (回転)", 76, mm(420., 297.)),
    ("A4 (回転)", 77, mm(297., 210.)),
    ("A5 (回転)", 78, mm(210., 148.)),
    ("B4 (JIS) (回転)", 79, mm(364., 257.)),
    ("B5 (JIS) (回転)", 80, mm(257., 182.)),
    ("A6 (回転)", 83, mm(148., 105.)),
    ("角形2号 (回転)", 84, mm(332., 240.)),
    ("角形3号 (回転)", 85, mm(277., 216.)),
    ("長形3号 (回転)", 86, mm(235., 120.)),
    ("長形4号 (回転)", 87, mm(205., 90.)),
    ("B6 (JIS) (回転)", 89, mm(182., 128.)),
    ("12 × 11 in", 90, [864., 792.]),
    ("洋形4号", 91, mm(105., 235.)),
    ("洋形4号 (回転)", 92, mm(235., 105.)),
    ("PRC 16K", 93, mm(146., 215.)),
    ("PRC 32K", 94, mm(97., 151.)),
    ("PRC 32K (大)", 95, mm(97., 151.)),
    ("PRC 封筒 #1", 96, mm(102., 165.)),
    ("PRC 封筒 #2", 97, mm(102., 176.)),
    ("PRC 封筒 #3", 98, mm(125., 176.)),
    ("PRC 封筒 #4", 99, mm(110., 208.)),
    ("PRC 封筒 #5", 100, mm(110., 220.)),
    ("PRC 封筒 #6", 101, mm(120., 230.)),
    ("PRC 封筒 #7", 102, mm(160., 230.)),
    ("PRC 封筒 #8", 103, mm(120., 309.)),
    ("PRC 封筒 #9", 104, mm(229., 324.)),
    ("PRC 封筒 #10", 105, mm(324., 458.)),
    ("PRC 16K (回転)", 106, mm(215., 146.)),
    ("PRC 32K (回転)", 107, mm(151., 97.)),
    ("PRC 32K (大・回転)", 108, mm(151., 97.)),
    ("PRC 封筒 #1 (回転)", 109, mm(165., 102.)),
    ("PRC 封筒 #2 (回転)", 110, mm(176., 102.)),
    ("PRC 封筒 #3 (回転)", 111, mm(176., 125.)),
    ("PRC 封筒 #4 (回転)", 112, mm(208., 110.)),
    ("PRC 封筒 #5 (回転)", 113, mm(220., 110.)),
    ("PRC 封筒 #6 (回転)", 114, mm(230., 120.)),
    ("PRC 封筒 #7 (回転)", 115, mm(230., 160.)),
    ("PRC 封筒 #8 (回転)", 116, mm(309., 120.)),
    ("PRC 封筒 #9 (回転)", 117, mm(324., 229.)),
    ("PRC 封筒 #10 (回転)", 118, mm(458., 324.)),
];
pub fn code(name: &str) -> Option<u32> {
    PAPERS
        .iter()
        .find(|p| p.0 == name)
        .map(|p| p.1)
        .or_else(|| name.strip_prefix("OOXML:")?.parse().ok())
}
pub fn name(id: &str) -> String {
    let id = id.trim();
    id.parse::<u32>()
        .ok()
        .and_then(|id| PAPERS.iter().find(|p| p.1 == id))
        .map(|p| p.0.to_string())
        .unwrap_or_else(|| format!("OOXML:{id}"))
}
pub fn dimensions(name: &str) -> Option<[f32; 2]> {
    dimensions_for_code(code(name)?)
}
pub(crate) fn dimensions_for_code(code: u32) -> Option<[f32; 2]> {
    PAPERS.iter().find(|p| p.1 == code).map(|p| p.2)
}

pub(crate) fn stock_for_input_size(size: [f32; 2], preferred: &str) -> Option<&'static str> {
    // Compare at the same hundredth-of-a-millimeter precision shown by the
    // fields. Some built-in dimensions are rounded to two decimal points.
    let shown_points = |points| {
        let hundredths = (f64::from(points) * 2540. / 72.).round();
        (hundredths * 72. / 2540.) as f32
    };
    PAPERS
        .iter()
        .filter(|(_, _, dimensions)| {
            size.into_iter()
                .zip(*dimensions)
                .all(|(entered, stock)| entered == stock || entered == shown_points(stock))
        })
        .min_by_key(|(name, _, _)| *name != preferred)
        .map(|(name, _, _)| *name)
}

pub(crate) fn custom_size_text(points: f32) -> String {
    let mm = f64::from(points) * 25.4 / 72.;
    for precision in 2..=8 {
        let text = format!("{mm:.precision$}");
        if input_points(&text) == Some(points) {
            return text;
        }
    }
    mm.to_string()
}

pub fn valid(dimensions: [f32; 2]) -> bool {
    dimensions
        .iter()
        .all(|v| v.is_finite() && *v > 0. && *v <= 14400.)
}
/// OOXML universal measures. `units` accepts older numeric + paperUnits files.
pub fn measure(value: &str, units: Option<&str>) -> Option<f32> {
    let points = universal_points(value, units)?;
    (points > 0. && points <= 14400.).then_some(points)
}

pub(crate) fn universal_points(value: &str, units: Option<&str>) -> Option<f32> {
    let (number, unit) = measure_parts(value, units)?;
    let points = points_in_unit(number.parse().ok()?, unit)?;
    points.is_finite().then_some(points)
}

/// A unitless paper size is in millimeters.
pub(crate) fn input_points(value: &str) -> Option<f32> {
    input_measure(value, "mm")
}

pub(crate) fn input_size(value: &str) -> Option<[f32; 2]> {
    let (separator, mark) =
        value
            .match_indices(['×', 'x', 'X', 'ｘ', 'Ｘ'])
            .find(|(index, mark)| {
                value[index + mark.len()..].trim_start().starts_with(|c| {
                matches!(c, '0'..='9' | '０'..='９' | '.' | '．' | ',' | '，' | '+' | '＋' | '-' | '－' | '−')
            })
            })?;
    let (width, width_unit) = input_measure_parts(&value[..separator])?;
    let (height, height_unit) = input_measure_parts(&value[separator + mark.len()..])?;
    Some([
        points_in_unit(width, width_unit.or(height_unit).unwrap_or("mm"))?,
        points_in_unit(height, height_unit.or(width_unit).unwrap_or("mm"))?,
    ])
}

/// A unitless page margin is in points.
pub(crate) fn margin_input_points(value: &str) -> Option<f32> {
    input_measure(value, "pt")
}

fn input_measure(value: &str, default_unit: &str) -> Option<f32> {
    let (number, unit) = input_measure_parts(value)?;
    points_in_unit(number, unit.unwrap_or(default_unit))
}

fn input_measure_parts(value: &str) -> Option<(f64, Option<&'static str>)> {
    use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

    // Normalize unit spellings at the UI boundary without relaxing OOXML parsing.
    let value = value.trim();
    let unit_start = value
        .trim_end_matches(|c: char| {
            c.is_alphabetic()
                || is_combining_mark(c)
                || matches!(
                    c,
                    'ｦ'..='ﾟ' | '㎜' | '㎝' | '㌅' | '㍉' | '㌢' | '′' | '″' | '"' | '＂'
                )
        })
        .len();
    let (number, suffix) = value.split_at(unit_start);
    let suffix: String = suffix.nfkc().flat_map(char::to_lowercase).collect();
    let unit = match suffix.as_str() {
        "" => None,
        "mm" | "ミリ" | "ミリメートル" | "毫米" | "公釐" | "公厘" | "밀리미터" | "milimét" => {
            Some("mm")
        }
        "cm" | "センチ" | "センチメートル" | "厘米" | "釐米" | "公分" | "센티미터" | "xentimét" => {
            Some("cm")
        }
        "in" | "インチ" | "英寸" | "英吋" | "인치" | "inch" | "′′" | "\"" => {
            Some("in")
        }
        "pt" | "ポイント" | "磅" | "포인트" => Some("pt"),
        "pc" | "pi" => Some("pc"),
        _ => return None,
    };
    let number = if number.contains([',', '，']) {
        // Accept a decimal comma in measurement fields without changing file syntax.
        crate::output_number::decimal_as(&number.replace([',', '，'], "."))?
    } else {
        crate::output_number::decimal_as(number)?
    };
    Some((number, unit))
}

fn measure_parts<'a>(value: &'a str, units: Option<&'a str>) -> Option<(&'a str, &'a str)> {
    let value = value.trim();
    let (number, unit) = ["mm", "cm", "in", "pt", "pc", "pi"]
        .iter()
        .find_map(|unit| value.strip_suffix(unit).map(|number| (number, *unit)))
        .or_else(|| units.map(|unit| (value, unit.trim())))?;
    Some((number.trim(), unit))
}

fn points_in_unit(value: f64, unit: &str) -> Option<f32> {
    let factor = match unit {
        "mm" => 72. / 25.4,
        "cm" => 72. / 2.54,
        "in" => 72.,
        "pt" => 1.,
        "pc" | "pi" => 12.,
        _ => return None,
    };
    Some((value * factor) as f32)
}

#[test]
fn print_dimension_input_accepts_ime_numbers_and_explicit_units() {
    assert_eq!(input_points("８．５ in"), Some(612.));
    assert_eq!(input_points("51 pc"), Some(612.));
    assert_eq!(input_points("210 mm"), input_points("210"));
    assert_eq!(input_points("２１０㎜"), input_points("210"));
    assert_eq!(input_points("２１ ㎝"), input_points("21 cm"));
    assert_eq!(input_points("８．５ Ｉｎ"), Some(612.));
    for value in ["８．５インチ", "8.5 ｲﾝﾁ", "8.5㌅", "8.5″", "8.5\""] {
        assert_eq!(input_points(value), Some(612.), "{value}");
    }
    assert_eq!(input_points("２１０ミリメートル"), input_points("210mm"));
    assert_eq!(input_points("２１センチメートル"), input_points("21cm"));
    assert_eq!(input_points("210㍉"), input_points("210mm"));
    assert_eq!(input_points("21㌢"), input_points("21cm"));
    for value in [
        "210毫米",
        "210公釐",
        "210밀리미터",
        "210 milimét",
        "210 MILIME\u{301}T",
    ] {
        assert_eq!(input_points(value), input_points("210mm"), "{value}");
    }
    for value in ["21厘米", "21公分", "21센티미터", "21 xentimét"] {
        assert_eq!(input_points(value), input_points("21cm"), "{value}");
    }
    for value in ["8.5英寸", "8.5英吋", "8.5인치", "8.5 inch", "8.5′′"] {
        assert_eq!(input_points(value), Some(612.), "{value}");
    }
    assert_eq!(input_points("51 PC"), Some(612.));
    assert_eq!(input_points("210 kg"), None);
    assert_eq!(input_points("210㎜mm"), None);
    assert_eq!(measure("２１０㎜", None), None);
    assert_eq!(measure("210ミリメートル", None), None);
    assert_eq!(margin_input_points("３６"), Some(36.));
    assert_eq!(margin_input_points("３６ポイント"), Some(36.));
    assert_eq!(margin_input_points("36磅"), Some(36.));
    assert_eq!(margin_input_points("36포인트"), Some(36.));
    assert_eq!(margin_input_points("０．５ ｉｎ"), Some(36.));
    let precise_margin = Some((12.34567_f64 * 72. / 25.4) as f32);
    assert_eq!(margin_input_points("１２．３４５６７㎜"), precise_margin);
    assert_eq!(measure("12.34567mm", None), precise_margin);
    assert_eq!(margin_input_points("0 mm"), Some(0.));
    assert_eq!(margin_input_points("０，５インチ"), Some(36.));
    assert_eq!(margin_input_points("12,34567 milimét"), precise_margin);
    assert_eq!(margin_input_points("12,3.4 mm"), None);
    assert_eq!(margin_input_points("12,3,4 mm"), None);
    assert_eq!(measure("12,5mm", None), None);
}

#[test]
fn paper_dimensions_accept_a_pair_with_shared_or_individual_units() {
    let a4 = Some([
        input_points("210mm").unwrap(),
        input_points("297mm").unwrap(),
    ]);
    for value in [
        "210 × 297 mm",
        "２１０Ｘ２９７ミリ",
        "21xentimét x 297mm",
        "210x297",
    ] {
        assert_eq!(input_size(value), a4, "{value}");
    }
    assert_eq!(input_size("8.5×11インチ"), Some([612., 792.]));
    assert_eq!(input_size("8,5 × 11 inch"), Some([612., 792.]));
    assert_eq!(input_size("8,5 × ，5 in"), Some([612., 36.]));
    assert_eq!(input_size("8.5 in × 11"), Some([612., 792.]));
    assert!(input_size("8.5×11×12").is_none());
    assert!(input_size("210×").is_none());
    let a4 = a4.unwrap();
    assert_eq!(stock_for_input_size(a4, "Letter"), Some("A4"));
    assert_eq!(
        stock_for_input_size(a4, "A4 Transverse"),
        Some("A4 Transverse")
    );
    assert_eq!(
        stock_for_input_size([a4[1], a4[0]], "A4"),
        Some("A4 (回転)")
    );
    assert_eq!(
        stock_for_input_size(input_size("210.02 × 297 mm").unwrap(), "A4"),
        None
    );
    assert_eq!(
        stock_for_input_size(input_size("210.004 × 297 mm").unwrap(), "A4"),
        None
    );
}
