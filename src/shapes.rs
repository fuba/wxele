use crate::{Result, model::*};

const ELLIPSE_TEXT_INSET: f32 = (1. - std::f32::consts::FRAC_1_SQRT_2) / 2.;

pub(crate) fn preset_line_dash(name: &str, width: f32) -> Vec<f32> {
    let multiples: &[f32] = match name {
        "dot" | "sysDot" => &[1., 2.],
        "dash" | "sysDash" => &[4., 3.],
        "lgDash" => &[8., 3.],
        "dashDot" | "sysDashDot" => &[4., 3., 1., 3.],
        "lgDashDot" => &[8., 3., 1., 3.],
        "lgDashDotDot" => &[8., 3., 1., 3., 1., 3.],
        "sysDashDotDot" => &[4., 3., 1., 3., 1., 3.],
        _ => &[],
    };
    multiples.iter().map(|multiple| multiple * width).collect()
}

/// Convert DrawingML ray angles to ellipse parameters before path scaling.
pub(crate) fn ellipse_ray_angles([rx, ry]: [f64; 2], start: f64, sweep: f64) -> (f64, f64) {
    use std::f64::consts::TAU;
    let (sin, cos) = (start.rem_euclid(21_600_000.) / 60_000.)
        .to_radians()
        .sin_cos();
    let radius = rx.max(ry);
    let (x, y) = (ry / radius, rx / radius);
    let angle = (y * sin).atan2(x * cos);
    if sweep.abs() == 21_600_000. {
        return (angle, TAU.copysign(sweep));
    }
    let (step_sin, step_cos) = (sweep.abs() / 60_000.).to_radians().sin_cos();
    let direction = sweep.signum();
    let end_x = x * (cos * step_cos - direction * sin * step_sin);
    let end_y = y * (sin * step_cos + direction * cos * step_sin);
    // Compute the angle between the rays without subtracting nearly equal angles.
    let dot = (x * cos) * end_x + (y * sin) * end_y;
    let delta = (x * y * step_sin).atan2(dot).rem_euclid(TAU) * direction;
    (angle, delta)
}

pub(crate) fn ellipse_arc(
    commands: &mut Vec<PathCommand>,
    center: [f32; 2],
    [rx, ry]: [f32; 2],
    start: f64,
    sweep: f64,
) {
    let count = (sweep.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.) as usize;
    let step = sweep / count as f64;
    for i in 0..count {
        let a = start + i as f64 * step;
        let b = a + step;
        let k = 4. / 3. * (step / 4.).tan();
        let point = |angle: f64| {
            [
                center[0] + rx * angle.cos() as f32,
                center[1] + ry * angle.sin() as f32,
            ]
        };
        let [x0, y0] = point(a);
        let [x1, y1] = point(b);
        commands.push(PathCommand::Cubic([
            x0 - rx * (k * a.sin()) as f32,
            y0 + ry * (k * a.cos()) as f32,
            x1 + rx * (k * b.sin()) as f32,
            y1 - ry * (k * b.cos()) as f32,
            x1,
            y1,
        ]));
    }
}

pub const PRESETS: &[(&str, &str)] = &[
    ("四角形", "rect"),
    ("角括弧の組", "bracketPair"),
    ("左角括弧", "leftBracket"),
    ("右角括弧", "rightBracket"),
    ("波括弧の組", "bracePair"),
    ("左波括弧", "leftBrace"),
    ("右波括弧", "rightBrace"),
    ("リボン", "ribbon"),
    ("上向きリボン", "ribbon2"),
    ("縦巻き", "verticalScroll"),
    ("横巻き", "horizontalScroll"),
    ("歯車 6", "gear6"),
    ("歯車 9", "gear9"),
    ("円形矢印", "circularArrow"),
    ("左向き円形矢印", "leftCircularArrow"),
    ("両向き円形矢印", "leftRightCircularArrow"),
    ("四隅の四角形", "squareTabs"),
    ("四隅の三角形", "cornerTabs"),
    ("四隅の丸いタブ", "plaqueTabs"),
    ("四隅がくぼんだ四角形", "plaque"),
    ("角を折った四角形", "foldedCorner"),
    ("四角形の枠", "frame"),
    ("半分の枠", "halfFrame"),
    ("L 字形", "corner"),
    ("斜め帯", "diagStripe"),
    ("十字形", "plus"),
    ("角丸四角形", "roundRect"),
    ("一隅を丸めた四角形", "round1Rect"),
    ("同じ辺の角を丸めた四角形", "round2SameRect"),
    ("対角を丸めた四角形", "round2DiagRect"),
    ("一隅を切った四角形", "snip1Rect"),
    ("同じ辺の角を切った四角形", "snip2SameRect"),
    ("対角を切った四角形", "snip2DiagRect"),
    ("角丸と切り込みの四角形", "snipRoundRect"),
    ("面取り", "bevel"),
    ("直方体", "cube"),
    ("円柱", "can"),
    ("漏斗", "funnel"),
    ("禁止マーク", "noSmoking"),
    ("ハート", "heart"),
    ("稲妻", "lightningBolt"),
    ("爆発形 1", "irregularSeal1"),
    ("爆発形 2", "irregularSeal2"),
    ("三日月", "moon"),
    ("太陽", "sun"),
    ("しずく", "teardrop"),
    ("波形", "wave"),
    ("二重波形", "doubleWave"),
    ("スマイル", "smileyFace"),
    ("四角形吹き出し", "wedgeRectCallout"),
    ("角丸四角形吹き出し", "wedgeRoundRectCallout"),
    ("楕円吹き出し", "wedgeEllipseCallout"),
    ("雲形", "cloud"),
    ("雲形吹き出し", "cloudCallout"),
    ("直線吹き出し", "callout1"),
    ("折れ線吹き出し", "callout2"),
    ("三折れ線吹き出し", "callout3"),
    ("枠付き直線吹き出し", "borderCallout1"),
    ("枠付き折れ線吹き出し", "borderCallout2"),
    ("枠付き三折れ線吹き出し", "borderCallout3"),
    ("強調線付き直線吹き出し", "accentCallout1"),
    ("強調線付き折れ線吹き出し", "accentCallout2"),
    ("強調線付き三折れ線吹き出し", "accentCallout3"),
    ("枠と強調線付き直線吹き出し", "accentBorderCallout1"),
    ("枠と強調線付き折れ線吹き出し", "accentBorderCallout2"),
    ("枠と強調線付き三折れ線吹き出し", "accentBorderCallout3"),
    ("加算記号", "mathPlus"),
    ("減算記号", "mathMinus"),
    ("乗算記号", "mathMultiply"),
    ("除算記号", "mathDivide"),
    ("等号", "mathEqual"),
    ("不等号", "mathNotEqual"),
    ("グラフ記号・十字", "chartPlus"),
    ("グラフ記号・斜め十字", "chartX"),
    ("グラフ記号・星", "chartStar"),
    ("楕円", "ellipse"),
    ("円弧", "arc"),
    ("弦", "chord"),
    ("扇形", "pie"),
    ("四分円", "pieWedge"),
    ("ブロック円弧", "blockArc"),
    ("ドーナツ形", "donut"),
    ("三角形", "triangle"),
    ("直角三角形", "rtTriangle"),
    ("ひし形", "diamond"),
    ("平行四辺形", "parallelogram"),
    ("五角形", "pentagon"),
    ("四芒星", "star4"),
    ("五芒星", "star5"),
    ("六芒星", "star6"),
    ("八芒星", "star8"),
    ("六角形", "hexagon"),
    ("七角形", "heptagon"),
    ("八角形", "octagon"),
    ("十角形", "decagon"),
    ("十二角形", "dodecagon"),
    ("右矢印", "rightArrow"),
    ("縞付き右矢印", "stripedRightArrow"),
    ("切り欠き付き右矢印", "notchedRightArrow"),
    ("右矢印付き吹き出し", "rightArrowCallout"),
    ("左矢印付き吹き出し", "leftArrowCallout"),
    ("上矢印付き吹き出し", "upArrowCallout"),
    ("下矢印付き吹き出し", "downArrowCallout"),
    ("左右両矢印付き吹き出し", "leftRightArrowCallout"),
    ("上下両矢印付き吹き出し", "upDownArrowCallout"),
    ("四方向矢印", "quadArrow"),
    ("左上両矢印", "leftUpArrow"),
    ("直角上矢印", "bentUpArrow"),
    ("曲がった右矢印", "bentArrow"),
    ("Uターン矢印", "uturnArrow"),
    ("先細り曲線矢印", "swooshArrow"),
    ("左右上三方向矢印", "leftRightUpArrow"),
    ("四方向矢印付き吹き出し", "quadArrowCallout"),
    ("左矢印", "leftArrow"),
    ("上矢印", "upArrow"),
    ("下矢印", "downArrow"),
    ("左右両矢印", "leftRightArrow"),
    ("上下両矢印", "upDownArrow"),
    ("山形矢印", "chevron"),
    ("右向き五角形", "homePlate"),
    ("フローチャート・処理", "flowChartProcess"),
    ("フローチャート・判断", "flowChartDecision"),
    ("フローチャート・データ", "flowChartInputOutput"),
    ("フローチャート・開始・終了", "flowChartTerminator"),
    ("フローチャート・定義済み処理", "flowChartPredefinedProcess"),
    ("フローチャート・代替処理", "flowChartAlternateProcess"),
    ("フローチャート・準備", "flowChartPreparation"),
    ("フローチャート・手入力", "flowChartManualInput"),
    ("フローチャート・手作業", "flowChartManualOperation"),
    ("フローチャート・書類", "flowChartDocument"),
    ("フローチャート・複数書類", "flowChartMultidocument"),
    ("フローチャート・表示", "flowChartDisplay"),
    ("フローチャート・遅延", "flowChartDelay"),
    ("フローチャート・同一ページ参照", "flowChartConnector"),
    ("フローチャート・別ページ参照", "flowChartOffpageConnector"),
    ("フローチャート・内部記憶", "flowChartInternalStorage"),
    ("フローチャート・保存データ", "flowChartOnlineStorage"),
    ("フローチャート・オフライン記憶", "flowChartOfflineStorage"),
    ("フローチャート・磁気ディスク", "flowChartMagneticDisk"),
    ("フローチャート・磁気ドラム", "flowChartMagneticDrum"),
    ("フローチャート・順次アクセス記憶", "flowChartMagneticTape"),
    ("フローチャート・パンチカード", "flowChartPunchedCard"),
    ("フローチャート・パンチテープ", "flowChartPunchedTape"),
    ("フローチャート・並べ替え", "flowChartSort"),
    ("フローチャート・照合", "flowChartCollate"),
    ("フローチャート・抜き出し", "flowChartExtract"),
    ("フローチャート・結合", "flowChartMerge"),
    ("フローチャート・論理和", "flowChartOr"),
    ("フローチャート・合流", "flowChartSummingJunction"),
    ("直線", "line"),
    ("右上がりの直線", "lineInv"),
];

/// Geometry is expressed in a unit square, independently of the sheet's cell sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PolygonAdjustment {
    Vertical,
    Horizontal,
    Corner,
    FirstCornerPair,
    SecondCornerPair,
}

impl PolygonAdjustment {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Vertical => "vf",
            Self::Horizontal => "hf",
            Self::Corner => "adj",
            Self::FirstCornerPair => "adj1",
            Self::SecondCornerPair => "adj2",
        }
    }

    pub(crate) fn default_value(self, geometry: &ShapeGeometry) -> Option<i32> {
        let name = match geometry {
            ShapeGeometry::Preset(name) | ShapeGeometry::AdjustedPreset { name, .. } => name,
            _ => return None,
        };
        match (self, name.as_str()) {
            (Self::Vertical, "pentagon") => Some(110_557),
            (Self::Vertical, "hexagon") => Some(115_470),
            (Self::Vertical, "heptagon") => Some(105_210),
            (Self::Vertical, "decagon") => Some(105_146),
            (Self::Horizontal, "pentagon") => Some(105_146),
            (Self::Horizontal, "heptagon") => Some(102_572),
            (Self::Corner, "hexagon") => Some(25_000),
            (Self::Corner, "octagon") => Some(29_289),
            (Self::Corner, "snip1Rect" | "roundRect" | "round1Rect") => Some(16_667),
            (Self::FirstCornerPair, "snip2SameRect")
            | (Self::SecondCornerPair, "snip2DiagRect") => Some(16_667),
            (Self::SecondCornerPair, "snip2SameRect")
            | (Self::FirstCornerPair, "snip2DiagRect") => Some(0),
            (Self::FirstCornerPair | Self::SecondCornerPair, "snipRoundRect") => Some(16_667),
            (Self::FirstCornerPair, "round2SameRect" | "round2DiagRect") => Some(16_667),
            (Self::SecondCornerPair, "round2SameRect" | "round2DiagRect") => Some(0),
            _ => None,
        }
    }
}

pub fn geometry(shape: &ShapeGeometry) -> Result<Vec<PathCommand>> {
    geometry_for_size(shape, 1., 1.)
}

