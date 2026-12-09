use super::*;
pub struct WorkbookColors {
    theme: Vec<[u8; 3]>,
    indexed: Vec<[u8; 3]>,
    theme_fonts: [Option<String>; 2],
}
pub(crate) fn palette_color(palette: &[[u8; 3]], index: usize) -> [u8; 3] {
    palette
        .get(index)
        .copied()
        .unwrap_or_else(|| indexed(index))
}
pub(super) fn vml_rgb(value: &str) -> Option<[u8; 3]> {
    let value = value.trim().to_ascii_lowercase();
    if let Some(hex) = value.strip_prefix('#') {
        if hex.len() == 3 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Some(
                [0, 1, 2].map(|index| u8::from_str_radix(&hex[index..index + 1], 16).unwrap() * 17),
            );
        }
        return rgb(hex);
    }
    if let Some(rgb) = value
        .strip_prefix("rgb(")
        .and_then(|value| value.strip_suffix(')'))
    {
        let mut components = rgb
            .split(',')
            .map(|component| component.trim().parse::<u8>().ok());
        let color = [
            components.next()??,
            components.next()??,
            components.next()??,
        ];
        return components.next().is_none().then_some(color);
    }
    let hex = match value.as_str() {
        "aqua" => "00ffff",
        "black" => "000000",
        "blue" => "0000ff",
        "fuchsia" => "ff00ff",
        "gray" => "808080",
        "green" => "008000",
        "lime" => "00ff00",
        "maroon" => "800000",
        "navy" => "000080",
        "olive" => "808000",
        "purple" => "800080",
        "red" => "ff0000",
        "silver" => "c0c0c0",
        "teal" => "008080",
        "white" => "ffffff",
        "yellow" => "ffff00",
        _ => return None,
    };
    rgb(hex)
}

pub fn rgb(value: &str) -> Option<[u8; 3]> {
    let value = value.get(value.len().checked_sub(6)?..)?;
    Some([
        u8::from_str_radix(value.get(0..2)?, 16).ok()?,
        u8::from_str_radix(value.get(2..4)?, 16).ok()?,
        u8::from_str_radix(value.get(4..6)?, 16).ok()?,
    ])
}
fn from_hex(value: u32) -> [u8; 3] {
    [(value >> 16) as u8, (value >> 8) as u8, value as u8]
}
impl WorkbookColors {
    pub fn indexed_palette(&self) -> Vec<[u8; 3]> {
        self.indexed.clone()
    }
    pub(super) fn indexed_color(&self, index: usize) -> [u8; 3] {
        palette_color(&self.indexed, index)
    }
    pub fn read(p: &Package, styles: Option<&Element>) -> Self {
        let mut theme = [
            0xFFFFFF, 0x000000, 0xEEECE1, 0x1F497D, 0x4F81BD, 0xC0504D, 0x9BBB59, 0x8064A2,
            0x4BACC6, 0xF79646, 0x0000FF, 0x800080,
        ]
        .map(from_hex)
        .to_vec();
        let part = theme_part(p);
        let theme_root = p.get(&part).ok();
        if let Some(scheme) = theme_root.as_ref().and_then(|root| {
            root.child("themeElements")
                .and_then(|e| e.child("clrScheme"))
        }) {
            for (i, name) in [
                "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5",
                "accent6", "hlink", "folHlink",
            ]
            .into_iter()
            .enumerate()
            {
                if let Some(e) = scheme.child(name).and_then(|c| c.elements().next())
                    && let Some(color) = drawing_palette_color(e)
                {
                    theme[i] = color;
                }
            }
        }
        let indexed = styles
            .and_then(|s| s.child("colors"))
            .and_then(|e| e.child("indexedColors"))
            .map(|e| {
                e.elements()
                    .map(|c| c.attr("rgb").and_then(rgb).unwrap_or([0; 3]))
                    .collect()
            })
            .unwrap_or_default();
        let theme_fonts = ["majorFont", "minorFont"].map(|role| {
            let root = theme_root.as_ref()?;
            let namespace = root.namespace_uri().filter(|ns| {
                matches!(
                    *ns,
                    "http://schemas.openxmlformats.org/drawingml/2006/main"
                        | "http://purl.oclc.org/ooxml/drawingml/main"
                )
            })?;
            if root.local() != "theme" {
                return None;
            }
            root.child_ns("themeElements", namespace)?
                .child_ns("fontScheme", namespace)?
                .child_ns(role, namespace)?
                .child_ns("latin", namespace)?
                .attr("typeface")
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
        });
        Self {
            theme,
            indexed,
            theme_fonts,
        }
    }