fn native_geometry(shape: &ShapeGeometry) -> Result<Vec<PathCommand>> {
    if let ShapeGeometry::AdjustedPreset { name, adjustments } = shape {
        return adjusted_preset_path(name, Some(adjustments), 1., 1.);
    }
    if let ShapeGeometry::Layered(paths) = shape {
        if paths.iter().map(|path| path.commands.len()).sum::<usize>() > 100_000 {
            return Err("図形のパスが複雑すぎます".into());
        }
        return geometry(&ShapeGeometry::Custom(
            paths
                .iter()
                .flat_map(|path| path.commands.iter().cloned())
                .collect(),
        ));
    }
    use PathCommand::*;
    let ShapeGeometry::Preset(name) = shape else {
        let ShapeGeometry::Custom(path) = shape else {
            unreachable!()
        };
        if path.len() > 100_000 {
            return Err("図形のパスが複雑すぎます".into());
        }
        for cmd in path {
            let values: &[f32] = match cmd {
                Move(v) | Line(v) => v,
                Quad(v) => v,
                Cubic(v) => v,
                Close => &[],
            };
            if !values
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 1_000_000.)
            {
                return Err("図形の座標が不正です".into());
            }
        }
        return Ok(path.clone());
    };
    let p = match name.as_str() {
        _ if bracket_preset(name) || brace_preset(name) => {
            return adjusted_preset_path(name, None, 1., 1.);
        }
        "chartPlus" | "chartX" | "chartStar" => {
            let mut path = polygon(&[[0., 0.], [0., 1.], [1., 1.], [1., 0.]]);
            if name != "chartPlus" {
                path.extend([
                    Move([0., 0.]),
                    Line([1., 1.]),
                    Move([0., 1.]),
                    Line([1., 0.]),
                ]);
            }
            if name != "chartX" {
                path.extend([Move([0.5, 0.]), Line([0.5, 1.])]);
            }
            if name == "chartPlus" {
                path.extend([Move([0., 0.5]), Line([1., 0.5])]);
            }
            path
        }
        "rect" | "flowChartProcess" | "flowChartPredefinedProcess" | "flowChartInternalStorage" => {
            polygon(&[[0., 0.], [1., 0.], [1., 1.], [0., 1.]])
        }
        "flowChartDecision" | "flowChartSort" => {
            polygon(&[[0., 0.5], [0.5, 0.], [1., 0.5], [0.5, 1.]])
        }
        "flowChartExtract" => polygon(&[[0., 1.], [0.5, 0.], [1., 1.]]),
        "cloud" => cloud_outline(),
        "heart" => {
            let outer = 49. / 48.;
            let inner = 10. / 48.;
            vec![
                Move([0.5, 0.25]),
                Cubic([0.5 + inner, -1. / 3., 0.5 + outer, 0.25, 0.5, 1.]),
                Cubic([0.5 - outer, 0.25, 0.5 - inner, -1. / 3., 0.5, 0.25]),
                Close,
            ]
        }
        "lightningBolt" => polygon(
            &[
                [8472., 0.],
                [12860., 6080.],
                [11050., 6797.],
                [16577., 12007.],
                [14767., 12877.],
                [21600., 21600.],
                [10012., 14915.],
                [12222., 13987.],
                [5022., 9705.],
                [7602., 8382.],
                [0., 3890.],
            ]
            .map(|point| point.map(|coordinate| coordinate / 21600.)),
        ),
        "irregularSeal1" => polygon(
            &[
                [10800., 5800.],
                [14522., 0.],
                [14155., 5325.],
                [18380., 4457.],
                [16702., 7315.],
                [21097., 8137.],
                [17607., 10475.],
                [21600., 13290.],
                [16837., 12942.],
                [18145., 18095.],
                [14020., 14457.],
                [13247., 19737.],
                [10532., 14935.],
                [8485., 21600.],
                [7715., 15627.],
                [4762., 17617.],
                [5667., 13937.],
                [135., 14587.],
                [3722., 11775.],
                [0., 8615.],
                [4627., 7617.],
                [370., 2295.],
                [7312., 6320.],
                [8352., 2295.],
            ]
            .map(|point| point.map(|value| value / 21600.)),
        ),
        "irregularSeal2" => polygon(
            &[
                [11462., 4342.],
                [14790., 0.],
                [14525., 5777.],
                [18007., 3172.],
                [16380., 6532.],
                [21600., 6645.],
                [16985., 9402.],
                [18270., 11290.],
                [16380., 12310.],
                [18877., 15632.],
                [14640., 14350.],
                [14942., 17370.],
                [12180., 15935.],
                [11612., 18842.],
                [9872., 17370.],
                [8700., 19712.],
                [7527., 18125.],
                [4917., 21600.],
                [4805., 18240.],
                [1285., 17825.],
                [3330., 15370.],
                [0., 12877.],
                [3935., 11592.],
                [1172., 8270.],
                [5372., 7817.],
                [4502., 3625.],
                [8550., 6382.],
                [9722., 1887.],
            ]
            .map(|point| point.map(|value| value / 21600.)),
        ),
        "flowChartCollate" => polygon(&[
            [0., 0.],
            [1., 0.],
            [0.5, 0.5],
            [1., 1.],
            [0., 1.],
            [0.5, 0.5],
        ]),
        "flowChartOffpageConnector" => {
            polygon(&[[0., 0.], [1., 0.], [1., 0.8], [0.5, 1.], [0., 0.8]])
        }
        "flowChartConnector" | "flowChartOr" | "flowChartSummingJunction" => {
            let mut path = vec![Move([0., 0.5])];
            ellipse_arc(
                &mut path,
                [0.5; 2],
                [0.5; 2],
                std::f64::consts::PI,
                std::f64::consts::TAU,
            );
            path.push(Close);
            path
        }
        "flowChartInputOutput" => polygon(&[[0., 1.], [0.2, 0.], [1., 0.], [0.8, 1.]]),
        "rtTriangle" => polygon(&[[0., 0.], [1., 1.], [0., 1.]]),
        "diamond" => polygon(&[[0.5, 0.], [1., 0.5], [0.5, 1.], [0., 0.5]]),
        "flowChartManualInput" => polygon(&[[0., 0.2], [1., 0.], [1., 1.], [0., 1.]]),
        "flowChartDisplay" | "flowChartDelay" => {
            use std::f64::consts::{FRAC_PI_2, PI};
            let (left, radius, mut path) = if name == "flowChartDisplay" {
                (1. / 6., 1. / 6., vec![Move([0., 0.5]), Line([1. / 6., 0.])])
            } else {
                (0., 0.5, vec![Move([0., 0.])])
            };
            let center = 1. - radius;
            path.push(Line([center, 0.]));
            ellipse_arc(&mut path, [center, 0.5], [radius, 0.5], -FRAC_PI_2, PI);
            path.extend([Line([left, 1.]), Close]);
            path
        }
        "flowChartManualOperation" => polygon(&[[0., 0.], [1., 0.], [0.8, 1.], [0.2, 1.]]),
        "flowChartMerge" | "flowChartOfflineStorage" => polygon(&[[0., 0.], [1., 0.], [0.5, 1.]]),
        "flowChartPunchedCard" => polygon(&[[0., 0.2], [0.2, 0.], [1., 0.], [1., 1.], [0., 1.]]),
        "flowChartPunchedTape" => {
            use std::f64::consts::PI;
            let mut path = vec![Move([0., 0.1])];
            let radius = [0.25, 0.1];
            ellipse_arc(&mut path, [0.25, 0.1], radius, PI, -PI);
            ellipse_arc(&mut path, [0.75, 0.1], radius, PI, PI);
            path.push(Line([1., 0.9]));
            ellipse_arc(&mut path, [0.75, 0.9], radius, 0., -PI);
            ellipse_arc(&mut path, [0.25, 0.9], radius, 0., PI);
            path.push(Close);
            path
        }
        "flowChartDocument" => {
            let edge = 17322. / 21600.;
            vec![
                Move([0., 0.]),
                Line([1., 0.]),
                Line([1., edge]),
                Cubic([0.5, edge, 0.5, 23922. / 21600., 0., 20172. / 21600.]),
                Close,
            ]
        }
        "flowChartMultidocument" => multidocument_path(true),
        "flowChartMagneticDisk" => {
            use std::f64::consts::PI;
            let radius = [0.5, 1. / 6.];
            let mut path = vec![Move([0., radius[1]])];
            ellipse_arc(&mut path, [0.5, radius[1]], radius, PI, PI);
            path.push(Line([1., 5. / 6.]));
            ellipse_arc(&mut path, [0.5, 5. / 6.], radius, 0., PI);
            path.push(Close);
            path
        }
        "flowChartMagneticTape" => {
            use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};
            let mut path = vec![Move([0.5, 1.])];
            // The drawing angle is atan2(height, width), which maps to 45°
            // in the ellipse's unit-square coordinates.
            for start in [FRAC_PI_2, 2. * FRAC_PI_2, 3. * FRAC_PI_2] {
                ellipse_arc(&mut path, [0.5; 2], [0.5; 2], start, FRAC_PI_2);
            }
            ellipse_arc(&mut path, [0.5; 2], [0.5; 2], 0., FRAC_PI_4);
            path.extend([
                Line([1., 0.5 + std::f32::consts::FRAC_1_SQRT_2 / 2.]),
                Line([1., 1.]),
                Close,
            ]);
            path
        }
        "flowChartOnlineStorage" | "flowChartMagneticDrum" => {
            use std::f64::consts::{FRAC_PI_2, PI};
            let radius = [1. / 6., 0.5];
            let (right, sweep) = if name == "flowChartOnlineStorage" {
                (1., -PI)
            } else {
                (5. / 6., PI)
            };
            let mut path = vec![Move([radius[0], 0.]), Line([right, 0.])];
            ellipse_arc(&mut path, [right, 0.5], radius, -FRAC_PI_2, sweep);
            path.push(Line([radius[0], 1.]));
            ellipse_arc(&mut path, [radius[0], 0.5], radius, FRAC_PI_2, PI);
            path.push(Close);
            path
        }
        "flowChartPreparation" => polygon(&[
            [0., 0.5],
            [0.2, 0.],
            [0.8, 0.],
            [1., 0.5],
            [0.8, 1.],
            [0.2, 1.],
        ]),
        "flowChartTerminator" => {
            use std::f64::consts::{FRAC_PI_2, PI};
            let radius = 3475. / 21600.;
            let right = 1. - radius;
            let mut path = vec![Move([radius, 0.]), Line([right, 0.])];
            ellipse_arc(&mut path, [right, 0.5], [radius, 0.5], -FRAC_PI_2, PI);
            path.push(Line([radius, 1.]));
            ellipse_arc(&mut path, [radius, 0.5], [radius, 0.5], FRAC_PI_2, PI);
            path.push(Close);
            path
        }
        "pieWedge" => {
            use std::f64::consts::{FRAC_PI_2, PI};
            let mut path = vec![Move([0., 1.])];
            ellipse_arc(&mut path, [1., 1.], [1., 1.], PI, FRAC_PI_2);
            path.extend([Line([1., 1.]), Close]);
            path
        }
        "ellipse" | "smileyFace" => {
            let k = 0.2761424;
            vec![
                Move([0.5, 0.]),
                Cubic([0.5 + k, 0., 1., 0.5 - k, 1., 0.5]),
                Cubic([1., 0.5 + k, 0.5 + k, 1., 0.5, 1.]),
                Cubic([0.5 - k, 1., 0., 0.5 + k, 0., 0.5]),
                Cubic([0., 0.5 - k, 0.5 - k, 0., 0.5, 0.]),
                Close,
            ]
        }
        _ => return adjusted_preset_path(name, None, 1., 1.),
    };
    Ok(p)
}
fn polygon(points: &[[f32; 2]]) -> Vec<PathCommand> {
    let mut path = vec![PathCommand::Move(points[0])];
    path.extend(points[1..].iter().copied().map(PathCommand::Line));
    path.push(PathCommand::Close);
    path
}

fn cloud_arc(
    path: &mut Vec<PathCommand>,
    point: [f32; 2],
    [rx, ry, start, sweep]: [i32; 4],
) -> [f32; 2] {
    let [rx, ry] = [rx as f32 / 43200., ry as f32 / 43200.];
    let (a, delta) = ellipse_ray_angles(
        [f64::from(rx), f64::from(ry)],
        f64::from(start),
        f64::from(sweep),
    );
    let b = a + delta;
    let center = [
        point[0] - rx * a.cos() as f32,
        point[1] - ry * a.sin() as f32,
    ];
    ellipse_arc(path, center, [rx, ry], a, delta);
    [
        center[0] + rx * b.cos() as f32,
        center[1] + ry * b.sin() as f32,
    ]
}

fn cloud_outline() -> Vec<PathCommand> {
    let mut point = [3900. / 43200., 14370. / 43200.];
    let mut path = vec![PathCommand::Move(point)];
    for arc in [
        [6753, 9190, -11429249, 7426832],
        [5333, 7267, -8646143, 5396714],
        [4365, 5945, -8748475, 5983381],
        [4857, 6595, -7859164, 7034504],
        [5333, 7273, -4722533, 6541615],
        [6775, 9220, -2776035, 7816140],
        [5785, 7867, 37501, 6842000],
        [6752, 9215, 1347096, 6910353],
        [7720, 10543, 3974558, 4542661],
        [4360, 5918, -16496525, 8804134],
        [4345, 5945, -14809710, 9151131],
    ] {
        point = cloud_arc(&mut path, point, arc);
    }
    path.push(PathCommand::Close);
    path
}

fn cloud_seams() -> Vec<PathCommand> {
    let mut path = Vec::new();
    for (origin, arc) in [
        ([4693, 26177], [4345, 5945, 5204520, 1585770]),
        ([6928, 34899], [4360, 5918, 4416628, 686848]),
        ([16478, 39090], [6752, 9215, 8257449, 844866]),
        ([28827, 34751], [6752, 9215, 387196, 959901]),
        ([34129, 22954], [5785, 7867, -4217541, 4255042]),
        ([41798, 15354], [5333, 7273, 1819082, 1665090]),
        ([38324, 5426], [4857, 6595, -824660, 891534]),
        ([29078, 3952], [4857, 6595, -8950887, 1091722]),
        ([22141, 4720], [4365, 5945, -9809656, 1061181]),
        ([14000, 5192], [6753, 9190, -4002417, 739161]),
        ([4127, 15789], [6753, 9190, 9459261, 711490]),
    ] {
        let point = origin.map(|coordinate| coordinate as f32 / 43200.);
        path.push(PathCommand::Move(point));
        cloud_arc(&mut path, point, arc);
    }
    path
}

fn line_callout_defaults(name: &str) -> Option<&'static [i32]> {
    let (family, suffix) = name.split_at_checked(name.len().checked_sub(1)?)?;
    if !matches!(
        family,
        "callout" | "borderCallout" | "accentCallout" | "accentBorderCallout"
    ) {
        return None;
    }
    match suffix {
        "1" => Some(&[18_750, -8_333, 112_500, -38_333]),
        "2" => Some(&[18_750, -8_333, 18_750, -16_667, 112_500, -46_667]),
        "3" => Some(&[
            18_750, -8_333, 18_750, -16_667, 100_000, -16_667, 112_963, -8_333,
        ]),
        _ => None,
    }
}

fn multidocument_path(fill: bool) -> Vec<PathCommand> {
    use PathCommand::{Close, Cubic, Line, Move};
    let mut path = vec![
        Move([0., 3675.]),
        Line([18595., 3675.]),
        Line([18595., 18022.]),
        Cubic([9298., 18022., 9298., 23542., 0., 20782.]),
        Close,
    ];
    path.extend([
        Move([1532., 3675.]),
        Line([1532., 1815.]),
        Line([20000., 1815.]),
        Line([20000., 16252.]),
        Cubic([19298., 16252., 18595., 16352., 18595., 16352.]),
    ]);
    if fill {
        path.extend([Line([18595., 3675.]), Close]);
    }
    path.extend([
        Move([2972., 1815.]),
        Line([2972., 0.]),
        Line([21600., 0.]),
        Line([21600., 14392.]),
        Cubic([20800., 14392., 20000., 14467., 20000., 14467.]),
    ]);
    if fill {
        path.extend([Line([20000., 1815.]), Close]);
    }
    transform_path(&path, |[x, y]| [x / 21600., y / 21600.])
}

pub(crate) fn rounded_rect_path(rx: f32, ry: f32) -> Vec<PathCommand> {
    rounded_corners_path([rx; 4], [ry; 4])
}

fn rounded_corners_path(
    [tl, tr, br, bl]: [f32; 4],
    [lt, rt, rb, lb]: [f32; 4],
) -> Vec<PathCommand> {
    use PathCommand::{Close, Cubic, Line, Move};
    let k = 0.5522848;
    vec![
        Move([tl, 0.]),
        Line([1. - tr, 0.]),
        Cubic([1. - tr + tr * k, 0., 1., rt - rt * k, 1., rt]),
        Line([1., 1. - rb]),
        Cubic([1., 1. - rb + rb * k, 1. - br + br * k, 1., 1. - br, 1.]),
        Line([bl, 1.]),
        Cubic([bl - bl * k, 1., 0., 1. - lb + lb * k, 0., 1. - lb]),
        Line([0., lt]),
        Cubic([0., lt - lt * k, tl - tl * k, 0., tl, 0.]),
        Close,
    ]
}

fn bracket_preset(name: &str) -> bool {
    matches!(name, "bracketPair" | "leftBracket" | "rightBracket")
}

fn bracket_radii(name: &str, adjustment: Option<i32>, w: f32, h: f32) -> [f32; 2] {
    let short = w.min(h);
    if name == "bracketPair" {
        let radius = short * (adjustment.unwrap_or(16_667).clamp(0, 50_000) as f32 / 100_000.);
        [radius / w, radius / h]
    } else {
        let radius = short * (adjustment.unwrap_or(8_333).max(0) as f32 / 100_000.);
        [1., (radius / h).min(0.5)]
    }
}

fn bracket_outline(name: &str, [rx, ry]: [f32; 2]) -> Vec<PathCommand> {
    use PathCommand::{Line, Move};
    use std::f64::consts::{FRAC_PI_2, PI};
    let mut path = Vec::new();
    if name != "rightBracket" {
        path.push(Move([rx, 1.]));
        ellipse_arc(&mut path, [rx, 1. - ry], [rx, ry], FRAC_PI_2, FRAC_PI_2);
        path.push(Line([0., ry]));
        ellipse_arc(&mut path, [rx, ry], [rx, ry], PI, FRAC_PI_2);
    }
    if name != "leftBracket" {
        path.push(Move([1. - rx, 0.]));
        ellipse_arc(&mut path, [1. - rx, ry], [rx, ry], -FRAC_PI_2, FRAC_PI_2);
        path.push(Line([1., 1. - ry]));
        ellipse_arc(&mut path, [1. - rx, 1. - ry], [rx, ry], 0., FRAC_PI_2);
    }
    path
}

fn brace_preset(name: &str) -> bool {
    matches!(name, "bracePair" | "leftBrace" | "rightBrace")
}

fn brace_metrics(name: &str, get: impl Fn(&str, i32) -> i32, w: f32, h: f32) -> [f32; 3] {
    let short = w.min(h);
    if name == "bracePair" {
        let radius = short * (get("adj", 8_333).clamp(0, 25_000) as f32 / 100_000.);
        [radius / w, radius / h, 0.5]
    } else {
        let tip = get("adj2", 50_000).clamp(0, 100_000) as f32 / 100_000.;
        let radius = short * (get("adj1", 8_333).max(0) as f32 / 100_000.);
        [0.5, (radius / h).min(tip.min(1. - tip) / 2.), tip]
    }
}

fn brace_path(name: &str, [rx, ry, tip]: [f32; 3], closed: bool) -> Vec<PathCommand> {
    use PathCommand::{Close, Line, Move};
    use std::f64::consts::{FRAC_PI_2, PI};
    let left = |tip| {
        let mut path = vec![Move([2. * rx, 1.])];
        ellipse_arc(
            &mut path,
            [2. * rx, 1. - ry],
            [rx, ry],
            FRAC_PI_2,
            FRAC_PI_2,
        );
        path.push(Line([rx, tip + ry]));
        ellipse_arc(&mut path, [0., tip + ry], [rx, ry], 0., -FRAC_PI_2);
        ellipse_arc(&mut path, [0., tip - ry], [rx, ry], FRAC_PI_2, -FRAC_PI_2);
        path.push(Line([rx, ry]));
        ellipse_arc(&mut path, [2. * rx, ry], [rx, ry], PI, FRAC_PI_2);
        path
    };
    let mut path = if name == "rightBrace" {
        Vec::new()
    } else {
        left(tip)
    };
    if name != "leftBrace" {
        let mut right = map_path(&left(1. - tip), -1., -1., 1., 1.);
        if closed
            && name == "bracePair"
            && let Move(point) = right[0]
        {
            right[0] = Line(point);
        }
        path.extend(right);
    }
    if closed {
        path.push(Close);
    }
    path
}

#[test]
fn adjusted_single_braces_use_the_tip_position_and_open_strokes() {
    for (name, edge) in [("leftBrace", 0.), ("rightBrace", 1.)] {
        let geometry = ShapeGeometry::AdjustedPreset {
            name: name.into(),
            adjustments: [("adj1".into(), 25_000), ("adj2".into(), 30_000)].into(),
        };
        let paths = paths_for_size(&geometry, 40., 80.).unwrap();
        assert!(paths[0].fill && !paths[0].stroke);
        assert!(matches!(paths[0].commands.last(), Some(PathCommand::Close)));
        let outline = &paths[1];
        assert!(outline.stroke && !outline.fill);
        assert!(outline.commands.iter().any(|segment| matches!(segment,
            PathCommand::Cubic([_, _, _, _, x, y]) if (*x - edge).abs() < 0.0001 && (*y - 0.3).abs() < 0.0001)));
        assert!(
            !outline
                .commands
                .iter()
                .any(|segment| matches!(segment, PathCommand::Close))
        );
    }
}

fn rounded_preset(name: &str) -> bool {
    matches!(
        name,
        "roundRect"
            | "round1Rect"
            | "round2SameRect"
            | "round2DiagRect"
            | "flowChartAlternateProcess"
    )
}

fn rounded_radii(name: &str, get: impl Fn(&str, i32) -> i32, short: f32) -> [f32; 4] {
    let radius = |key, default| get(key, default).clamp(0, 50_000) as f32 / 100_000. * short;
    match name {
        "roundRect" => [radius("adj", 16_667); 4],
        "flowChartAlternateProcess" => [short / 6.; 4],
        "round1Rect" => [0., radius("adj", 16_667), 0., 0.],
        "round2SameRect" => {
            let top = radius("adj1", 16_667);
            let bottom = radius("adj2", 0);
            [top, top, bottom, bottom]
        }
        _ => {
            let first = radius("adj1", 16_667);
            let second = radius("adj2", 0);
            [first, second, first, second]
        }
    }
}

fn adjustable_polygon(name: &str) -> bool {
    matches!(
        name,
        "rightArrow"
            | "stripedRightArrow"
            | "notchedRightArrow"
            | "rightArrowCallout"
            | "leftArrowCallout"
            | "upArrowCallout"
            | "downArrowCallout"
            | "leftRightArrowCallout"
            | "upDownArrowCallout"
            | "quadArrow"
            | "leftUpArrow"
            | "bentUpArrow"
            | "bentArrow"
            | "uturnArrow"
            | "swooshArrow"
            | "leftRightUpArrow"
            | "quadArrowCallout"
            | "leftArrow"
            | "upArrow"
            | "downArrow"
            | "leftRightArrow"
            | "upDownArrow"
            | "chevron"
            | "homePlate"
            | "parallelogram"
            | "trapezoid"
            | "nonIsoscelesTrapezoid"
            | "diagStripe"
            | "octagon"
            | "hexagon"
            | "snip1Rect"
            | "snip2SameRect"
            | "snip2DiagRect"
            | "snipRoundRect"
            | "plaque"
            | "plus"
            | "foldedCorner"
            | "bevel"
            | "cube"
            | "can"
            | "funnel"
            | "squareTabs"
            | "cornerTabs"
            | "plaqueTabs"
            | "noSmoking"
            | "moon"
            | "sun"
            | "teardrop"
            | "wave"
            | "doubleWave"
            | "wedgeRectCallout"
            | "wedgeRoundRectCallout"
            | "wedgeEllipseCallout"
            | "cloudCallout"
            | "mathPlus"
            | "mathMinus"
            | "mathDivide"
            | "mathEqual"
            | "mathMultiply"
            | "mathNotEqual"
            | "frame"
            | "halfFrame"
            | "corner"
            | "triangle"
            | "pentagon"
            | "heptagon"
            | "decagon"
            | "dodecagon"
            | "star4"
            | "star5"
            | "star6"
            | "star7"
            | "star8"
            | "star10"
            | "star12"
            | "star16"
            | "star24"
            | "star32"
    )
}

fn snipped_corners(name: &str, get: impl Fn(&str, i32) -> i32, short: f32) -> Option<[f32; 4]> {
    let length = |key, default| get(key, default).clamp(0, 50_000) as f32 / 100_000. * short;
    Some(match name {
        "snip1Rect" => [0., length("adj", 16_667), 0., 0.],
        "snip2SameRect" => {
            let top = length("adj1", 16_667);
            let bottom = length("adj2", 0);
            [top, top, bottom, bottom]
        }
        "snip2DiagRect" => {
            let first = length("adj1", 0);
            let second = length("adj2", 16_667);
            [first, second, first, second]
        }
        "snipRoundRect" => [length("adj1", 16_667), length("adj2", 16_667), 0., 0.],
        _ => return None,
    })
}

fn plaque_or_cross_inset(name: &str, get: impl Fn(&str, i32) -> i32, short: f32) -> f32 {
    let default = if name == "plaque" { 16_667 } else { 25_000 };
    get("adj", default).clamp(0, 50_000) as f32 / 100_000. * short
}

fn short_side_inset(adjustment: i32, short: f32) -> f32 {
    adjustment.clamp(0, 50_000) as f32 / 100_000. * short
}

fn cube_depth(adjustment: i32, w: f32, h: f32) -> [f32; 2] {
    let depth = unit_adjustment(adjustment) * w.min(h);
    [depth / w, depth / h]
}

fn cylinder_radius(adjustment: i32, w: f32, h: f32) -> f32 {
    (adjustment.max(0) as f32 / 200_000. * (w.min(h) / h)).min(0.25)
}

fn unit_adjustment(adjustment: i32) -> f32 {
    adjustment.clamp(0, 100_000) as f32 / 100_000.
}

const MATH_HALF_SPAN: f32 = 0.36745;

fn math_bar_height(name: &str, adjustment: i32, w: f32, h: f32) -> f32 {
    match name {
        "mathPlus" => adjustment.clamp(0, 73_490) as f32 / 100_000. * (w.min(h) / h),
        "mathMinus" => unit_adjustment(adjustment),
        "mathDivide" => adjustment.clamp(1_000, 36_745) as f32 / 100_000.,
        _ => adjustment.clamp(0, 36_745) as f32 / 100_000.,
    }
}

fn math_equal_gap(adjustment: i32, bar_height: f32) -> f32 {
    unit_adjustment(adjustment).min(1. - 2. * bar_height)
}

fn math_multiply_points(adjustment: i32, w: f32, h: f32) -> [[f32; 2]; 12] {
    let (w, h) = (f64::from(w), f64::from(h));
    let diagonal = w.hypot(h);
    let half_stroke = w.min(h) * f64::from(adjustment.clamp(0, 51_965)) / 200_000.;
    let x_offset = h / diagonal * half_stroke / w;
    let y_offset = w / diagonal * half_stroke / h;
    let inset = 0.240175;
    let (xa, ya) = (inset - x_offset, inset + y_offset);
    let (xb, yb) = (inset + x_offset, inset - y_offset);
    let upper = 0.5 - xb + yb;
    let left = xa + 0.5 - ya;
    [
        [xa, ya],
        [xb, yb],
        [0.5, upper],
        [1. - xb, yb],
        [1. - xa, ya],
        [1. - left, 0.5],
        [1. - xa, 1. - ya],
        [1. - xb, 1. - yb],
        [0.5, 1. - upper],
        [xb, 1. - yb],
        [xa, 1. - ya],
        [left, 0.5],
    ]
    .map(|point| point.map(|value| value as f32))
}

fn math_not_equal_bars(get: impl Fn(&str, i32) -> i32) -> [f64; 4] {
    let bar = f64::from(get("adj1", 23_520).clamp(0, 50_000)) / 100_000.;
    let half_gap = (f64::from(get("adj3", 11_760).max(0)) / 200_000.).min(0.5 - bar);
    [
        0.5 - half_gap - bar,
        0.5 - half_gap,
        0.5 + half_gap,
        0.5 + half_gap + bar,
    ]
}

fn math_not_equal_points(get: impl Fn(&str, i32) -> i32, w: f32, h: f32) -> [[f32; 2]; 20] {
    let [y1, y2, y3, y4] = math_not_equal_bars(&get);
    let (w, h) = (f64::from(w), f64::from(h));
    let angle = (f64::from(get("adj2", 6_600_000).clamp(4_200_000, 6_600_000)) / 60_000. - 90.)
        .to_radians();
    let slope = angle.tan();
    let bar = y2 - y1;
    let horizontal_stroke = bar / angle.cos() * h / w;
    let slash_left = |y: f64| 0.5 + slope * (0.5 - y) * h / w - horizontal_stroke / 2.;
    let slash_right = |y| slash_left(y) + horizontal_stroke;
    let cap_y = bar * angle.sin();
    let cap_x = bar * angle.cos() * h / w;
    let left_tip = [
        slash_left(0.)
            + if angle < 0. {
                horizontal_stroke - cap_x
            } else {
                0.
            },
        (-cap_y).max(0.),
    ];
    let right_tip = [
        slash_right(0.)
            - if angle > 0. {
                horizontal_stroke - cap_x
            } else {
                0.
            },
        cap_y.max(0.),
    ];
    let l = 0.13255;
    let r = 1. - l;
    [
        [l, y1],
        [slash_left(y1), y1],
        left_tip,
        right_tip,
        [slash_right(y1), y1],
        [r, y1],
        [r, y2],
        [slash_right(y2), y2],
        [slash_right(y3), y3],
        [r, y3],
        [r, y4],
        [slash_right(y4), y4],
        [1. - left_tip[0], 1. - left_tip[1]],
        [1. - right_tip[0], 1. - right_tip[1]],
        [slash_left(y4), y4],
        [l, y4],
        [l, y3],
        [slash_left(y3), y3],
        [slash_left(y2), y2],
        [l, y2],
    ]
    .map(|point| point.map(|value| value as f32))
}

fn pentagon_dimensions(get: impl Fn(&str, i32) -> i32) -> [f32; 4] {
    let (sin18, cos18) = 18_f32.to_radians().sin_cos();
    let (sin54, cos54) = 54_f32.to_radians().sin_cos();
    let horizontal = (get("hf", 105_146) as f32).abs() / 200_000.;
    let vertical = (get("vf", 110_557) as f32).abs() / 200_000.;
    [
        horizontal * cos18,
        horizontal * cos54,
        vertical * (1. - sin18),
        vertical * (1. + sin54),
    ]
}

fn star_diagonal_inset(adjustment: i32) -> f32 {
    0.5 - short_side_inset(adjustment, std::f32::consts::FRAC_1_SQRT_2)
}

fn star5_inner_vertices(get: impl Fn(&str, i32) -> i32) -> [f32; 5] {
    let ratio = get("adj", 19_098).clamp(0, 50_000) as f32 / 50_000.;
    let horizontal = get("hf", 105_146) as f32 / 200_000.;
    let vertical = get("vf", 110_557) as f32 / 200_000.;
    let [rx, ry] = [horizontal * ratio, vertical * ratio];
    [
        rx * 18_f32.to_radians().cos(),
        rx * 54_f32.to_radians().cos(),
        vertical - ry * 54_f32.to_radians().sin(),
        vertical + ry * 18_f32.to_radians().sin(),
        vertical + ry,
    ]
}

fn star6_radii(get: impl Fn(&str, i32) -> i32) -> [f32; 3] {
    let x = get("hf", 115_470) as f32 / 200_000.;
    let inner = get("adj", 28_868).clamp(0, 50_000) as f32 / 100_000.;
    let sin60 = 60_f32.to_radians().sin();
    [x * sin60, x * inner * 2., inner * sin60]
}

fn star8_radii(adjustment: i32) -> [f32; 2] {
    let inner = adjustment.clamp(0, 50_000) as f32 / 100_000.;
    [inner * 0.92388, inner * 0.38268]
}

fn adjusted_star_radii(name: &str, get: impl Fn(&str, i32) -> i32) -> ([f64; 2], f64) {
    let (depth, horizontal, vertical) = if name == "star7" {
        (34_601, 102_572, get("vf", 105_210))
    } else {
        (42_533, 105_146, 100_000)
    };
    (
        [
            f64::from(get("hf", horizontal)) / 200_000.,
            f64::from(vertical) / 200_000.,
        ],
        f64::from(get("adj", depth).clamp(0, 50_000)) / 50_000.,
    )
}

fn horizontal_inset(adjustment: i32, w: f32, h: f32, max: f32) -> f32 {
    (adjustment.max(0) as f32 / 100_000. * (w.min(h) / w)).min(max)
}

fn arrow_dimensions(name: &str, get: impl Fn(&str, i32) -> i32, w: f32, h: f32) -> (f32, f32) {
    let (length, cross) = if matches!(name, "upArrow" | "downArrow" | "upDownArrow") {
        (h, w)
    } else {
        (w, h)
    };
    let max_head = if matches!(name, "upArrow" | "leftRightArrow" | "upDownArrow") {
        0.5
    } else {
        1.
    };
    let head = horizontal_inset(get("adj2", 50_000), length, cross, max_head);
    let shaft = get("adj1", 50_000).clamp(0, 100_000) as f32 / 100_000.;
    (head, shaft)
}

fn moon_width(adjustment: i32) -> f64 {
    f64::from(adjustment.clamp(0, 87_500)) / 100_000.
}

#[test]
fn decagon_vertical_factor_preserves_outline_and_text_bounds_across_signs() {
    let shape = |vf| ShapeGeometry::AdjustedPreset {
        name: "decagon".into(),
        adjustments: [("vf".into(), vf)].into(),
    };
    let [left, top, right, bottom] = preset_text_rectangle(&shape(-52_573), 100., 120.).unwrap();
    assert!(left < right && top < bottom);
    assert_eq!(
        [left, top, right, bottom],
        preset_text_rectangle(&shape(52_573), 100., 120.).unwrap()
    );
    assert_eq!(
        geometry_for_size(&shape(-52_573), 100., 120.).unwrap(),
        geometry_for_size(&shape(52_573), 100., 120.).unwrap()
    );
}

#[test]
fn heptagon_text_bounds_follow_the_vertical_factor() {
    let shape = |vf| ShapeGeometry::AdjustedPreset {
        name: "heptagon".into(),
        adjustments: [("vf".into(), vf)].into(),
    };
    let full = preset_text_rectangle(&shape(105_210), 100., 120.).unwrap();
    let half = preset_text_rectangle(&shape(52_605), 100., 120.).unwrap();
    assert_eq!(half, [full[0], full[1] / 2., full[2], 1. - full[1] / 2.]);
}

#[test]
fn hexagon_vertical_factor_scales_text_rectangle_about_the_center() {
    let shape = |vf| ShapeGeometry::AdjustedPreset {
        name: "hexagon".into(),
        adjustments: [("vf".into(), vf)].into(),
    };
    let full = preset_text_rectangle(&shape(115_470), 120., 100.).unwrap();
    let half = preset_text_rectangle(&shape(57_735), 120., 100.).unwrap();
    let negative = preset_text_rectangle(&shape(-57_735), 120., 100.).unwrap();
    assert_eq!(negative, half);
    assert_eq!(
        geometry_for_size(&shape(-57_735), 120., 100.).unwrap(),
        geometry_for_size(&shape(57_735), 120., 100.).unwrap()
    );
    assert_eq!([full[0], full[2]], [half[0], half[2]]);
    assert!((half[1] - (0.5 + (full[1] - 0.5) / 2.)).abs() < 0.001);
    assert!((half[3] - (0.5 + (full[3] - 0.5) / 2.)).abs() < 0.001);
}