    pub(super) fn font_family<'a>(&'a self, font: &'a Element) -> Option<&'a str> {
        self.theme_font_family(
            font.child_in_vocabulary("scheme")
                .and_then(|element| element.attr("val")),
        )
            .or_else(|| {
                font.child_in_vocabulary("name")
                    .and_then(|element| element.attr("val"))
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
            })
    }

    pub(super) fn theme_font_family(&self, scheme: Option<&str>) -> Option<&str> {
        match scheme.map(str::trim) {
            Some("major") => self.theme_fonts[0].as_deref(),
            Some("minor") => self.theme_fonts[1].as_deref(),
            _ => None,
        }
    }
    pub fn resolve(&self, e: &Element, fallback: [u8; 3]) -> [u8; 3] {
        let color = if let Some(c) = e.attr("rgb").and_then(rgb) {
            c
        } else if let Some(i) = e.attr("theme").and_then(|s| s.parse::<usize>().ok()) {
            self.theme.get(i).copied().unwrap_or(fallback)
        } else if let Some(i) = e.attr("indexed").and_then(|s| s.parse::<usize>().ok()) {
            self.indexed_color(i)
        } else {
            fallback
        };
        e.attr("tint")
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .map(|t| tint(color, t.clamp(-1., 1.)))
            .unwrap_or(color)
    }
}
pub(crate) fn indexed(i: usize) -> [u8; 3] {
    // ECMA-376 18.8.27: indexedColors, with the two system color slots.
    const COLORS: [u32; 64] = [
        0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x000000,
        0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x800000, 0x008000,
        0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0x808080, 0x9999FF, 0x993366, 0xFFFFCC,
        0xCCFFFF, 0x660066, 0xFF8080, 0x0066CC, 0xCCCCFF, 0x000080, 0xFF00FF, 0xFFFF00, 0x00FFFF,
        0x800080, 0x800000, 0x008080, 0x0000FF, 0x00CCFF, 0xCCFFFF, 0xCCFFCC, 0xFFFF99, 0x99CCFF,
        0xFF99CC, 0xCC99FF, 0xFFCC99, 0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00, 0xFF9900, 0xFF6600,
        0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366, 0x333399,
        0x333333,
    ];
    from_hex(if i == 65 {
        0xFFFFFF
    } else {
        COLORS.get(i).copied().unwrap_or(0)
    })
}
pub(super) fn tint(color: [u8; 3], t: f64) -> [u8; 3] {
    change_lightness(color.map(|v| f64::from(v) / 255.), |lightness| {
        if t < 0. {
            lightness * (1. + t)
        } else {
            lightness * (1. - t) + t
        }
    })
    .map(|v| (v * 255.).round().clamp(0., 255.) as u8)
}

fn change_lightness(color: [f64; 3], change: impl FnOnce(f64) -> f64) -> [f64; 3] {
    let [h, s, l] = rgb_to_hsl(color);
    hsl_to_rgb([h, s, change(l).clamp(0., 1.)])
}

fn rgb_to_hsl([r, g, b]: [f64; 3]) -> [f64; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let l = (max + min) / 2.;
    let s = if d == 0. {
        0.
    } else {
        d / (1. - (2. * l - 1.).abs())
    };
    let h = if d == 0. {
        0.
    } else if max == r {
        ((g - b) / d).rem_euclid(6.)
    } else if max == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    [h / 6., s, l]
}