pub(crate) fn preset_text_rectangle(shape: &ShapeGeometry, w: f32, h: f32) -> Option<[f32; 4]> {
    if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
        return None;
    }
    let (name, adjustments) = match shape {
        ShapeGeometry::Preset(name) => (name, None),
        ShapeGeometry::AdjustedPreset { name, adjustments } => (name, Some(adjustments)),
        _ => return None,
    };
    let get = |key: &str, default| {
        adjustments
            .and_then(|values| values.get(key))
            .copied()
            .unwrap_or(default)
    };
    match name.as_str() {
        _ if brace_preset(name) => {
            let [rx, ry, _] = brace_metrics(name, get, w, h);
            let diagonal = std::f32::consts::FRAC_1_SQRT_2;
            let corner = 1. - diagonal;
            return Some(match name.as_str() {
                "leftBrace" => [1. - rx * diagonal, ry * corner, 1., 1. - ry * corner],
                "rightBrace" => [0., ry * corner, rx * diagonal, 1. - ry * corner],
                _ => [
                    rx * (1. + corner),
                    ry * (1. + corner),
                    1. - rx * (1. + corner),
                    1. - ry * corner,
                ],
            });
        }
        "bracketPair" | "leftBracket" | "rightBracket" => {
            let [rx, ry] = bracket_radii(
                name,
                adjustments.and_then(|values| values.get("adj").copied()),
                w,
                h,
            );
            let circular_inset = 1. - std::f32::consts::FRAC_1_SQRT_2;
            let inset = ry * circular_inset;
            return Some(match name.as_str() {
                "leftBracket" => [circular_inset, inset, 1., 1. - inset],
                "rightBracket" => [0., inset, 1. - circular_inset, 1. - inset],
                _ => [
                    rx * circular_inset,
                    inset,
                    1. - rx * circular_inset,
                    1. - inset,
                ],
            });
        }
        "wedgeRectCallout" => return Some([0., 0., 1., 1.]),
        "wave" | "doubleWave" => {
            let (amplitude, offset) = wave_adjustments(name, get);
            let inset = offset.abs();
            return Some([inset, 2. * amplitude, 1. - inset, 1. - 2. * amplitude]);
        }
        "squareTabs" | "cornerTabs" | "plaqueTabs" => {
            let [x, y] = tab_insets(w, h);
            return Some([x, y, 1. - x, 1. - y]);
        }
        "sun" => {
            let half = sun_radius(get("adj", 25_000)) * (23170. / 32768.);
            return Some([0.5 - half, 0.5 - half, 0.5 + half, 0.5 + half]);
        }
        "moon" => {
            let right = moon_width(get("adj", 50_000));
            let left = right * 9598. / 32768.;
            let half_height = (left * (2. - left)).sqrt() / 2.;
            return Some([
                left as f32,
                (0.5 - half_height) as f32,
                right as f32,
                (0.5 + half_height) as f32,
            ]);
        }
        "cloud" | "cloudCallout" => {
            return Some([2977., 3262., 17087., 17337.].map(|value| value / 21600.));
        }
        "wedgeRoundRectCallout" => {
            let inset = short_side_inset(get("adj3", 16_667), w.min(h)) * 0.29289;
            return Some([inset / w, inset / h, 1. - inset / w, 1. - inset / h]);
        }
        "wedgeEllipseCallout" => {
            return Some([
                ELLIPSE_TEXT_INSET,
                ELLIPSE_TEXT_INSET,
                1. - ELLIPSE_TEXT_INSET,
                1. - ELLIPSE_TEXT_INSET,
            ]);
        }
        "heart" => return Some([1. / 6., 0.25, 5. / 6., 2. / 3.]),
        "lightningBolt" => return Some([8757., 7437., 13917., 14277.].map(|value| value / 21600.)),
        "irregularSeal1" => {
            return Some([4627., 6320., 16702., 13937.].map(|value| value / 21600.));
        }
        "irregularSeal2" => {
            return Some([5372., 6382., 14640., 15935.].map(|value| value / 21600.));
        }
        "mathMultiply" => {
            let points = math_multiply_points(get("adj1", 23_520), w, h);
            return Some([points[0][0], points[1][1], points[4][0], points[7][1]]);
        }
        "mathNotEqual" => {
            let [top, _, _, bottom] = math_not_equal_bars(get);
            return Some([
                0.5 - MATH_HALF_SPAN,
                top as f32,
                0.5 + MATH_HALF_SPAN,
                bottom as f32,
            ]);
        }
        "mathPlus" | "mathMinus" | "mathDivide" | "mathEqual" => {
            let bar = math_bar_height(name, get("adj1", 23_520), w, h);
            let half_height = if name == "mathEqual" {
                bar + math_equal_gap(get("adj2", 11_760), bar) / 2.
            } else {
                bar / 2.
            };
            return Some([
                0.5 - MATH_HALF_SPAN,
                0.5 - half_height,
                0.5 + MATH_HALF_SPAN,
                0.5 + half_height,
            ]);
        }
        "cube" => {
            let [x, y] = cube_depth(get("adj", 25_000), w, h);
            return Some([0., y, 1. - x, 1.]);
        }
        "can" => {
            let radius = cylinder_radius(get("adj", 25_000), w, h);
            return Some([0., 2. * radius, 1., 1. - radius]);
        }
        "flowChartManualInput" | "flowChartPunchedCard" => return Some([0., 0.2, 1., 1.]),
        "flowChartPunchedTape" => return Some([0., 0.2, 1., 0.8]),
        "flowChartDisplay" | "flowChartOnlineStorage" => return Some([1. / 6., 0., 5. / 6., 1.]),
        "flowChartDelay" => {
            let radius = std::f32::consts::FRAC_1_SQRT_2 / 2.;
            return Some([0., 0.5 - radius, 0.5 + radius, 0.5 + radius]);
        }
        "flowChartDocument" => return Some([0., 0., 1., 17322. / 21600.]),
        "flowChartMultidocument" => {
            return Some([0., 3675. / 21600., 18595. / 21600., 20782. / 21600.]);
        }
        "flowChartMerge" | "flowChartOfflineStorage" => return Some([0.25, 0., 0.75, 0.5]),
        "flowChartExtract" => return Some([0.25, 0.5, 0.75, 1.]),
        "flowChartPredefinedProcess" => return Some([0.125, 0., 0.875, 1.]),
        "flowChartInternalStorage" => return Some([0.125, 0.125, 1., 1.]),
        "flowChartMagneticDisk" => return Some([0., 1. / 3., 1., 5. / 6.]),
        "flowChartMagneticDrum" => return Some([1. / 6., 0., 2. / 3., 1.]),
        "flowChartPreparation" | "flowChartInputOutput" | "flowChartManualOperation" => {
            return Some([0.2, 0., 0.8, 1.]);
        }
        "flowChartTerminator" => {
            return Some([
                1018. / 21600.,
                3163. / 21600.,
                20582. / 21600.,
                18437. / 21600.,
            ]);
        }
        "diamond" | "flowChartDecision" | "flowChartSort" | "flowChartCollate" => {
            return Some([0.25, 0.25, 0.75, 0.75]);
        }
        "pieWedge" => {
            let inset = 1. - std::f32::consts::FRAC_1_SQRT_2;
            return Some([inset, inset, 1., 1.]);
        }
        "ellipse"
        | "smileyFace"
        | "noSmoking"
        | "teardrop"
        | "flowChartConnector"
        | "flowChartMagneticTape"
        | "flowChartOr"
        | "flowChartSummingJunction" => {
            let a = ELLIPSE_TEXT_INSET;
            return Some([a, a, 1. - a, 1. - a]);
        }
        "flowChartOffpageConnector" => return Some([0., 0., 1., 0.8]),
        "rtTriangle" => return Some([1. / 12., 7. / 12., 7. / 12., 11. / 12.]),
        "triangle" => {
            let left = unit_adjustment(get("adj", 50_000)) / 2.;
            return Some([left, 0.5, left + 0.5, 1.]);
        }
        "pentagon" => {
            let [_, base, shoulder_y, base_y] = pentagon_dimensions(get);
            let top = shoulder_y * (54_f32.to_radians().cos() / 18_f32.to_radians().cos());
            return Some([0.5 - base, top, 0.5 + base, base_y]);
        }
        "heptagon" => {
            let x = 0.5 - (get("hf", 102_572) as f32).abs() / 200_000. * 0.78183;
            let scale = (get("vf", 105_210) as f32).abs() / 105_210.;
            let top = 105_210. / 200_000. * (1. - 0.62349);
            return Some([x, top * scale, 1. - x, 1. - top * scale]);
        }
        "decagon" => {
            let x = (1. - 36_f32.to_radians().cos()) / 2.;
            let y = 0.5 - (get("vf", 105_146) as f32).abs() / 200_000. * 36_f32.to_radians().sin();
            return Some([x, y, 1. - x, 1. - y]);
        }
        "dodecagon" => {
            let inset = 2894. / 21600.;
            return Some([inset, inset, 1. - inset, 1. - inset]);
        }
        "star4" | "star12" | "star16" | "star24" | "star32" => {
            let default = if name == "star4" { 12_500 } else { 37_500 };
            let inset = star_diagonal_inset(get("adj", default));
            return Some([inset, inset, 1. - inset, 1. - inset]);
        }
        "star5" => {
            let [dx, _, top, _, bottom] = star5_inner_vertices(get);
            return Some([0.5 - dx, top, 0.5 + dx, bottom]);
        }
        "star6" => {
            let [_, dx, dy] = star6_radii(get);
            return Some([0.5 - dx, 0.5 - dy, 0.5 + dx, 0.5 + dy]);
        }
        "star7" | "star10" => {
            let ([x, y], ratio) = adjusted_star_radii(name, get);
            let (side, top, bottom) = if name == "star7" {
                (0.78183, 0.90097, 0.62349)
            } else {
                (0.80902, 0.58779, 0.58779)
            };
            let inset = x * ratio * side;
            return Some([
                (0.5 - inset) as f32,
                (y * (1. - ratio * top)) as f32,
                (0.5 + inset) as f32,
                (y * (1. + ratio * bottom)) as f32,
            ]);
        }
        "star8" => {
            let [radius, _] = star8_radii(get("adj", 37_500));
            return Some([0.5 - radius, 0.5 - radius, 0.5 + radius, 0.5 + radius]);
        }
        "rightArrowCallout"
        | "leftArrowCallout"
        | "upArrowCallout"
        | "downArrowCallout"
        | "leftRightArrowCallout"
        | "upDownArrowCallout" => {
            let [body, ..] = arrow_callout_dimensions(name, get, w, h);
            return Some(match name.as_str() {
                "leftArrowCallout" => [1. - body, 0., 1., 1.],
                "upArrowCallout" => [0., 1. - body, 1., 1.],
                "downArrowCallout" => [0., 0., 1., body],
                "leftRightArrowCallout" => [(1. - body) / 2., 0., (1. + body) / 2., 1.],
                "upDownArrowCallout" => [0., (1. - body) / 2., 1., (1. + body) / 2.],
                _ => [0., 0., body, 1.],
            });
        }
        "bentUpArrow" => {
            let [head, shaft, _] = bent_up_arrow_dimensions(get, w.min(h));
            return Some([0., 1. - shaft / h, 1. - (head - shaft / 2.) / w, 1.]);
        }
        "leftUpArrow" => {
            let [head, shaft, length, _] = quad_arrow_dimensions(name, get, w.min(h));
            let inset = if head > 0. {
                length / w * (shaft / head)
            } else {
                0.
            };
            return Some([
                inset,
                1. - (head + shaft) / h,
                1. - head / w,
                1. - (head - shaft) / h,
            ]);
        }
        "quadArrow" | "leftRightUpArrow" => {
            let [head, shaft, length, _] = quad_arrow_dimensions(name, get, w.min(h));
            let inset = if head > 0. {
                length / w * (shaft / head)
            } else {
                0.
            };
            let center = if name == "leftRightUpArrow" {
                1. - head / h
            } else {
                0.5
            };
            return Some([inset, center - shaft / h, 1. - inset, center + shaft / h]);
        }
        "quadArrowCallout" => {
            let [_, _, _, half] = quad_arrow_dimensions(name, get, w.min(h));
            return Some([0.5 - half, 0.5 - half, 0.5 + half, 0.5 + half]);
        }
        "stripedRightArrow" => {
            let (head, shaft, stripe) = striped_arrow_dimensions(get, w, h);
            return Some([
                5. * stripe,
                (1. - shaft) / 2.,
                1. - head * shaft,
                (1. + shaft) / 2.,
            ]);
        }
        "rightArrow" | "notchedRightArrow" | "leftArrow" | "upArrow" | "downArrow"
        | "leftRightArrow" | "upDownArrow" => {
            let (head, shaft) = arrow_dimensions(name, get, w, h);
            let side = (1. - shaft) / 2.;
            let inset = head * shaft;
            return Some(match name.as_str() {
                "rightArrow" => [0., side, 1. - inset, 1. - side],
                "notchedRightArrow" => [inset, side, 1. - inset, 1. - side],
                "leftArrow" => [inset, side, 1., 1. - side],
                "leftRightArrow" => [inset, side, 1. - inset, 1. - side],
                "upArrow" | "upDownArrow" => [side, inset, 1. - side, 1. - inset],
                _ => [side, 0., 1. - side, 1. - inset],
            });
        }
        "chevron" => {
            let cut = horizontal_inset(get("adj", 50_000), w, h, 1.);
            let side = if cut < 0.5 { cut } else { 0. };
            return Some([side, 0., 1. - side, 1.]);
        }
        "homePlate" => {
            let head = horizontal_inset(get("adj", 50_000), w, h, 1.);
            return Some([0., 0., 1. - head / 2., 1.]);
        }
        "corner" => {
            return Some(if w > h {
                [
                    0.,
                    1. - horizontal_inset(get("adj1", 50_000), h, w, 1.),
                    1.,
                    1.,
                ]
            } else {
                [0., 0., horizontal_inset(get("adj2", 50_000), w, h, 1.), 1.]
            });
        }
        "parallelogram" | "trapezoid" | "hexagon" => {
            let max = if name == "parallelogram" { 1. } else { 0.5 };
            let ratio = horizontal_inset(get("adj", 25_000), w, h, max) / max;
            let inset = match name.as_str() {
                "parallelogram" => (1. + 5. * ratio) / 12.,
                "trapezoid" => ratio / 3.,
                _ if ratio <= 0.5 => (2. + 4. * ratio) / 24.,
                _ => (1. + 6. * ratio) / 24.,
            };
            let bottom = if name == "trapezoid" { 1. } else { 1. - inset };
            if name == "hexagon" {
                let vertical_scale = (get("vf", 115_470) as f32).abs() / 115_470.;
                return Some([
                    inset,
                    0.5 + (inset - 0.5) * vertical_scale,
                    1. - inset,
                    0.5 + (bottom - 0.5) * vertical_scale,
                ]);
            }
            return Some([inset, inset, 1. - inset, bottom]);
        }
        "nonIsoscelesTrapezoid" => {
            let left = horizontal_inset(get("adj1", 25_000), w, h, 0.5) * (2. / 3.);
            let right = horizontal_inset(get("adj2", 25_000), w, h, 0.5) * (2. / 3.);
            return Some([left, left.max(right), 1. - right, 1.]);
        }
        "diagStripe" => {
            let extent = (1. + unit_adjustment(get("adj", 50_000))) / 2.;
            return Some([0., 0., extent, extent]);
        }
        _ => {}
    }
    const ARC_INSET: f32 = 0.29289;
    let short = w.min(h);
    let [left, top, right, bottom] = if rounded_preset(name) {
        let [tl, tr, br, _] = rounded_radii(name, get, short).map(|radius| radius * ARC_INSET);
        match name.as_str() {
            "round1Rect" => [0., 0., tr, 0.],
            "round2SameRect" => [tl.max(br), tl, tl.max(br), br],
            _ => [tl.max(tr); 4],
        }
    } else if name == "foldedCorner" {
        [0., 0., 0., short_side_inset(get("adj", 16_667), short)]
    } else if name == "bevel" {
        [short_side_inset(get("adj", 12_500), short); 4]
    } else if name == "frame" {
        [short_side_inset(get("adj1", 12_500), short); 4]
    } else if name == "octagon" {
        [short_side_inset(get("adj", 29_289), short) / 2.; 4]
    } else if matches!(name.as_str(), "plaque" | "plus") {
        let inset = plaque_or_cross_inset(name, get, short);
        match name.as_str() {
            "plaque" => [inset * std::f32::consts::FRAC_1_SQRT_2; 4],
            _ if w > h => [0., inset, 0., inset],
            _ => [inset, 0., inset, 0.],
        }
    } else {
        let Some([tl, tr, br, _]) = snipped_corners(name, get, short) else {
            return crate::formats::standard_preset_text_rectangle(shape, w, h);
        };
        match name.as_str() {
            "snip1Rect" => [0., tr / 2., tr / 2., 0.],
            "snip2SameRect" => [tl.max(br) / 2., tl / 2., tl.max(br) / 2., br / 2.],
            "snipRoundRect" => [tl * ARC_INSET, tl * ARC_INSET, tr / 2., 0.],
            _ => [tl.max(tr) / 2.; 4],
        }
    };
    Some([left / w, top / h, 1. - right / w, 1. - bottom / h])
}

fn tab_insets(w: f32, h: f32) -> [f32; 2] {
    let side = f64::from(w).hypot(f64::from(h)) / 20.;
    [(side / f64::from(w)) as f32, (side / f64::from(h)) as f32]
}

fn sun_radius(adjustment: i32) -> f32 {
    (50_000 - adjustment.clamp(12_500, 46_875)) as f32 / 100_000.
}

fn wave_adjustments(name: &str, get: impl Fn(&str, i32) -> i32) -> (f32, f32) {
    let (default, max) = if name == "doubleWave" {
        (6_250, 12_500)
    } else {
        (12_500, 20_000)
    };
    (
        get("adj1", default).clamp(0, max) as f32 / 100_000.,
        get("adj2", 0).clamp(-10_000, 10_000) as f32 / 50_000.,
    )
}

fn striped_arrow_dimensions(get: impl Fn(&str, i32) -> i32, w: f32, h: f32) -> (f32, f32, f32) {
    (
        horizontal_inset(get("adj2", 50_000), w, h, 27. / 32.),
        get("adj1", 50_000).clamp(0, 100_000) as f32 / 100_000.,
        w.min(h) / w / 32.,
    )
}

fn arrow_callout_dimensions(
    name: &str,
    get: impl Fn(&str, i32) -> i32,
    w: f32,
    h: f32,
) -> [f32; 4] {
    let (w, h) = if matches!(
        name,
        "upArrowCallout" | "downArrowCallout" | "upDownArrowCallout"
    ) {
        (h, w)
    } else {
        (w, h)
    };
    let head_half = horizontal_inset(get("adj2", 25_000), h, w, 0.5);
    let shaft_half = horizontal_inset(get("adj1", 25_000), h, w, 2. * head_half) / 2.;
    let (heads, default_body) = if matches!(name, "leftRightArrowCallout" | "upDownArrowCallout") {
        (2., 48_123)
    } else {
        (1., 64_977)
    };
    let head_length = horizontal_inset(get("adj3", 25_000), w, h, 1. / heads);
    let neck = 1. - head_length;
    let body = (get("adj4", default_body).max(0) as f32 / 100_000.).min(1. - heads * head_length);
    [body, neck, head_half, shaft_half]
}

fn bent_up_arrow_dimensions(get: impl Fn(&str, i32) -> i32, short: f32) -> [f32; 3] {
    ["adj2", "adj1", "adj3"]
        .map(|key| get(key, 25_000).clamp(0, 50_000) as f32 * (short / 100_000.))
}

fn quad_arrow_dimensions(name: &str, get: impl Fn(&str, i32) -> i32, short: f32) -> [f32; 4] {
    let default = match name {
        "quadArrowCallout" => 18_515,
        "leftUpArrow" | "leftRightUpArrow" => 25_000,
        _ => 22_500,
    };
    let head = get("adj2", default).clamp(0, 50_000);
    let shaft = get("adj1", default).clamp(0, 2 * head);
    let max_length = (50_000 - head) * if name == "leftUpArrow" { 2 } else { 1 };
    let length = get("adj3", default).clamp(0, max_length);
    let body = if name == "quadArrowCallout" {
        get("adj4", 48_123).clamp(shaft, 100_000 - 2 * length)
    } else {
        0
    };
    let scale = short / 100_000.;
    [
        head as f32 * scale,
        shaft as f32 * scale / 2.,
        length as f32 * scale,
        body as f32 / 200_000.,
    ]
}

fn adjusted_polygon(
    name: &str,
    get: impl Fn(&str, i32) -> i32,
    w: f32,
    h: f32,
) -> Vec<PathCommand> {
    let short = w.min(h);
    let fraction = |key, default| get(key, default) as f32 / 100_000.;
    let inset = |default, max| horizontal_inset(get("adj", default), w, h, max);
    match name {
        "swooshArrow" => {
            use PathCommand::{Close, Line, Move, Quad};
            let shaft = get("adj1", 25_000).clamp(1, 75_000) as f32 / 100_000.;
            let head = horizontal_inset(get("adj2", 16_667), w, h, 0.7);
            let tangent = (std::f32::consts::FRAC_PI_2 / 14.).tan();
            let rise = short / 8.;
            let flare = rise / w * tangent;
            let upper = [1. - head, rise / h];
            let lower = [upper[0] + shaft * (h / w) * tangent, upper[1] + shaft];
            let corner = [lower[0] + flare, lower[1] + rise / h];
            vec![
                Move([0., 1.]),
                Quad([1. / 6., 1. / 3., upper[0], upper[1]]),
                Line([upper[0] - flare, 0.]),
                Line([1., corner[1] / 2. - 0.05]),
                Line(corner),
                Line(lower),
                Quad([0.25, lower[1] + 1. / 12., 0., 1.]),
                Close,
            ]
        }
        "uturnArrow" => {
            use PathCommand::{Close, Line, Move};
            use std::f64::consts::FRAC_PI_2;
            let scale = short / 100_000.;
            let head = get("adj2", 25_000).clamp(0, 25_000);
            let shaft = get("adj1", 25_000).clamp(0, 2 * head) as f32 * scale;
            let head = head as f32 * scale;
            let length = (get("adj3", 25_000).max(0) as f32 * scale).min(h - shaft);
            let tip =
                (h * (get("adj5", 75_000) as f32 / 100_000.)).clamp((length + shaft).min(h), h);
            let neck = tip - length;
            let right = w - head + shaft / 2.;
            let inner_right = right - shaft;
            let radius = (get("adj4", 43_750).max(0) as f32 * scale).min((right / 2.).min(neck));
            let inner = (radius - shaft).max(0.);
            let mut path = vec![Move([0., 1.]), Line([0., radius / h])];
            if radius > 0. {
                ellipse_arc(
                    &mut path,
                    [radius / w, radius / h],
                    [radius / w, radius / h],
                    2. * FRAC_PI_2,
                    FRAC_PI_2,
                );
                path.push(Line([(right - radius) / w, 0.]));
                ellipse_arc(
                    &mut path,
                    [(right - radius) / w, radius / h],
                    [radius / w, radius / h],
                    3. * FRAC_PI_2,
                    FRAC_PI_2,
                );
            } else {
                path.push(Line([right / w, 0.]));
            }
            path.extend([
                Line([right / w, neck / h]),
                Line([1., neck / h]),
                Line([1. - head / w, tip / h]),
                Line([1. - 2. * head / w, neck / h]),
                Line([inner_right / w, neck / h]),
                Line([inner_right / w, (shaft + inner) / h]),
            ]);
            if inner > 0. {
                ellipse_arc(
                    &mut path,
                    [(inner_right - inner) / w, radius / h],
                    [inner / w, inner / h],
                    0.,
                    -FRAC_PI_2,
                );
            }
            path.push(Line([(shaft + inner) / w, shaft / h]));
            if inner > 0. {
                ellipse_arc(
                    &mut path,
                    [radius / w, radius / h],
                    [inner / w, inner / h],
                    3. * FRAC_PI_2,
                    -FRAC_PI_2,
                );
            }
            path.extend([Line([shaft / w, 1.]), Close]);
            path
        }
        "bentArrow" => {
            use PathCommand::{Close, Line, Move};
            use std::f64::consts::{FRAC_PI_2, PI};
            let head = get("adj2", 25_000).clamp(0, 50_000);
            let scale = short / 100_000.;
            let shaft = get("adj1", 25_000).clamp(0, 2 * head) as f32 * scale;
            let head = head as f32 * scale;
            let top = head - shaft / 2.;
            let neck = w - get("adj3", 25_000).clamp(0, 50_000) as f32 * scale;
            let radius = (get("adj4", 43_750).max(0) as f32 * scale).min(neck.min(h - top));
            let inner = (radius - shaft).max(0.);
            let shaft_bottom = top + shaft;
            let mut path = vec![Move([0., 1.]), Line([0., (top + radius) / h])];
            if radius > 0. {
                ellipse_arc(
                    &mut path,
                    [radius / w, (top + radius) / h],
                    [radius / w, radius / h],
                    PI,
                    FRAC_PI_2,
                );
            }
            path.extend([
                Line([neck / w, top / h]),
                Line([neck / w, 0.]),
                Line([1., head / h]),
                Line([neck / w, (shaft_bottom + top) / h]),
                Line([neck / w, shaft_bottom / h]),
                Line([(shaft + inner) / w, shaft_bottom / h]),
            ]);
            if inner > 0. {
                ellipse_arc(
                    &mut path,
                    [(shaft + inner) / w, (shaft_bottom + inner) / h],
                    [inner / w, inner / h],
                    3. * FRAC_PI_2,
                    -FRAC_PI_2,
                );
            }
            path.extend([Line([shaft / w, 1.]), Close]);
            path
        }
        "bentUpArrow" => {
            let [head, shaft, length] = bent_up_arrow_dimensions(get, short);
            let center = 1. - head / w;
            let half_shaft = shaft / w / 2.;
            let elbow = 1. - shaft / h;
            let neck = length / h;
            polygon(&[
                [0., elbow],
                [center - half_shaft, elbow],
                [center - half_shaft, neck],
                [1. - 2. * head / w, neck],
                [center, 0.],
                [1., neck],
                [center + half_shaft, neck],
                [center + half_shaft, 1.],
                [0., 1.],
            ])
        }
        "leftRightUpArrow" => {
            let [head, shaft, length, _] = quad_arrow_dimensions(name, get, short);
            let [hx, hy] = [head / w, head / h];
            let [sx, sy] = [shaft / w, shaft / h];
            let [lx, ly] = [length / w, length / h];
            let center = 1. - hy;
            let top = center - sy;
            let bottom = center + sy;
            polygon(&[
                [0., center],
                [lx, center - hy],
                [lx, top],
                [0.5 - sx, top],
                [0.5 - sx, ly],
                [0.5 - hx, ly],
                [0.5, 0.],
                [0.5 + hx, ly],
                [0.5 + sx, ly],
                [0.5 + sx, top],
                [1. - lx, top],
                [1. - lx, center - hy],
                [1., center],
                [1. - lx, 1.],
                [1. - lx, bottom],
                [lx, bottom],
                [lx, 1.],
            ])
        }
        "leftUpArrow" => {
            let [head, shaft, length, _] = quad_arrow_dimensions(name, get, short);
            let [hx, hy] = [head / w, head / h];
            let [sx, sy] = [shaft / w, shaft / h];
            let [lx, ly] = [length / w, length / h];
            let [x, y] = [1. - hx, 1. - hy];
            polygon(&[
                [0., y],
                [lx, y - hy],
                [lx, y - sy],
                [x - sx, y - sy],
                [x - sx, ly],
                [x - hx, ly],
                [x, 0.],
                [1., ly],
                [x + sx, ly],
                [x + sx, y + sy],
                [lx, y + sy],
                [lx, 1.],
            ])
        }
        "quadArrow" | "quadArrowCallout" => {
            let [head, shaft, length, body] = quad_arrow_dimensions(name, get, short);
            let [hx, hy] = [head / w, head / h];
            let [sx, sy] = [shaft / w, shaft / h];
            let [lx, ly] = [length / w, length / h];
            let [bx, by] = if name == "quadArrowCallout" {
                [body; 2]
            } else {
                [sx, sy]
            };
            let upper = [
                [0., 0.5],
                [lx, 0.5 - hy],
                [lx, 0.5 - sy],
                [0.5 - bx, 0.5 - sy],
                [0.5 - bx, 0.5 - by],
                [0.5 - sx, 0.5 - by],
                [0.5 - sx, ly],
                [0.5 - hx, ly],
                [0.5, 0.],
                [0.5 + hx, ly],
                [0.5 + sx, ly],
                [0.5 + sx, 0.5 - by],
                [0.5 + bx, 0.5 - by],
                [0.5 + bx, 0.5 - sy],
                [1. - lx, 0.5 - sy],
                [1. - lx, 0.5 - hy],
            ];
            let mut points: Vec<_> = upper
                .into_iter()
                .chain([[1., 0.5]])
                .chain(upper.into_iter().skip(1).rev().map(|[x, y]| [x, 1. - y]))
                .collect();
            points.dedup();
            polygon(&points)
        }
        "leftRightArrowCallout" | "upDownArrowCallout" => {
            let [body, neck, head, shaft] = arrow_callout_dimensions(name, get, w, h);
            let [left, right] = [(1. - body) / 2., (1. + body) / 2.];
            let upper = [
                [0., 0.5],
                [1. - neck, 0.5 - head],
                [1. - neck, 0.5 - shaft],
                [left, 0.5 - shaft],
                [left, 0.],
                [right, 0.],
                [right, 0.5 - shaft],
                [neck, 0.5 - shaft],
                [neck, 0.5 - head],
            ];
            let points: Vec<_> = upper
                .into_iter()
                .chain([[1., 0.5]])
                .chain(upper.into_iter().skip(1).rev().map(|[x, y]| [x, 1. - y]))
                .map(|[x, y]| {
                    if name == "upDownArrowCallout" {
                        [y, x]
                    } else {
                        [x, y]
                    }
                })
                .collect();
            polygon(&points)
        }
        "rightArrowCallout" | "leftArrowCallout" | "upArrowCallout" | "downArrowCallout" => {
            let [body, neck, head, shaft] = arrow_callout_dimensions(name, get, w, h);
            let points = [
                [0., 0.],
                [body, 0.],
                [body, 0.5 - shaft],
                [neck, 0.5 - shaft],
                [neck, 0.5 - head],
                [1., 0.5],
                [neck, 0.5 + head],
                [neck, 0.5 + shaft],
                [body, 0.5 + shaft],
                [body, 1.],
                [0., 1.],
            ]
            .map(|[x, y]| match name {
                "leftArrowCallout" => [1. - x, y],
                "upArrowCallout" => [y, 1. - x],
                "downArrowCallout" => [y, x],
                _ => [x, y],
            });
            polygon(&points)
        }
        "stripedRightArrow" => {
            let (head, shaft, stripe) = striped_arrow_dimensions(get, w, h);
            let [top, bottom] = [(1. - shaft) / 2., (1. + shaft) / 2.];
            let neck = 1. - head;
            let mut path = polygon(&[[0., top], [stripe, top], [stripe, bottom], [0., bottom]]);
            path.extend(polygon(&[
                [2. * stripe, top],
                [4. * stripe, top],
                [4. * stripe, bottom],
                [2. * stripe, bottom],
            ]));
            path.extend(polygon(&[
                [5. * stripe, top],
                [neck, top],
                [neck, 0.],
                [1., 0.5],
                [neck, 1.],
                [neck, bottom],
                [5. * stripe, bottom],
            ]));
            path
        }
        "sun" => {
            use PathCommand::{Close, Move};
            use std::f64::consts::{PI, TAU};
            let radius = sun_radius(get("adj", 25_000));
            let axial_base = 0.75 * (0.5 - radius * (30274. / 32768.));
            let diagonal_base = 0.75 * (0.5 - radius * (12540. / 32768.));
            let axial = [
                [0.5, 0.],
                [1. - diagonal_base - 0.125, axial_base],
                [diagonal_base + 0.125, axial_base],
            ];
            let diagonal = [
                [3163. / 21600., 3163. / 21600.],
                [diagonal_base + 0.03662, axial_base + 0.03662],
                [axial_base + 0.03662, diagonal_base + 0.03662],
            ];
            let mut path = Vec::new();
            for mut rays in [axial, diagonal] {
                for _ in 0..4 {
                    path.extend(polygon(&rays));
                    rays = rays.map(|[x, y]| [1. - y, x]);
                }
            }
            path.push(Move([0.5 - radius, 0.5]));
            ellipse_arc(&mut path, [0.5; 2], [radius; 2], PI, TAU);
            path.push(Close);
            path
        }
        "wave" | "doubleWave" => {
            use PathCommand::{Close, Cubic, Line, Move};
            let (top, offset) = wave_adjustments(name, get);
            let bottom = 1. - top;
            let control_height = top * 10. / 3.;
            let upper_left = (-offset).max(0.);
            let lower_left = offset.max(0.);
            let span = 1. - offset.abs();
            let cycles = if name == "doubleWave" { 2 } else { 1 };
            let step = span / cycles as f32;
            let segment =
                |x, y, dx, dy| Cubic([x + dx / 3., y - dy, x + 2. * dx / 3., y + dy, x + dx, y]);
            let mut path = vec![Move([upper_left, top])];
            for index in 0..cycles {
                path.push(segment(
                    upper_left + step * index as f32,
                    top,
                    step,
                    control_height,
                ));
            }
            let lower_right = lower_left + span;
            path.push(Line([lower_right, bottom]));
            for index in 0..cycles {
                path.push(segment(
                    lower_right - step * index as f32,
                    bottom,
                    -step,
                    -control_height,
                ));
            }
            path.push(Close);
            path
        }
        "plaqueTabs" => {
            use PathCommand::{Close, Line, Move};
            use std::f64::consts::FRAC_PI_2;
            let [x, y] = tab_insets(w, h);
            let mut path = Vec::new();
            for (corner, tangent, quadrant) in [
                ([0., 0.], [x, 0.], 0.),
                ([1., 0.], [1., y], 1.),
                ([1., 1.], [1. - x, 1.], 2.),
                ([0., 1.], [0., 1. - y], 3.),
            ] {
                path.extend([Move(corner), Line(tangent)]);
                ellipse_arc(&mut path, corner, [x, y], quadrant * FRAC_PI_2, FRAC_PI_2);
                path.push(Close);
            }
            path
        }
        "squareTabs" | "cornerTabs" => {
            let [x, y] = tab_insets(w, h);
            let vertices: &[[f32; 2]] = if name == "cornerTabs" {
                &[[0., 0.], [x, 0.], [0., y]]
            } else {
                &[[0., 0.], [x, 0.], [x, y], [0., y]]
            };
            [false, true]
                .into_iter()
                .flat_map(|right| {
                    [false, true].into_iter().flat_map(move |bottom| {
                        let points: Vec<_> = vertices
                            .iter()
                            .map(|&[x, y]| {
                                [
                                    if right { 1. - x } else { x },
                                    if bottom { 1. - y } else { y },
                                ]
                            })
                            .collect();
                        polygon(&points)
                    })
                })
                .collect()
        }
        "noSmoking" => {
            use PathCommand::{Close, Move};
            use std::f64::consts::{PI, TAU};
            let thickness =
                f64::from(short) * f64::from(get("adj", 18_750).clamp(0, 50_000)) / 100_000.;
            let [w, h] = [f64::from(w), f64::from(h)];
            let [rx, ry] = [w / 2. - thickness, h / 2. - thickness];
            let mut path = vec![Move([0., 0.5])];
            ellipse_arc(&mut path, [0.5; 2], [0.5; 2], PI, TAU);
            path.push(Close);
            if rx > 0. && ry > 0. {
                let diagonal = h.atan2(w);
                let distance = rx * ry / (ry * diagonal.cos()).hypot(rx * diagonal.sin());
                let offset = (thickness / 2.).atan2(distance);
                let to_drawing_angle = |radians: f64| radians.to_degrees() * 60_000.;
                let radii = [(rx / w) as f32, (ry / h) as f32];
                // Reverse the inner arcs so the two cutouts subtract from the outer ellipse.
                for direction in [diagonal, diagonal + PI] {
                    let (start, sweep) = ellipse_ray_angles(
                        [rx, ry],
                        to_drawing_angle(direction - offset),
                        to_drawing_angle(2. * offset - PI),
                    );
                    path.push(Move([
                        0.5 + radii[0] * start.cos() as f32,
                        0.5 + radii[1] * start.sin() as f32,
                    ]));
                    ellipse_arc(&mut path, [0.5; 2], radii, start, sweep);
                    path.push(Close);
                }
            }
            path
        }
        "funnel" => {
            use PathCommand::{Close, Line, Move};
            use std::f64::consts::{PI, TAU};
            let angle = 8_f64.to_radians();
            let [x, y] = [angle.cos() as f32, angle.sin() as f32];
            let mut path = vec![Move([0.5 - x / 2., (1. + y) / 4.])];
            ellipse_arc(
                &mut path,
                [0.5, 0.25],
                [0.5, 0.25],
                PI - angle,
                PI + 2. * angle,
            );
            path.push(Line([0.5 + x / 8., (15. + y) / 16.]));
            ellipse_arc(
                &mut path,
                [0.5, 15. / 16.],
                [0.125, 0.0625],
                angle,
                PI - 2. * angle,
            );
            path.push(Close);
            let rim = short / 20.;
            let opening = [0.5 - rim / w, 0.25 - rim / h];
            path.push(Move([0.5 - opening[0], 0.25]));
            ellipse_arc(&mut path, [0.5, 0.25], opening, PI, -TAU);
            path.push(Close);
            path
        }
        "teardrop" => {
            use PathCommand::{Close, Move, Quad};
            use std::f64::consts::{FRAC_PI_2, PI};
            let tip = get("adj", 100_000).clamp(0, 200_000) as f32 / 200_000.;
            let mut path = vec![Move([0., 0.5])];
            ellipse_arc(&mut path, [0.5; 2], [0.5; 2], PI, FRAC_PI_2);
            path.extend([
                Quad([0.5 + tip / 2., 0., 0.5 + tip, 0.5 - tip]),
                Quad([1., 0.5 - tip / 2., 1., 0.5]),
            ]);
            ellipse_arc(&mut path, [0.5; 2], [0.5; 2], 0., PI);
            path.push(Close);
            path
        }
        "moon" => {
            use std::f64::consts::{FRAC_PI_2, PI, TAU};
            let thickness = moon_width(get("adj", 50_000));
            let remaining = 1. - thickness;
            let inner_radius = (remaining + 1. / remaining) / 2.;
            let inner_center = thickness + inner_radius;
            let start = (-1_f64).atan2(1. - inner_center);
            let sweep = -2. * start - TAU;
            let mut path = vec![PathCommand::Move([1., 1.])];
            ellipse_arc(&mut path, [1., 0.5], [1., 0.5], FRAC_PI_2, PI);
            ellipse_arc(
                &mut path,
                [inner_center as f32, 0.5],
                [inner_radius as f32, (inner_radius / 2.) as f32],
                start,
                sweep,
            );
            path.push(PathCommand::Close);
            path
        }
        "cloudCallout" => {
            let mut path = cloud_outline();
            let offset = [fraction("adj1", -20_833), fraction("adj2", 62_500)];
            let radial = offset[0].hypot(offset[1]);
            if radial == 0. {
                return path;
            }
            let delta = offset.map(|value| value * (0.5 / radial - 1.));
            let short = w.min(h);
            let distance = (delta[0] * w).hypot(delta[1] * h) / short;
            let step = (distance - 6600. / 21600.) / 3.;
            for (radius, shift) in [
                (600. / 21600., 0.),
                (1200. / 21600., step + 1800. / 21600.),
                (1800. / 21600., 2. * step + 4800. / 21600.),
            ] {
                let ratio = if distance > 0. { shift / distance } else { 0. };
                let center = [
                    0.5 + offset[0] + ratio * delta[0],
                    0.5 + offset[1] + ratio * delta[1],
                ];
                let radii = [radius * (short / w), radius * (short / h)];
                path.push(PathCommand::Move([center[0] + radii[0], center[1]]));
                ellipse_arc(&mut path, center, radii, 0., std::f64::consts::TAU);
                path.push(PathCommand::Close);
            }
            path
        }
        "wedgeEllipseCallout" => {
            use std::f64::consts::TAU;
            let dx = fraction("adj1", -20_833);
            let dy = fraction("adj2", 62_500);
            let direction = f64::from(dy).atan2(f64::from(dx));
            let half_gap = 11_f64.to_radians();
            let start = direction + half_gap;
            let mut path = vec![
                PathCommand::Move([0.5 + dx, 0.5 + dy]),
                PathCommand::Line([
                    0.5 + 0.5 * start.cos() as f32,
                    0.5 + 0.5 * start.sin() as f32,
                ]),
            ];
            ellipse_arc(
                &mut path,
                [0.5, 0.5],
                [0.5, 0.5],
                start,
                TAU - 2. * half_gap,
            );
            path.push(PathCommand::Close);
            path
        }
        "wedgeRectCallout" | "wedgeRoundRectCallout" => {
            use PathCommand::{Close, Line, Move};
            use std::f64::consts::{FRAC_PI_2, PI};
            let dx = fraction("adj1", -20_833);
            let dy = fraction("adj2", 62_500);
            let tip = [0.5 + dx, 0.5 + dy];
            let base = |offset: f32| {
                if offset > 0. {
                    [7. / 12., 10. / 12.]
                } else {
                    [2. / 12., 5. / 12.]
                }
            };
            let [x1, x2] = base(dx);
            let [y1, y2] = base(dy);
            let vertical = dy.abs() > dx.abs();
            let radius = if name == "wedgeRoundRectCallout" {
                short_side_inset(get("adj3", 16_667), short)
            } else {
                0.
            };
            let [rx, ry] = [radius / w, radius / h];
            let mut points = vec![Move([0., ry])];
            let corner = |path: &mut Vec<_>, center, angle| {
                if radius > 0. {
                    ellipse_arc(path, center, [rx, ry], angle, FRAC_PI_2);
                }
            };
            corner(&mut points, [rx, ry], PI);
            if vertical && dy <= 0. {
                points.extend([Line([x1, 0.]), Line(tip), Line([x2, 0.])]);
            }
            points.push(Line([1. - rx, 0.]));
            corner(&mut points, [1. - rx, ry], -FRAC_PI_2);
            if !vertical && dx > 0. {
                points.extend([Line([1., y1]), Line(tip), Line([1., y2])]);
            }
            points.push(Line([1., 1. - ry]));
            corner(&mut points, [1. - rx, 1. - ry], 0.);
            if vertical && dy > 0. {
                points.extend([Line([x2, 1.]), Line(tip), Line([x1, 1.])]);
            }
            points.push(Line([rx, 1.]));
            corner(&mut points, [rx, 1. - ry], FRAC_PI_2);
            if !vertical && dx <= 0. {
                points.extend([Line([0., y2]), Line(tip), Line([0., y1])]);
            }
            points.push(Close);
            points
        }
        "can" => {
            use std::f64::consts::PI;
            let radius = cylinder_radius(get("adj", 25_000), w, h);
            if radius == 0. {
                return polygon(&[[0., 0.], [1., 0.], [1., 1.], [0., 1.]]);
            }
            let mut path = vec![PathCommand::Move([0., radius])];
            ellipse_arc(&mut path, [0.5, radius], [0.5, radius], PI, -PI);
            path.push(PathCommand::Line([1., 1. - radius]));
            ellipse_arc(&mut path, [0.5, 1. - radius], [0.5, radius], 0., PI);
            path.push(PathCommand::Close);
            path
        }
        "mathMultiply" => polygon(&math_multiply_points(get("adj1", 23_520), w, h)),
        "mathNotEqual" => polygon(&math_not_equal_points(get, w, h)),
        "mathPlus" | "mathMinus" | "mathDivide" | "mathEqual" => {
            let bar = math_bar_height(name, get("adj1", 23_520), w, h);
            let [l, r] = [0.5 - MATH_HALF_SPAN, 0.5 + MATH_HALF_SPAN];
            let [top, bottom] = [0.5 - bar / 2., 0.5 + bar / 2.];
            let rectangle = |t, b| polygon(&[[l, t], [r, t], [r, b], [l, b]]);
            match name {
                "mathPlus" => {
                    let half =
                        get("adj1", 23_520).clamp(0, 73_490) as f32 / 200_000. * (w.min(h) / w);
                    let [inner_l, inner_r] = [0.5 - half, 0.5 + half];
                    polygon(&[
                        [l, top],
                        [inner_l, top],
                        [inner_l, l],
                        [inner_r, l],
                        [inner_r, top],
                        [r, top],
                        [r, bottom],
                        [inner_r, bottom],
                        [inner_r, r],
                        [inner_l, r],
                        [inner_l, bottom],
                        [l, bottom],
                    ])
                }
                "mathEqual" => {
                    let half_gap = math_equal_gap(get("adj2", 11_760), bar) / 2.;
                    let mut path = rectangle(0.5 - half_gap - bar, 0.5 - half_gap);
                    path.extend(rectangle(0.5 + half_gap, 0.5 + half_gap + bar));
                    path
                }
                "mathDivide" => {
                    use std::f64::consts::{FRAC_PI_2, TAU};
                    let limit = ((2. * MATH_HALF_SPAN - bar) / 4.).min(MATH_HALF_SPAN * (w / h));
                    let radius = (get("adj3", 11_760).max(1_000) as f32 / 100_000.).min(limit);
                    let gap = unit_adjustment(get("adj2", 5_880))
                        .min(2. * MATH_HALF_SPAN - bar - 4. * radius);
                    let mut path = Vec::new();
                    for (center, angle) in [
                        (top - gap - radius, -FRAC_PI_2),
                        (bottom + gap + radius, FRAC_PI_2),
                    ] {
                        path.push(PathCommand::Move([
                            0.5,
                            center + radius * angle.sin() as f32,
                        ]));
                        let radius_x = (f64::from(radius) * f64::from(h) / f64::from(w)) as f32;
                        ellipse_arc(&mut path, [0.5, center], [radius_x, radius], angle, TAU);
                        path.push(PathCommand::Close);
                    }
                    path.extend(rectangle(top, bottom));
                    path
                }
                _ => rectangle(top, bottom),
            }
        }
        "bevel" => polygon(&[[0., 0.], [1., 0.], [1., 1.], [0., 1.]]),
        "cube" => {
            let [x, y] = cube_depth(get("adj", 25_000), w, h);
            if x == 0. || y == 0. {
                return polygon(&[[0., 0.], [1., 0.], [1., 1.], [0., 1.]]);
            }
            polygon(&[
                [0., y],
                [x, 0.],
                [1., 0.],
                [1., 1. - y],
                [1. - x, 1.],
                [0., 1.],
            ])
        }
        "triangle" => polygon(&[
            [unit_adjustment(get("adj", 50_000)), 0.],
            [1., 1.],
            [0., 1.],
        ]),
        "nonIsoscelesTrapezoid" => {
            let left = horizontal_inset(get("adj1", 25_000), w, h, 0.5);
            let right = horizontal_inset(get("adj2", 25_000), w, h, 0.5);
            polygon(&[[0., 1.], [left, 0.], [1. - right, 0.], [1., 1.]])
        }
        "diagStripe" => {
            let cut = unit_adjustment(get("adj", 50_000));
            polygon(&[[0., cut], [cut, 0.], [1., 0.], [0., 1.]])
        }
        "pentagon" => {
            let [shoulder, base, shoulder_y, base_y] = pentagon_dimensions(get);
            polygon(&[
                [0.5 - shoulder, shoulder_y],
                [0.5, 0.],
                [0.5 + shoulder, shoulder_y],
                [0.5 + base, base_y],
                [0.5 - base, base_y],
            ])
        }
        "heptagon" | "decagon" => {
            let (count, start, rx, ry, center_y) = if name == "heptagon" {
                let rx = f64::from(get("hf", 102_572)).abs() / 200_000.;
                let ry = f64::from(get("vf", 105_210)).abs() / 200_000.;
                (7, -2, rx, ry, ry)
            } else {
                (
                    10,
                    0,
                    0.5,
                    f64::from(get("vf", 105_146)).abs() / 200_000.,
                    0.5,
                )
            };
            let step = std::f64::consts::TAU / f64::from(count);
            let points: Vec<_> = (start..start + count)
                .map(|index| {
                    let (sin, cos) = (f64::from(index) * step).sin_cos();
                    if name == "decagon" {
                        [(0.5 - rx * cos) as f32, (center_y - ry * sin) as f32]
                    } else {
                        [(0.5 + rx * sin) as f32, (center_y - ry * cos) as f32]
                    }
                })
                .collect();
            polygon(&points)
        }
        "dodecagon" => {
            let a = 2894. / 21600.;
            let b = 7906. / 21600.;
            polygon(&[
                [0., b],
                [a, a],
                [b, 0.],
                [1. - b, 0.],
                [1. - a, a],
                [1., b],
                [1., 1. - b],
                [1. - a, 1. - a],
                [1. - b, 1.],
                [b, 1.],
                [a, 1. - a],
                [0., 1. - b],
            ])
        }
        "star7" | "star10" => {
            let count = if name == "star7" { 7 } else { 10 };
            let ([rx, ry], ratio) = adjusted_star_radii(name, get);
            let step = std::f64::consts::PI / f64::from(count);
            let points: Vec<_> = (0..count * 2)
                .map(|index| {
                    let (sin, cos) = (f64::from(index) * step).sin_cos();
                    let scale = if index % 2 == 0 { 1. } else { ratio };
                    [
                        (0.5 + rx * scale * sin) as f32,
                        (ry * (1. - scale * cos)) as f32,
                    ]
                })
                .collect();
            polygon(&points)
        }
        "star12" | "star16" | "star24" | "star32" => {
            let count = match name {
                "star12" => 12,
                "star16" => 16,
                "star24" => 24,
                _ => 32,
            };
            let inner = get("adj", 37_500).clamp(0, 50_000) as f64 / 100_000.;
            let step = std::f64::consts::PI / f64::from(count);
            let points: Vec<_> = (0..count * 2)
                .map(|index| {
                    let (sin, cos) = (f64::from(index) * step).sin_cos();
                    let radius = if index % 2 == 0 { 0.5 } else { inner };
                    [(0.5 - radius * cos) as f32, (0.5 - radius * sin) as f32]
                })
                .collect();
            polygon(&points)
        }
        "star4" => {
            let a = star_diagonal_inset(get("adj", 12_500));
            let b = 1. - a;
            polygon(&[
                [0., 0.5],
                [a, a],
                [0.5, 0.],
                [b, a],
                [1., 0.5],
                [b, b],
                [0.5, 1.],
                [a, b],
            ])
        }
        "star5" => {
            let [shoulder, base, shoulder_y, base_y] = pentagon_dimensions(&get);
            let [side_dx, top_dx, top_y, middle_y, bottom_y] = star5_inner_vertices(get);
            polygon(&[
                [0.5 - shoulder, shoulder_y],
                [0.5 - top_dx, top_y],
                [0.5, 0.],
                [0.5 + top_dx, top_y],
                [0.5 + shoulder, shoulder_y],
                [0.5 + side_dx, middle_y],
                [0.5 + base, base_y],
                [0.5, bottom_y],
                [0.5 - base, base_y],
                [0.5 - side_dx, middle_y],
            ])
        }
        "star6" => {
            let [outer, dx, dy] = star6_radii(get);
            polygon(&[
                [0.5 - outer, 0.25],
                [0.5 - dx / 2., 0.5 - dy],
                [0.5, 0.],
                [0.5 + dx / 2., 0.5 - dy],
                [0.5 + outer, 0.25],
                [0.5 + dx, 0.5],
                [0.5 + outer, 0.75],
                [0.5 + dx / 2., 0.5 + dy],
                [0.5, 1.],
                [0.5 - dx / 2., 0.5 + dy],
                [0.5 - outer, 0.75],
                [0.5 - dx, 0.5],
            ])
        }
        "star8" => {
            let [a, b] = star8_radii(get("adj", 37_500));
            let outer = std::f32::consts::FRAC_1_SQRT_2 / 2.;
            polygon(&[
                [0., 0.5],
                [0.5 - a, 0.5 - b],
                [0.5 - outer, 0.5 - outer],
                [0.5 - b, 0.5 - a],
                [0.5, 0.],
                [0.5 + b, 0.5 - a],
                [0.5 + outer, 0.5 - outer],
                [0.5 + a, 0.5 - b],
                [1., 0.5],
                [0.5 + a, 0.5 + b],
                [0.5 + outer, 0.5 + outer],
                [0.5 + b, 0.5 + a],
                [0.5, 1.],
                [0.5 - b, 0.5 + a],
                [0.5 - outer, 0.5 + outer],
                [0.5 - a, 0.5 + b],
            ])
        }
        "frame" => {
            let inset = short_side_inset(get("adj1", 12_500), short);
            let [x, y] = [inset / w, inset / h];
            let mut path = polygon(&[[0., 0.], [1., 0.], [1., 1.], [0., 1.]]);
            // The reverse winding cuts the opening out of the outer rectangle.
            path.extend(polygon(&[
                [x, y],
                [x, 1. - y],
                [1. - x, 1. - y],
                [1. - x, y],
            ]));
            path
        }
        "halfFrame" => {
            let x = (fraction("adj2", 33_333).max(0.) * (short / w)).min(1.);
            let y = (fraction("adj1", 33_333).max(0.) * (short / h)).min(1. - x);
            polygon(&[
                [0., 0.],
                [1., 0.],
                [1. - y, y],
                [x, y],
                [x, 1. - x],
                [0., 1.],
            ])
        }
        "corner" => {
            let x = horizontal_inset(get("adj2", 50_000), w, h, 1.);
            let y = 1. - horizontal_inset(get("adj1", 50_000), h, w, 1.);
            polygon(&[[0., 0.], [x, 0.], [x, y], [1., y], [1., 1.], [0., 1.]])
        }
        "foldedCorner" => {
            let fold = short_side_inset(get("adj", 16_667), short);
            if fold == 0. {
                return polygon(&[[0., 0.], [1., 0.], [1., 1.], [0., 1.]]);
            }
            polygon(&[
                [0., 0.],
                [1., 0.],
                [1., 1. - fold / h],
                [1. - fold / w, 1.],
                [0., 1.],
            ])
        }
        "plaque" | "plus" => {
            use PathCommand::{Close, Line, Move};
            let inset = plaque_or_cross_inset(name, get, short);
            if inset == 0. {
                return polygon(&[[0., 0.], [1., 0.], [1., 1.], [0., 1.]]);
            }
            let [x, y] = [inset / w, inset / h];
            if name == "plus" {
                return polygon(&[
                    [0., y],
                    [x, y],
                    [x, 0.],
                    [1. - x, 0.],
                    [1. - x, y],
                    [1., y],
                    [1., 1. - y],
                    [1. - x, 1. - y],
                    [1. - x, 1.],
                    [x, 1.],
                    [x, 1. - y],
                    [0., 1. - y],
                ]);
            }
            use std::f64::consts::{FRAC_PI_2, PI};
            let mut path = vec![Move([0., y])];
            for (center, start, next) in [
                ([0., 0.], FRAC_PI_2, [1. - x, 0.]),
                ([1., 0.], PI, [1., 1. - y]),
                ([1., 1.], 3. * FRAC_PI_2, [x, 1.]),
                ([0., 1.], 0., [0., y]),
            ] {
                ellipse_arc(&mut path, center, [x, y], start, -FRAC_PI_2);
                path.push(Line(next));
            }
            path.pop();
            path.push(Close);
            path
        }
        "snipRoundRect" => {
            use PathCommand::{Close, Line, Move};
            let [radius, cut, ..] = snipped_corners(name, get, short).unwrap();
            let [rx, ry] = [radius / w, radius / h];
            let mut path = vec![Move([rx, 0.]), Line([1. - cut / w, 0.])];
            if cut > 0. {
                path.push(Line([1., cut / h]));
            }
            path.extend([Line([1., 1.]), Line([0., 1.])]);
            if radius > 0. {
                use std::f64::consts::{FRAC_PI_2, PI};
                path.push(Line([0., ry]));
                ellipse_arc(&mut path, [rx, ry], [rx, ry], PI, FRAC_PI_2);
            }
            path.push(Close);
            path
        }
        "snip1Rect" | "snip2SameRect" | "snip2DiagRect" => {
            let [tl, tr, br, bl] = snipped_corners(name, get, short).unwrap();
            let mut points = vec![
                [tl / w, 0.],
                [1. - tr / w, 0.],
                [1., tr / h],
                [1., 1. - br / h],
                [1. - br / w, 1.],
                [bl / w, 1.],
                [0., 1. - bl / h],
                [0., tl / h],
            ];
            points.dedup();
            if points.first() == points.last() {
                points.pop();
            }
            polygon(&points)
        }
        "leftRightArrow" | "upDownArrow" => {
            let (head, shaft) = arrow_dimensions(name, get, w, h);
            let right = 1. - head;
            let top = (1. - shaft) / 2.;
            let bottom = 1. - top;
            let mut points = [
                [0., 0.5],
                [head, 0.],
                [head, top],
                [right, top],
                [right, 0.],
                [1., 0.5],
                [right, 1.],
                [right, bottom],
                [head, bottom],
                [head, 1.],
            ];
            if name == "upDownArrow" {
                for [x, y] in &mut points {
                    std::mem::swap(x, y);
                }
            }
            polygon(&points)
        }
        "rightArrow" | "notchedRightArrow" | "leftArrow" | "upArrow" | "downArrow" => {
            let (head, shaft) = arrow_dimensions(name, get, w, h);
            let neck = 1. - head;
            let top = (1. - shaft) / 2.;
            let mut points = vec![
                [0., top],
                [neck, top],
                [neck, 0.],
                [1., 0.5],
                [neck, 1.],
                [neck, 1. - top],
                [0., 1. - top],
            ];
            if name == "notchedRightArrow" {
                points.push([head * shaft, 0.5]);
            }
            for point in &mut points {
                let [x, y] = *point;
                *point = match name {
                    "leftArrow" => [1. - x, y],
                    "upArrow" => [y, 1. - x],
                    "downArrow" => [y, x],
                    _ => [x, y],
                };
            }
            polygon(&points)
        }
        "chevron" => {
            let x = inset(50_000, 1.);
            polygon(&[
                [0., 0.],
                [1. - x, 0.],
                [1., 0.5],
                [1. - x, 1.],
                [0., 1.],
                [x, 0.5],
            ])
        }
        "homePlate" => {
            let shoulder = 1. - inset(50_000, 1.);
            polygon(&[
                [0., 0.],
                [shoulder, 0.],
                [1., 0.5],
                [shoulder, 1.],
                [0., 1.],
            ])
        }
        "parallelogram" => {
            let x = inset(25_000, 1.);
            polygon(&[[x, 0.], [1., 0.], [1. - x, 1.], [0., 1.]])
        }
        "trapezoid" => {
            let x = inset(25_000, 0.5);
            polygon(&[[x, 0.], [1. - x, 0.], [1., 1.], [0., 1.]])
        }
        "octagon" => {
            let cut = short_side_inset(get("adj", 29_289), short);
            let (x, y) = (cut / w, cut / h);
            polygon(&[
                [x, 0.],
                [1. - x, 0.],
                [1., y],
                [1., 1. - y],
                [1. - x, 1.],
                [x, 1.],
                [0., 1. - y],
                [0., y],
            ])
        }
        "hexagon" => {
            let x = inset(25_000, 0.5);
            let dy = fraction("vf", 115_470).abs() * 0.5 * 60_f32.to_radians().sin();
            polygon(&[
                [x, 0.5 - dy],
                [1. - x, 0.5 - dy],
                [1., 0.5],
                [1. - x, 0.5 + dy],
                [x, 0.5 + dy],
                [0., 0.5],
            ])
        }
        _ => unreachable!("not an adjustable polygon"),
    }
}