fn hsl_to_rgb([h, s, l]: [f64; 3]) -> [f64; 3] {
    let h = h.rem_euclid(1.) * 6.;
    let c = (1. - (2. * l - 1.).abs()) * s;
    let x = c * (1. - (h.rem_euclid(2.) - 1.).abs());
    let m = l - c / 2.;
    let rgb = match h as u8 {
        0 => [c, x, 0.],
        1 => [x, c, 0.],
        2 => [0., c, x],
        3 => [0., x, c],
        4 => [x, 0., c],
        _ => [c, 0., x],
    };
    rgb.map(|v| (v + m).clamp(0., 1.))
}

pub(super) fn drawing_palette_color(node: &Element) -> Option<[u8; 3]> {
    if let Some(base) = drawing_rgb(node) {
        let (rgb, _) = drawing_transforms(node, (base, 1.)).unwrap_or((base, 1.));
        return Some(rgb.map(|channel| (channel.clamp(0., 1.) * 255.).round() as u8));
    }
    node.attr("lastClr")
        .and_then(rgb)
        .or_else(|| node.attr("val").and_then(rgb))
}

pub(super) fn drawing_percentage(value: &str) -> Option<f64> {
    let value = value.trim();
    let amount = if let Some(percent) = value.strip_suffix('%') {
        percent.parse::<f64>().ok()? / 100.
    } else {
        f64::from(value.parse::<i32>().ok()?) / 100_000.
    };
    amount.is_finite().then_some(amount)
}

fn drawing_preset_rgb(name: &str) -> Option<[u8; 3]> {
    // DrawingML preset color names and their sRGB values.
    let value = match name {
        "aliceBlue" => 0xF0F8FF,
        "antiqueWhite" => 0xFAEBD7,
        "aqua" | "cyan" => 0x00FFFF,
        "aquamarine" => 0x7FFFD4,
        "azure" => 0xF0FFFF,
        "beige" => 0xF5F5DC,
        "bisque" => 0xFFE4C4,
        "black" => 0x000000,
        "blanchedAlmond" => 0xFFEBCD,
        "blue" => 0x0000FF,
        "blueViolet" => 0x8A2BE2,
        "brown" => 0xA52A2A,
        "burlyWood" => 0xDEB887,
        "cadetBlue" => 0x5F9EA0,
        "chartreuse" => 0x7FFF00,
        "chocolate" => 0xD2691E,
        "coral" => 0xFF7F50,
        "cornflowerBlue" => 0x6495ED,
        "cornsilk" => 0xFFF8DC,
        "crimson" => 0xDC143C,
        "darkBlue" | "dkBlue" => 0x00008B,
        "darkCyan" | "dkCyan" => 0x008B8B,
        "darkGoldenrod" | "dkGoldenrod" => 0xB8860B,
        "darkGray" | "darkGrey" | "dkGray" | "dkGrey" => 0xA9A9A9,
        "darkGreen" | "dkGreen" => 0x006400,
        "darkKhaki" | "dkKhaki" => 0xBDB76B,
        "darkMagenta" | "dkMagenta" => 0x8B008B,
        "darkOliveGreen" | "dkOliveGreen" => 0x556B2F,
        "darkOrange" | "dkOrange" => 0xFF8C00,
        "darkOrchid" | "dkOrchid" => 0x9932CC,
        "darkRed" | "dkRed" => 0x8B0000,
        "darkSalmon" | "dkSalmon" => 0xE9967A,
        "darkSeaGreen" | "dkSeaGreen" => 0x8FBC8F,
        "darkSlateBlue" | "dkSlateBlue" => 0x483D8B,
        "darkSlateGray" | "darkSlateGrey" | "dkSlateGray" | "dkSlateGrey" => 0x2F4F4F,
        "darkTurquoise" | "dkTurquoise" => 0x00CED1,
        "darkViolet" | "dkViolet" => 0x9400D3,
        "deepPink" => 0xFF1493,
        "deepSkyBlue" => 0x00BFFF,
        "dimGray" | "dimGrey" => 0x696969,
        "dodgerBlue" => 0x1E90FF,
        "firebrick" => 0xB22222,
        "floralWhite" => 0xFFFAF0,
        "forestGreen" => 0x228B22,
        "fuchsia" | "magenta" => 0xFF00FF,
        "gainsboro" => 0xDCDCDC,
        "ghostWhite" => 0xF8F8FF,
        "gold" => 0xFFD700,
        "goldenrod" => 0xDAA520,
        "gray" | "grey" => 0x808080,
        "green" => 0x008000,
        "greenYellow" => 0xADFF2F,
        "honeydew" => 0xF0FFF0,
        "hotPink" => 0xFF69B4,
        "indianRed" => 0xCD5C5C,
        "indigo" => 0x4B0082,
        "ivory" => 0xFFFFF0,
        "khaki" => 0xF0E68C,
        "lavender" => 0xE6E6FA,
        "lavenderBlush" => 0xFFF0F5,
        "lawnGreen" => 0x7CFC00,
        "lemonChiffon" => 0xFFFACD,
        "lightBlue" | "ltBlue" => 0xADD8E6,
        "lightCoral" | "ltCoral" => 0xF08080,
        "lightCyan" | "ltCyan" => 0xE0FFFF,
        "lightGoldenrodYellow" | "ltGoldenrodYellow" => 0xFAFAD2,
        "lightGray" | "lightGrey" | "ltGray" | "ltGrey" => 0xD3D3D3,
        "lightGreen" | "ltGreen" => 0x90EE90,
        "lightPink" | "ltPink" => 0xFFB6C1,
        "lightSalmon" | "ltSalmon" => 0xFFA07A,
        "lightSeaGreen" | "ltSeaGreen" => 0x20B2AA,
        "lightSkyBlue" | "ltSkyBlue" => 0x87CEFA,
        "lightSlateGray" | "lightSlateGrey" | "ltSlateGray" | "ltSlateGrey" => 0x778899,
        "lightSteelBlue" | "ltSteelBlue" => 0xB0C4DE,
        "lightYellow" | "ltYellow" => 0xFFFFE0,
        "lime" => 0x00FF00,
        "limeGreen" => 0x32CD32,
        "linen" => 0xFAF0E6,
        "maroon" => 0x800000,
        "medAquamarine" | "mediumAquamarine" => 0x66CDAA,
        "medBlue" | "mediumBlue" => 0x0000CD,
        "medOrchid" | "mediumOrchid" => 0xBA55D3,
        "medPurple" | "mediumPurple" => 0x9370DB,
        "medSeaGreen" | "mediumSeaGreen" => 0x3CB371,
        "medSlateBlue" | "mediumSlateBlue" => 0x7B68EE,
        "medSpringGreen" | "mediumSpringGreen" => 0x00FA9A,
        "medTurquoise" | "mediumTurquoise" => 0x48D1CC,
        "medVioletRed" | "mediumVioletRed" => 0xC71585,
        "midnightBlue" => 0x191970,
        "mintCream" => 0xF5FFFA,
        "mistyRose" => 0xFFE4E1,
        "moccasin" => 0xFFE4B5,
        "navajoWhite" => 0xFFDEAD,
        "navy" => 0x000080,
        "oldLace" => 0xFDF5E6,
        "olive" => 0x808000,
        "oliveDrab" => 0x6B8E23,
        "orange" => 0xFFA500,
        "orangeRed" => 0xFF4500,
        "orchid" => 0xDA70D6,
        "paleGoldenrod" => 0xEEE8AA,
        "paleGreen" => 0x98FB98,
        "paleTurquoise" => 0xAFEEEE,
        "paleVioletRed" => 0xDB7093,
        "papayaWhip" => 0xFFEFD5,
        "peachPuff" => 0xFFDAB9,
        "peru" => 0xCD853F,
        "pink" => 0xFFC0CB,
        "plum" => 0xDDA0DD,
        "powderBlue" => 0xB0E0E6,
        "purple" => 0x800080,
        "red" => 0xFF0000,
        "rosyBrown" => 0xBC8F8F,
        "royalBlue" => 0x4169E1,
        "saddleBrown" => 0x8B4513,
        "salmon" => 0xFA8072,
        "sandyBrown" => 0xF4A460,
        "seaGreen" => 0x2E8B57,
        "seaShell" => 0xFFF5EE,
        "sienna" => 0xA0522D,
        "silver" => 0xC0C0C0,
        "skyBlue" => 0x87CEEB,
        "slateBlue" => 0x6A5ACD,
        "slateGray" | "slateGrey" => 0x708090,
        "snow" => 0xFFFAFA,
        "springGreen" => 0x00FF7F,
        "steelBlue" => 0x4682B4,
        "tan" => 0xD2B48C,
        "teal" => 0x008080,
        "thistle" => 0xD8BFD8,
        "tomato" => 0xFF6347,
        "turquoise" => 0x40E0D0,
        "violet" => 0xEE82EE,
        "wheat" => 0xF5DEB3,
        "white" => 0xFFFFFF,
        "whiteSmoke" => 0xF5F5F5,
        "yellow" => 0xFFFF00,
        "yellowGreen" => 0x9ACD32,
        _ => return None,
    };
    Some(from_hex(value))
}