fn angle_preset(name: &str) -> bool {
    matches!(name, "arc" | "chord" | "pie" | "blockArc" | "donut")
}

pub(crate) fn has_separate_arc_fill(geometry: &ShapeGeometry) -> bool {
    matches!(geometry, ShapeGeometry::Preset(name) | ShapeGeometry::AdjustedPreset { name, .. } if name == "arc")
}

pub(crate) fn arc_sector(commands: &[PathCommand], center: [f32; 2]) -> Vec<PathCommand> {
    let mut sector = commands.to_vec();
    sector.extend([PathCommand::Line(center), PathCommand::Close]);
    sector
}

fn adjusted_arc(name: &str, get: impl Fn(&str, i32) -> i32, w: f32, h: f32) -> Vec<PathCommand> {
    use std::f64::consts::TAU;
    let center = [0.5, 0.5];
    let outer = [0.5, 0.5];
    let (start, end) = match name {
        "arc" => (16_200_000, 0),
        "chord" => (2_700_000, 16_200_000),
        "blockArc" => (10_800_000, 0),
        _ => (0, 16_200_000),
    };
    let start = get("adj1", start).clamp(0, 21_599_999);
    let end = get("adj2", end).clamp(0, 21_599_999);
    let thickness = get(if name == "donut" { "adj" } else { "adj3" }, 25_000).clamp(0, 50_000)
        as f32
        / 100_000.;
    let short = w.min(h);
    let inner = [0.5 - thickness * (short / w), 0.5 - thickness * (short / h)];
    let point = |[rx, ry]: [f32; 2], angle: f64| {
        [0.5 + rx * angle.cos() as f32, 0.5 + ry * angle.sin() as f32]
    };
    if name == "donut" {
        let mut path = vec![PathCommand::Move([0., 0.5])];
        ellipse_arc(&mut path, center, outer, std::f64::consts::PI, TAU);
        path.push(PathCommand::Close);
        if inner.iter().all(|radius| *radius > 0.) {
            path.push(PathCommand::Move([0.5 - inner[0], 0.5]));
            ellipse_arc(&mut path, center, inner, std::f64::consts::PI, -TAU);
            path.push(PathCommand::Close);
        }
        return path;
    }

    // DrawingML angles are rays in the actual ellipse. Convert to the
    // parameter of the outer or inner ellipse before normalizing its path.
    let sweep = (end - start - 1).rem_euclid(21_600_000) + 1;
    let angles = |[rx, ry]: [f32; 2], from: i32, sweep: i32| {
        ellipse_ray_angles(
            [f64::from(w) * f64::from(rx), f64::from(h) * f64::from(ry)],
            f64::from(from),
            f64::from(sweep),
        )
    };
    let (a, delta) = angles(outer, start, sweep);
    let mut path = vec![PathCommand::Move(point(outer, a))];
    ellipse_arc(&mut path, center, outer, a, delta);
    if name == "blockArc" {
        if inner == [0., 0.] {
            path.push(PathCommand::Line(center));
        } else {
            let (b, delta) = angles(inner, end, -sweep);
            path.push(PathCommand::Line(point(inner, b)));
            ellipse_arc(&mut path, center, inner, b, delta);
        }
    } else if name == "pie" {
        path.push(PathCommand::Line(center));
    }
    if name != "arc" {
        path.push(PathCommand::Close);
    }
    path
}