fn srgb_gamma(value: f64) -> f64 {
    if value <= 0.003_130_8 {
        12.92 * value
    } else {
        1.055 * value.powf(1. / 2.4) - 0.055
    }
}

fn inverse_srgb_gamma(value: f64) -> f64 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

pub(super) fn drawing_rgb(node: &Element) -> Option<[f64; 3]> {
    let normalize = |rgb: [u8; 3]| rgb.map(|channel| f64::from(channel) / 255.);
    let channel =
        |name| drawing_percentage(node.attr(name)?).filter(|value| (0. ..=1.).contains(value));
    match node.local() {
        "srgbClr" | "sysClr" => {
            let key = if node.local() == "srgbClr" {
                "val"
            } else {
                "lastClr"
            };
            Some(normalize(rgb(node.attr(key)?)?))
        }
        "prstClr" => Some(normalize(drawing_preset_rgb(node.attr("val")?)?)),
        "hslClr" => Some(hsl_to_rgb([
            f64::from(node.attr("hue")?.parse::<i32>().ok()?) / 21_600_000.,
            channel("sat")?,
            channel("lum")?,
        ])),
        "scrgbClr" => {
            let component = |name| drawing_percentage(node.attr(name)?);
            Some([component("r")?, component("g")?, component("b")?].map(srgb_gamma))
        }
        _ => None,
    }
}

pub(super) fn drawing_transforms(
    node: &Element,
    (mut color, mut alpha): ([f64; 3], f64),
) -> Option<([f64; 3], f64)> {
    const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
    let mut hsl = None;
    for transform in node.elements() {
        if transform.namespace_uri() != Some(A) {
            return None;
        }
        let kind = transform.local();
        if matches!(kind, "gamma" | "invGamma") {
            color = hsl
                .take()
                .map_or(color, hsl_to_rgb)
                .map(if kind == "gamma" {
                    srgb_gamma
                } else {
                    inverse_srgb_gamma
                });
            continue;
        }
        if kind == "comp" {
            let [hue, _, _] = hsl.get_or_insert_with(|| rgb_to_hsl(color.map(|v| v.clamp(0., 1.))));
            *hue = (*hue + 0.5).rem_euclid(1.);
            continue;
        }
        if kind == "inv" {
            color = hsl
                .take()
                .map_or(color, hsl_to_rgb)
                .map(|channel| 1. - channel);
            continue;
        }
        if kind == "gray" {
            let [red, green, blue] = hsl.take().map_or(color, hsl_to_rgb);
            color = [0.22 * red + 0.72 * green + 0.06 * blue; 3];
            continue;
        }
        let value = transform.attr("val")?;
        if matches!(
            kind,
            "hue" | "hueOff" | "hueMod" | "sat" | "satOff" | "satMod" | "lum" | "lumOff" | "lumMod"
        ) {
            let amount = if matches!(kind, "hue" | "hueOff") {
                f64::from(value.parse::<i32>().ok()?) / 21_600_000.
            } else {
                drawing_percentage(value)?
            };
            let [h, s, l] = hsl.get_or_insert_with(|| rgb_to_hsl(color.map(|v| v.clamp(0., 1.))));
            let component = match kind {
                "hue" | "hueOff" | "hueMod" => h,
                "sat" | "satOff" | "satMod" => s,
                _ => l,
            };
            *component = if kind.ends_with("Mod") {
                *component * amount
            } else if kind.ends_with("Off") {
                *component + amount
            } else {
                amount
            };
            *component = if kind.starts_with("hue") {
                component.rem_euclid(1.)
            } else {
                component.clamp(0., 1.)
            };
            continue;
        }
        let amount = drawing_percentage(value)?;
        if !kind.starts_with("alpha")
            && let Some(hsl) = hsl.take()
        {
            color = hsl_to_rgb(hsl);
        }
        color = match kind {
            "tint" if (0. ..=1.).contains(&amount) => {
                color.map(|channel| channel * amount + (1. - amount))
            }
            "shade" if (0. ..=1.).contains(&amount) => color.map(|channel| channel * amount),
            "alpha" if (0. ..=1.).contains(&amount) => {
                alpha = amount;
                color
            }
            "alphaMod" if amount >= 0. => {
                alpha = (alpha * amount).clamp(0., 1.);
                color
            }
            "alphaOff" => {
                alpha = (alpha + amount).clamp(0., 1.);
                color
            }
            "red" | "redMod" | "redOff" | "green" | "greenMod" | "greenOff" | "blue"
            | "blueMod" | "blueOff" => {
                let channel = if kind.starts_with("red") {
                    0
                } else if kind.starts_with("green") {
                    1
                } else {
                    2
                };
                let original = color[channel];
                let adjusted = if kind.ends_with("Mod") {
                    original * amount
                } else if kind.ends_with("Off") {
                    original + amount
                } else {
                    amount
                };
                if !adjusted.is_finite() {
                    return None;
                }
                color[channel] = if node.local() == "scrgbClr" {
                    adjusted
                } else {
                    adjusted.clamp(0., 1.)
                };
                color
            }
            _ => return None,
        };
    }
    Some((
        hsl.map_or(color, hsl_to_rgb).map(|v| v.clamp(0., 1.)),
        alpha,
    ))
}

pub(crate) fn theme_part(p: &Package) -> String {
    p.get("xl/_rels/workbook.xml.rels")
        .ok()
        .and_then(|r| {
            r.elements()
                .find(|e| {
                    e.attr("Type").is_some_and(|s| s.ends_with("/theme"))
                        && e.attr("TargetMode") != Some("External")
                })
                .and_then(|e| e.attr("Target"))
                .and_then(|t| resolve_part("xl/workbook.xml", t).ok())
        })
        .unwrap_or_else(|| "xl/theme/theme1.xml".into())
}

#[cfg(test)]
mod drawing_color_tests {
    use super::*;

    #[test]
    fn extended_linear_rgb_clips_to_the_srgb_output_range() {
        let node = super::super::xml::parse(
            br#"
            <a:scrgbClr xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
                r="125%" g="50000" b="-25%"><a:alpha val="50%"/></a:scrgbClr>
        "#,
        )
        .unwrap();
        let (rgb, alpha) = drawing_transforms(&node, (drawing_rgb(&node).unwrap(), 1.)).unwrap();
        assert_eq!(rgb.map(|value| (value * 255.).round() as u8), [255, 188, 0]);
        assert_eq!(alpha, 0.5);
    }