fn adjusted_preset_path(
    name: &str,
    adjustments: Option<&std::collections::BTreeMap<String, i32>>,
    w: f32,
    h: f32,
) -> Result<Vec<PathCommand>> {
    let get = |key: &str, default| {
        adjustments
            .and_then(|values| values.get(key))
            .copied()
            .unwrap_or(default)
    };
    if let Some(defaults) = line_callout_defaults(name) {
        use PathCommand::{Line, Move};
        let keys = &[
            "adj1", "adj2", "adj3", "adj4", "adj5", "adj6", "adj7", "adj8",
        ][..defaults.len()];
        if adjustments.is_some_and(|values| values.keys().any(|key| !keys.contains(&key.as_str())))
        {
            return Err(format!("図形 {name} の調整値は未対応です"));
        }
        let mut path = polygon(&[[0., 0.], [1., 0.], [1., 1.], [0., 1.]]);
        let mut points =
            defaults
                .chunks_exact(2)
                .zip(keys.chunks_exact(2))
                .map(|(values, keys)| {
                    [
                        get(keys[1], values[1]) as f32 / 100_000.,
                        get(keys[0], values[0]) as f32 / 100_000.,
                    ]
                });
        let first = points.next().unwrap();
        if name.starts_with("accent") {
            path.extend([Move([first[0], 0.]), Line([first[0], 1.])]);
        }
        path.push(Move(first));
        path.extend(points.map(Line));
        return Ok(path);
    }
    let keys: &[&str] = match name {
        "swooshArrow" => &["adj1", "adj2"],
        "uturnArrow" => &["adj1", "adj2", "adj3", "adj4", "adj5"],
        "bentArrow" => &["adj1", "adj2", "adj3", "adj4"],
        "quadArrow" | "leftUpArrow" | "leftRightUpArrow" | "bentUpArrow" => {
            &["adj1", "adj2", "adj3"]
        }
        "rightArrowCallout"
        | "leftArrowCallout"
        | "upArrowCallout"
        | "downArrowCallout"
        | "leftRightArrowCallout"
        | "upDownArrowCallout"
        | "quadArrowCallout" => &["adj1", "adj2", "adj3", "adj4"],
        "roundRect" | "round1Rect" | "chevron" | "homePlate" | "parallelogram" | "trapezoid"
        | "octagon" | "donut" | "snip1Rect" | "plaque" | "plus" | "foldedCorner" | "triangle"
        | "diagStripe" | "bevel" | "cube" | "can" | "moon" | "smileyFace" | "noSmoking"
        | "teardrop" | "sun" => &["adj"],
        "bracketPair" | "leftBracket" | "rightBracket" => &["adj"],
        "bracePair" => &["adj"],
        "leftBrace" | "rightBrace" => &["adj1", "adj2"],
        "mathPlus" | "mathMinus" | "mathMultiply" => &["adj1"],
        "mathEqual"
        | "wedgeRectCallout"
        | "wedgeEllipseCallout"
        | "cloudCallout"
        | "wave"
        | "doubleWave" => &["adj1", "adj2"],
        "mathDivide" | "mathNotEqual" | "wedgeRoundRectCallout" => &["adj1", "adj2", "adj3"],
        "hexagon" => &["adj", "vf"],
        "pentagon" | "heptagon" => &["hf", "vf"],
        "decagon" => &["vf"],
        "nonIsoscelesTrapezoid" | "corner" => &["adj1", "adj2"],
        "star4" | "star8" | "star12" | "star16" | "star24" | "star32" => &["adj"],
        "star5" | "star7" => &["adj", "hf", "vf"],
        "star6" | "star10" => &["adj", "hf"],
        "rightArrow" | "leftArrow" | "upArrow" | "downArrow" | "leftRightArrow" | "upDownArrow"
        | "stripedRightArrow" | "notchedRightArrow" | "arc" | "chord" | "pie" => &["adj1", "adj2"],
        "round2SameRect" | "round2DiagRect" | "snip2SameRect" | "snip2DiagRect" | "halfFrame"
        | "snipRoundRect" | "bentConnector4" | "curvedConnector4" => &["adj1", "adj2"],
        "bentConnector3" | "curvedConnector3" | "frame" => &["adj1"],
        "bentConnector5" | "curvedConnector5" | "blockArc" => &["adj1", "adj2", "adj3"],
        _ => &[],
    };
    if adjustments.is_some_and(|values| values.keys().any(|key| !keys.contains(&key.as_str()))) {
        return Err(format!("図形 {name} の調整値は未対応です"));
    }
    if name == "smileyFace" {
        return geometry(&ShapeGeometry::Preset(name.into()));
    }
    if bracket_preset(name) {
        if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
            return Err("角括弧の寸法が不正です".into());
        }
        let radii = bracket_radii(
            name,
            adjustments.and_then(|values| values.get("adj").copied()),
            w,
            h,
        );
        if name == "bracketPair" {
            return Ok(rounded_corners_path([radii[0]; 4], [radii[1]; 4]));
        }
        let mut fill = bracket_outline(name, radii);
        fill.push(PathCommand::Close);
        return Ok(fill);
    }
    if brace_preset(name) {
        if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
            return Err("波括弧の寸法が不正です".into());
        }
        return Ok(brace_path(name, brace_metrics(name, get, w, h), true));
    }
    if angle_preset(name) {
        if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
            return Err("円弧の寸法が不正です".into());
        }
        return Ok(adjusted_arc(name, get, w, h));
    }
    if adjustable_polygon(name) {
        if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
            return Err("図形の寸法が不正です".into());
        }
        return Ok(adjusted_polygon(name, get, w, h));
    }
    if rounded_preset(name) {
        if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
            return Err("角丸四角形の寸法が不正です".into());
        }
        let corners = rounded_radii(name, get, w.min(h));
        return Ok(rounded_corners_path(
            corners.map(|r| r / w),
            corners.map(|r| r / h),
        ));
    }
    connector_path(name, |index| {
        Some(get(["adj1", "adj2", "adj3"][index], 50_000) as f32 / 100_000.)
    })
    .ok_or_else(|| format!("図形 {name} の幾何形状は未対応です"))
}

pub fn geometry_for_size(shape: &ShapeGeometry, w: f32, h: f32) -> Result<Vec<PathCommand>> {
    native_geometry_for_size(shape, w, h).or_else(|error| {
        let paths = crate::formats::standard_preset_paths(shape, w, h).ok_or(error)??;
        Ok(paths.into_iter().flat_map(|path| path.commands).collect())
    })
}