    #[test]
    fn extended_linear_rgb_is_preserved_until_color_transforms() {
        let node = super::super::xml::parse(
            br#"
            <a:scrgbClr xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
                r="125%" g="0%" b="0%"><a:invGamma/><a:shade val="40%"/><a:gamma/></a:scrgbClr>
        "#,
        )
        .unwrap();
        let (rgb, _) = drawing_transforms(&node, (drawing_rgb(&node).unwrap(), 1.)).unwrap();
        assert_eq!(rgb.map(|value| (value * 255.).round() as u8), [188, 0, 0]);

        let node = super::super::xml::parse(
            br#"
            <a:scrgbClr xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
                r="125%" g="0%" b="0%"><a:invGamma/><a:redOff val="25%"/>
                <a:redMod val="50%"/><a:gamma/></a:scrgbClr>
        "#,
        )
        .unwrap();
        let (rgb, _) = drawing_transforms(&node, (drawing_rgb(&node).unwrap(), 1.)).unwrap();
        assert_eq!(rgb.map(|value| (value * 255.).round() as u8), [225, 0, 0]);
    }

    #[test]
    fn drawing_gamma_preserves_transparency_and_transform_order() {
        let node = super::super::xml::parse(
            br#"
            <a:srgbClr xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" val="808080">
                <a:gamma/><a:alpha val="50%"/><a:invGamma/>
            </a:srgbClr>
        "#,
        )
        .unwrap();
        let base = drawing_rgb(&node).unwrap();
        let (rgb, alpha) = drawing_transforms(&node, (base, 1.)).unwrap();
        assert!((rgb[0] - base[0]).abs() < 1e-12);
        assert_eq!(alpha, 0.5);
        assert!((srgb_gamma(0.5) - 0.735_356_983).abs() < 1e-9);
    }

    #[test]
    fn drawing_presets_resolve_extended_names_and_aliases() {
        assert_eq!(drawing_preset_rgb("aliceBlue"), Some([240, 248, 255]));
        assert_eq!(drawing_preset_rgb("dkBlue"), Some([0, 0, 139]));
        assert_eq!(drawing_preset_rgb("dkBlue"), drawing_preset_rgb("darkBlue"));
        assert_eq!(drawing_preset_rgb("medPurple"), Some([147, 112, 219]));
        assert_eq!(drawing_preset_rgb("notAColor"), None);
    }

    #[test]
    fn drawing_complement_keeps_saturation_and_luminance() {
        let color = super::super::xml::parse(
            br#"
            <a:srgbClr xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" val="FF8000">
              <a:comp/><a:alpha val="25%"/>
            </a:srgbClr>"#,
        )
        .unwrap();
        let (rgb, alpha) = drawing_transforms(&color, (drawing_rgb(&color).unwrap(), 1.)).unwrap();
        assert_eq!(rgb.map(|value| (value * 255.).round() as u8), [0, 127, 255]);
        assert_eq!(alpha, 0.25);
    }

    #[test]
    fn drawing_color_handles_hsl_transforms_and_linear_rgb() {
        let parse = |xml: &str| super::super::xml::parse(xml.as_bytes()).unwrap();
        let color = parse(
            r#"<a:srgbClr xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" val="FF0000"><a:hueOff val="7200000"/><a:satMod val="50000"/><a:alpha val="25000"/></a:srgbClr>"#,
        );
        let (rgb, alpha) = drawing_transforms(&color, (drawing_rgb(&color).unwrap(), 1.)).unwrap();
        assert_eq!(
            rgb.map(|channel| (channel * 255.).round() as u8),
            [64, 191, 64]
        );
        assert_eq!(alpha, 0.25);
        let hsl = parse(
            r#"<a:hslClr xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" hue="14400000" sat="100000" lum="50000"/>"#,
        );
        assert_eq!(drawing_rgb(&hsl), Some([0., 0., 1.]));
        let linear = parse(
            r#"<a:scrgbClr xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" r="50000" g="50000" b="50000"/>"#,
        );
        assert_eq!(
            drawing_rgb(&linear)
                .unwrap()
                .map(|channel| (channel * 255.).round() as u8),
            [188; 3]
        );
    }
}