fn native_geometry_for_size(shape: &ShapeGeometry, w: f32, h: f32) -> Result<Vec<PathCommand>> {
    match shape {
        ShapeGeometry::Preset(name)
            if rounded_preset(name)
                || adjustable_polygon(name)
                || angle_preset(name)
                || bracket_preset(name)
                || brace_preset(name) =>
        {
            adjusted_preset_path(name, None, w, h)
        }
        ShapeGeometry::AdjustedPreset { name, adjustments } => {
            adjusted_preset_path(name, Some(adjustments), w, h)
        }
        _ => native_geometry(shape),
    }
}
pub(crate) fn paths_for_size(
    geometry: &ShapeGeometry,
    w: f32,
    h: f32,
) -> Result<Vec<crate::model::SlideShapePath>> {
    use crate::model::SlideShapePath;
    if let ShapeGeometry::Layered(paths) = geometry {
        return Ok(paths.clone());
    }
    let commands = match native_geometry_for_size(geometry, w, h) {
        Ok(commands) => commands,
        Err(error) => {
            return crate::formats::standard_preset_paths(geometry, w, h).unwrap_or(Err(error));
        }
    };
    if let ShapeGeometry::Preset(name) | ShapeGeometry::AdjustedPreset { name, .. } = geometry
        && (bracket_preset(name) || brace_preset(name))
    {
        let adjustment = |key: &str| match geometry {
            ShapeGeometry::AdjustedPreset { adjustments, .. } => adjustments.get(key).copied(),
            _ => None,
        };
        let outline = if brace_preset(name) {
            brace_path(
                name,
                brace_metrics(
                    name,
                    |key, default| adjustment(key).unwrap_or(default),
                    w,
                    h,
                ),
                false,
            )
        } else {
            bracket_outline(name, bracket_radii(name, adjustment("adj"), w, h))
        };
        return Ok(vec![
            SlideShapePath {
                commands,
                fill: true,
                stroke: false,
                shading: PathShading::Normal,
            },
            SlideShapePath {
                commands: outline,
                fill: false,
                stroke: true,
                shading: PathShading::Normal,
            },
        ]);
    }
    if matches!(geometry, ShapeGeometry::Preset(name)
        if matches!(name.as_str(), "squareTabs" | "cornerTabs" | "plaqueTabs"))
    {
        return Ok(commands
            .split_inclusive(|command| matches!(command, PathCommand::Close))
            .map(|commands| SlideShapePath {
                commands: commands.to_vec(),
                fill: true,
                stroke: true,
                shading: PathShading::Normal,
            })
            .collect());
    }
    if matches!(geometry, ShapeGeometry::Preset(name)
        if matches!(name.as_str(), "chartPlus" | "chartX" | "chartStar"))
    {
        let mut background = commands;
        let symbol = background.split_off(5);
        return Ok(vec![
            SlideShapePath {
                commands: background,
                fill: true,
                stroke: false,
                shading: PathShading::Normal,
            },
            SlideShapePath {
                commands: symbol,
                fill: false,
                stroke: true,
                shading: PathShading::Normal,
            },
        ]);
    }
    if matches!(geometry, ShapeGeometry::Preset(name) | ShapeGeometry::AdjustedPreset { name, .. } if name == "smileyFace")
    {
        use PathCommand::{Close, Move, Quad};
        use std::f64::consts::{PI, TAU};
        let curve = match geometry {
            ShapeGeometry::AdjustedPreset { adjustments, .. } => adjustments.get("adj").copied(),
            _ => None,
        }
        .unwrap_or(4653)
        .clamp(-4653, 4653) as f32
            / 100_000.;
        let mut eyes = Vec::new();
        let radius = 1125. / 21600.;
        for left in [6215. / 21600., 13135. / 21600.] {
            let y = 7570. / 21600.;
            eyes.push(Move([left, y]));
            ellipse_arc(&mut eyes, [left + radius, y], [radius; 2], PI, TAU);
            eyes.push(Close);
        }
        let mouth_y = 16515. / 21600.;
        let mouth = vec![
            Move([4969. / 21699., mouth_y - curve]),
            Quad([0.5, mouth_y + 3. * curve, 16640. / 21600., mouth_y - curve]),
        ];
        return Ok(vec![
            SlideShapePath {
                commands: commands.clone(),
                fill: true,
                stroke: false,
                shading: PathShading::Normal,
            },
            SlideShapePath {
                commands: eyes,
                fill: true,
                stroke: true,
                shading: PathShading::DarkenLess,
            },
            SlideShapePath {
                commands: mouth,
                fill: false,
                stroke: true,
                shading: PathShading::Normal,
            },
            SlideShapePath {
                commands,
                fill: false,
                stroke: true,
                shading: PathShading::Normal,
            },
        ]);
    }
    if matches!(geometry, ShapeGeometry::Preset(name) | ShapeGeometry::AdjustedPreset { name, .. }
        if matches!(name.as_str(), "cloud" | "cloudCallout"))
    {
        let mut layers: Vec<_> = commands
            .split_inclusive(|command| matches!(command, PathCommand::Close))
            .map(|commands| SlideShapePath {
                commands: commands.to_vec(),
                fill: true,
                stroke: true,
                shading: PathShading::Normal,
            })
            .collect();
        layers.push(SlideShapePath {
            commands: cloud_seams(),
            fill: false,
            stroke: true,
            shading: PathShading::Normal,
        });
        return Ok(layers);
    }
    if let ShapeGeometry::Preset(name) | ShapeGeometry::AdjustedPreset { name, .. } = geometry
        && line_callout_defaults(name).is_some()
    {
        return Ok(vec![
            SlideShapePath {
                commands: commands[..5].to_vec(),
                fill: true,
                stroke: name.starts_with("border") || name.starts_with("accentBorder"),
                shading: PathShading::Normal,
            },
            SlideShapePath {
                commands: commands[5..].to_vec(),
                fill: false,
                stroke: true,
                shading: PathShading::Normal,
            },
        ]);
    }
    if matches!(geometry, ShapeGeometry::Preset(name) | ShapeGeometry::AdjustedPreset { name, .. } if name == "can")
        && let Some(PathCommand::Move([_, radius])) = commands.first()
        && *radius > 0.
    {
        use std::f64::consts::{PI, TAU};
        let radius = *radius;
        let mut top = vec![PathCommand::Move([1., radius])];
        ellipse_arc(&mut top, [0.5, radius], [0.5, radius], 0., TAU);
        top.push(PathCommand::Close);
        let mut outline = commands.clone();
        outline.push(PathCommand::Move([1., radius]));
        ellipse_arc(&mut outline, [0.5, radius], [0.5, radius], 0., PI);
        return Ok(vec![
            SlideShapePath {
                commands,
                fill: true,
                stroke: false,
                shading: PathShading::Normal,
            },
            SlideShapePath {
                commands: top,
                fill: true,
                stroke: false,
                shading: PathShading::Lighten,
            },
            SlideShapePath {
                commands: outline,
                fill: false,
                stroke: true,
                shading: PathShading::Normal,
            },
        ]);
    }
    if matches!(geometry, ShapeGeometry::Preset(name) | ShapeGeometry::AdjustedPreset { name, .. } if name == "cube")
        && let [
            PathCommand::Move(left),
            PathCommand::Line(top_left),
            PathCommand::Line(top_right),
            PathCommand::Line(right),
            PathCommand::Line(bottom_right),
            PathCommand::Line(bottom_left),
            PathCommand::Close,
        ] = commands.as_slice()
        && left[1] > 0.
    {
        let corner = [bottom_right[0], left[1]];
        let mut layers = [
            (
                [*left, corner, *bottom_right, *bottom_left],
                PathShading::Normal,
            ),
            (
                [corner, *top_right, *right, *bottom_right],
                PathShading::DarkenLess,
            ),
            (
                [*left, *top_left, *top_right, corner],
                PathShading::LightenLess,
            ),
        ]
        .into_iter()
        .map(|(points, shading)| SlideShapePath {
            commands: polygon(&points),
            fill: true,
            stroke: false,
            shading,
        })
        .collect::<Vec<_>>();
        let seams = [
            PathCommand::Move(*left),
            PathCommand::Line(corner),
            PathCommand::Line(*top_right),
            PathCommand::Move(corner),
            PathCommand::Line(*bottom_right),
        ];
        let mut outline = commands;
        outline.extend(seams);
        layers.push(SlideShapePath {
            commands: outline,
            fill: false,
            stroke: true,
            shading: PathShading::Normal,
        });
        return Ok(layers);
    }
    if matches!(geometry, ShapeGeometry::Preset(name) | ShapeGeometry::AdjustedPreset { name, .. } if name == "bevel")
    {
        let [l, t, r, b] = preset_text_rectangle(geometry, w, h).unwrap();
        if l > 0. && t > 0. {
            let outside = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
            let inside = [[l, t], [r, t], [r, b], [l, b]];
            let fill = |commands, shading| SlideShapePath {
                commands,
                fill: true,
                stroke: false,
                shading,
            };
            let mut layers = vec![fill(polygon(&inside), PathShading::Normal)];
            for (index, shading) in [
                PathShading::LightenLess,
                PathShading::Darken,
                PathShading::DarkenLess,
                PathShading::Lighten,
            ]
            .into_iter()
            .enumerate()
            {
                let next = (index + 1) % outside.len();
                layers.push(fill(
                    polygon(&[outside[index], outside[next], inside[next], inside[index]]),
                    shading,
                ));
            }
            let mut outline = commands;
            outline.extend(polygon(&inside));
            for (start, end) in outside.into_iter().zip(inside) {
                outline.extend([PathCommand::Move(start), PathCommand::Line(end)]);
            }
            layers.push(SlideShapePath {
                commands: outline,
                fill: false,
                stroke: true,
                shading: PathShading::Normal,
            });
            return Ok(layers);
        }
    }
    if matches!(geometry, ShapeGeometry::Preset(name) if name == "flowChartMultidocument") {
        return Ok(vec![
            SlideShapePath {
                commands,
                fill: true,
                stroke: false,
                shading: PathShading::Normal,
            },
            SlideShapePath {
                commands: multidocument_path(false),
                fill: false,
                stroke: true,
                shading: PathShading::Normal,
            },
        ]);
    }
    if let ShapeGeometry::Preset(name) = geometry
        && matches!(
            name.as_str(),
            "flowChartPredefinedProcess"
                | "flowChartInternalStorage"
                | "flowChartMagneticDisk"
                | "flowChartMagneticDrum"
                | "flowChartSort"
                | "flowChartOfflineStorage"
                | "flowChartOr"
                | "flowChartSummingJunction"
        )
    {
        use PathCommand::{Line, Move};
        let rules = if name == "flowChartOr" {
            vec![
                Move([0.5, 0.]),
                Line([0.5, 1.]),
                Move([0., 0.5]),
                Line([1., 0.5]),
            ]
        } else if name == "flowChartSummingJunction" {
            let a = ELLIPSE_TEXT_INSET;
            let b = 1. - a;
            vec![Move([a, a]), Line([b, b]), Move([b, a]), Line([a, b])]
        } else if name == "flowChartOfflineStorage" {
            vec![Move([0.4, 0.8]), Line([0.6, 0.8])]
        } else if name == "flowChartSort" {
            vec![Move([0., 0.5]), Line([1., 0.5])]
        } else if name == "flowChartMagneticDrum" {
            let mut path = vec![Move([5. / 6., 1.])];
            ellipse_arc(
                &mut path,
                [5. / 6., 0.5],
                [1. / 6., 0.5],
                std::f64::consts::FRAC_PI_2,
                std::f64::consts::PI,
            );
            path
        } else if name == "flowChartMagneticDisk" {
            let mut path = vec![Move([1., 1. / 6.])];
            ellipse_arc(
                &mut path,
                [0.5, 1. / 6.],
                [0.5, 1. / 6.],
                0.,
                std::f64::consts::PI,
            );
            path
        } else {
            let [start, end] = if name == "flowChartPredefinedProcess" {
                [[0.875, 0.], [0.875, 1.]]
            } else {
                [[0., 0.125], [1., 0.125]]
            };
            vec![Move([0.125, 0.]), Line([0.125, 1.]), Move(start), Line(end)]
        };
        return Ok(vec![
            SlideShapePath {
                commands: commands.clone(),
                fill: true,
                stroke: false,
                shading: PathShading::Normal,
            },
            SlideShapePath {
                commands: rules,
                fill: false,
                stroke: true,
                shading: PathShading::Normal,
            },
            SlideShapePath {
                commands,
                fill: false,
                stroke: true,
                shading: PathShading::Normal,
            },
        ]);
    }
    if matches!(geometry, ShapeGeometry::Preset(name) | ShapeGeometry::AdjustedPreset { name, .. } if name == "foldedCorner")
        && let [
            _,
            _,
            PathCommand::Line(side),
            PathCommand::Line(bottom),
            _,
            PathCommand::Close,
        ] = commands.as_slice()
    {
        let crease = [
            bottom[0] + (1. - bottom[0]) / 5.,
            side[1] + (1. - side[1]) / 5.,
        ];
        let flap = polygon(&[*bottom, crease, *side]);
        let outline = vec![
            PathCommand::Move(*bottom),
            PathCommand::Line(crease),
            PathCommand::Line(*side),
            PathCommand::Line(*bottom),
            PathCommand::Line([0., 1.]),
            PathCommand::Line([0., 0.]),
            PathCommand::Line([1., 0.]),
            PathCommand::Line(*side),
        ];
        return Ok(vec![
            SlideShapePath {
                commands,
                fill: true,
                stroke: false,
                shading: PathShading::Normal,
            },
            SlideShapePath {
                commands: flap,
                fill: true,
                stroke: false,
                shading: PathShading::DarkenLess,
            },
            SlideShapePath {
                commands: outline,
                fill: false,
                stroke: true,
                shading: PathShading::Normal,
            },
        ]);
    }
    if has_separate_arc_fill(geometry) {
        Ok(vec![
            SlideShapePath {
                commands: arc_sector(&commands, [0.5, 0.5]),
                fill: true,
                stroke: false,
                shading: Default::default(),
            },
            SlideShapePath {
                commands,
                fill: false,
                stroke: true,
                shading: Default::default(),
            },
        ])
    } else {
        Ok(vec![SlideShapePath {
            commands,
            fill: !matches!(geometry, ShapeGeometry::Preset(name) | ShapeGeometry::AdjustedPreset { name, .. }
                if is_connector_preset(name)),
            stroke: true,
            shading: Default::default(),
        }])
    }
}

pub fn map_path(
    path: &[PathCommand],
    scale_x: f32,
    scale_y: f32,
    dx: f32,
    dy: f32,
) -> Vec<PathCommand> {
    transform_path(path, |[x, y]| [dx + x * scale_x, dy + y * scale_y])
}

pub(crate) fn transform_path(
    path: &[PathCommand],
    transform: impl Fn([f32; 2]) -> [f32; 2],
) -> Vec<PathCommand> {
    path.iter()
        .cloned()
        .map(|mut cmd| {
            let values: &mut [f32] = match &mut cmd {
                PathCommand::Move(v) | PathCommand::Line(v) => v,
                PathCommand::Quad(v) => v,
                PathCommand::Cubic(v) => v,
                PathCommand::Close => &mut [],
            };
            for point in values.chunks_exact_mut(2) {
                point.copy_from_slice(&transform([point[0], point[1]]));
            }
            cmd
        })
        .collect()
}

pub(crate) fn is_connector_preset(name: &str) -> bool {
    matches!(
        name,
        "line"
            | "lineInv"
            | "straightConnector1"
            | "bentConnector2"
            | "bentConnector3"
            | "bentConnector4"
            | "bentConnector5"
            | "curvedConnector2"
            | "curvedConnector3"
            | "curvedConnector4"
            | "curvedConnector5"
    )
}

pub(crate) fn connector_path(
    preset: &str,
    adjustment: impl Fn(usize) -> Option<f32>,
) -> Option<Vec<PathCommand>> {
    use PathCommand::{Cubic, Line, Move};
    if preset == "lineInv" {
        return Some(vec![Move([0., 1.]), Line([1., 0.])]);
    }
    let mut path = vec![Move([0., 0.])];
    match preset {
        "line" | "straightConnector1" => {}
        "bentConnector2" => path.push(Line([1., 0.])),
        "bentConnector3" => {
            let x = adjustment(0)?;
            path.extend([Line([x, 0.]), Line([x, 1.])]);
        }
        "bentConnector4" => {
            let x = adjustment(0)?;
            let y = adjustment(1)?;
            path.extend([Line([x, 0.]), Line([x, y]), Line([1., y])]);
        }
        "bentConnector5" => {
            let x = adjustment(0)?;
            let y = adjustment(1)?;
            let x2 = adjustment(2)?;
            path.extend([Line([x, 0.]), Line([x, y]), Line([x2, y]), Line([x2, 1.])]);
        }
        "curvedConnector2" => {
            path.push(Cubic([0.5, 0., 1., 0.5, 1., 1.]));
            return Some(path);
        }
        "curvedConnector3" => {
            let x = adjustment(0)?;
            path.extend([
                Cubic([x / 2., 0., x, 0.25, x, 0.5]),
                Cubic([x, 0.75, x.midpoint(1.), 1., 1., 1.]),
            ]);
            return Some(path);
        }
        "curvedConnector4" => {
            let x = adjustment(0)?;
            let y = adjustment(1)?;
            let mid_x = x.midpoint(1.);
            path.extend([
                Cubic([x / 2., 0., x, y / 4., x, y / 2.]),
                Cubic([x, y * 0.75, x.midpoint(mid_x), y, mid_x, y]),
                Cubic([mid_x.midpoint(1.), y, 1., y.midpoint(1.), 1., 1.]),
            ]);
            return Some(path);
        }
        "curvedConnector5" => {
            let x = adjustment(0)?;
            let y = adjustment(1)?;
            let x2 = adjustment(2)?;
            let mid_x = x.midpoint(x2);
            let mid_y = y.midpoint(1.);
            path.extend([
                Cubic([x / 2., 0., x, y / 4., x, y / 2.]),
                Cubic([x, y * 0.75, x.midpoint(mid_x), y, mid_x, y]),
                Cubic([x2.midpoint(mid_x), y, x2, mid_y.midpoint(y), x2, mid_y]),
                Cubic([x2, mid_y.midpoint(1.), x2.midpoint(1.), 1., 1., 1.]),
            ]);
            return Some(path);
        }
        _ => return None,
    }
    path.push(Line([1., 1.]));
    Some(path)
}
