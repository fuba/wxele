use super::{Element, Package, Result, colors, resolve_part};
use std::collections::BTreeMap;
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
pub(super) const FONT_ATTRIBUTES: [(&str, &str); 4] = [
    ("w:ascii", "w:asciiTheme"),
    ("w:hAnsi", "w:hAnsiTheme"),
    ("w:eastAsia", "w:eastAsiaTheme"),
    ("w:cs", "w:cstheme"),
];
fn child<'a>(e: &'a Element, name: &str, namespace: &str) -> Option<&'a Element> {
    e.elements()
        .find(|c| c.namespace_uri() == Some(namespace) && c.local() == name)
}
pub(super) fn related_part(
    package: &Package,
    kind: &str,
    fallback: &str,
) -> Result<Option<String>> {
    let mut path = None;
    if package.parts.contains_key("word/_rels/document.xml.rels") {
        let root = package.get("word/_rels/document.xml.rels")?;
        let uri =
            format!("http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}");
        for rel in root.elements().filter(|r| {
            r.namespace_uri()
                == Some("http://schemas.openxmlformats.org/package/2006/relationships")
                && r.local() == "Relationship"
                && r.attr("Type") == Some(uri.as_str())
        }) {
            if rel.attr("TargetMode") == Some("External") {
                return Err(format!("外部の Word {kind} パーツは読み込めません"));
            }
            if path.is_some() {
                return Err(format!("Word {kind} パーツの参照が重複しています"));
            }
            path = Some(resolve_part(
                "word/document.xml",
                rel.attr("Target")
                    .ok_or("Word パーツの参照先がありません")?,
            )?);
        }
    }
    Ok(path.or_else(|| {
        package
            .parts
            .contains_key(fallback)
            .then(|| fallback.to_string())
    }))
}
#[derive(Default)]
struct Fonts {
    latin: Option<String>,
    east_asia: Option<String>,
    complex: Option<String>,
    scripts: BTreeMap<String, String>,
}
impl Fonts {
    fn read(root: &Element) -> Self {
        let font = |name| {
            child(root, name, A)
                .and_then(|e| e.attr("typeface"))
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let mut fonts = Self {
            latin: font("latin"),
            east_asia: font("ea"),
            complex: font("cs"),
            ..Self::default()
        };
        for font in root
            .elements()
            .filter(|e| e.namespace_uri() == Some(A) && e.local() == "font")
        {
            if let (Some(script), Some(face)) = (font.attr("script"), font.attr("typeface"))
                && !face.is_empty()
            {
                fonts.scripts.insert(script.into(), face.into());
            }
        }
        fonts
    }
    fn resolve(&self, region: usize, language: Option<&str>) -> Option<&str> {
        if let Some(language) = language
            && let Some(script) = language_script(language)
            && let Some(face) = self.scripts.get(script)
        {
            return Some(face);
        }
        match region {
            1 => self.east_asia.as_deref(),
            2 => self.complex.as_deref(),
            _ => self.latin.as_deref(),
        }
    }
}
pub(super) fn language_script(language: &str) -> Option<&'static str> {
    let language = language.trim().to_ascii_lowercase();
    let mut subtags = language.split(['-', '_']);
    let base = subtags.next()?;
    Some(match base {
        "ja" => "Jpan",
        "ko" => "Hang",
        "vi" => "Viet",
        "zh" => {
            let mut regional_script = "Hans";
            for subtag in subtags.take_while(|subtag| subtag.len() > 1) {
                match subtag {
                    "hans" => return Some("Hans"),
                    "hant" => return Some("Hant"),
                    "tw" | "hk" | "mo" => regional_script = "Hant",
                    _ => {}
                }
            }
            regional_script
        }
        "ar" | "fa" | "ur" => "Arab",
        "he" | "yi" => "Hebr",
        "th" => "Thai",
        "hi" | "mr" | "ne" => "Deva",
        "en" | "fr" | "de" | "es" | "it" | "pt" | "nl" | "id" | "ms" | "tr" | "pl" | "sv"
        | "da" | "fi" | "cs" | "hu" | "ro" => "Latn",
        "ru" | "uk" | "bg" => "Cyrl",
        "el" => "Grek",
        _ => return None,
    })
}

#[test]
fn chinese_theme_script_uses_language_subtags_before_extensions() {
    for (language, expected) in [
        ("zh-TW-u-nu-hanidec", "Hant"),
        ("zh-HK-x-custom", "Hant"),
        ("zh-Hans-TW", "Hans"),
        ("zh-Hant-CN", "Hant"),
        ("zh-CN-x-hant", "Hans"),
        (" zh_MO ", "Hant"),
    ] {
        assert_eq!(language_script(language), Some(expected), "{language}");
    }
}
#[derive(Default)]
pub(super) struct Theme {
    colors: BTreeMap<String, [u8; 3]>,
    mapping: BTreeMap<String, String>,
    major: Fonts,
    minor: Fonts,
    languages: [Option<String>; 3],
}
impl Theme {
    pub(super) fn read(package: &Package) -> Result<Self> {
        let mut theme = Self::default();
        if let Some(path) = related_part(package, "theme", "word/theme/theme1.xml")? {
            let root = package.get(&path)?;
            if root.namespace_uri() != Some(A) || root.local() != "theme" {
                return Err("Word テーマの名前空間が不正です".into());
            }
            if let Some(elements) = child(&root, "themeElements", A) {
                if let Some(scheme) = child(elements, "clrScheme", A) {
                    for entry in scheme.elements().filter(|e| e.namespace_uri() == Some(A)) {
                        let color = entry
                            .elements()
                            .filter(|c| c.namespace_uri() == Some(A))
                            .find_map(|c| match c.local() {
                                "srgbClr" => c.attr("val"),
                                "sysClr" => c.attr("lastClr"),
                                _ => None,
                            })
                            .filter(|s| s.len() == 6 && s.is_ascii())
                            .and_then(colors::rgb);
                        if let Some(color) = color {
                            theme.colors.insert(entry.local().into(), color);
                        }
                    }
                }
                if let Some(scheme) = child(elements, "fontScheme", A) {
                    if let Some(fonts) = child(scheme, "majorFont", A) {
                        theme.major = Fonts::read(fonts);
                    }
                    if let Some(fonts) = child(scheme, "minorFont", A) {
                        theme.minor = Fonts::read(fonts);
                    }
                }
            }
        }
        if let Some(path) = related_part(package, "settings", "word/settings.xml")? {
            let root = package.get(&path)?;
            if root.namespace_uri() != Some(W) || root.local() != "settings" {
                return Err("Word 設定の名前空間が不正です".into());
            }
            if let Some(languages) = child(&root, "themeFontLang", W) {
                for (index, attribute) in ["w:val", "w:eastAsia", "w:bidi"].iter().enumerate() {
                    theme.languages[index] = languages.attr(attribute).map(str::to_string);
                }
            }
            if let Some(mapping) = child(&root, "clrSchemeMapping", W) {
                for (role, attribute) in [
                    ("background1", "w:bg1"),
                    ("text1", "w:t1"),
                    ("background2", "w:bg2"),
                    ("text2", "w:t2"),
                    ("accent1", "w:accent1"),
                    ("accent2", "w:accent2"),
                    ("accent3", "w:accent3"),
                    ("accent4", "w:accent4"),
                    ("accent5", "w:accent5"),
                    ("accent6", "w:accent6"),
                    ("hyperlink", "w:hyperlink"),
                    ("followedHyperlink", "w:followedHyperlink"),
                ] {
                    if let Some(value) = mapping.attr(attribute) {
                        theme.mapping.insert(role.into(), value.into());
                    }
                }
            }
        }
        Ok(theme)
    }
    pub(super) fn color(&self, property: &Element) -> Option<[u8; 3]> {
        self.resolve_color(property, ["w:themeColor", "w:themeTint", "w:themeShade"])
    }
    pub(super) fn fill(&self, property: &Element) -> Option<[u8; 3]> {
        self.resolve_color(
            property,
            ["w:themeFill", "w:themeFillTint", "w:themeFillShade"],
        )
    }
    pub(super) fn drawing_colors(&self) -> BTreeMap<String, [u8; 3]> {
        let mut colors = self.colors.clone();
        for (drawing, word) in [
            ("bg1", "background1"),
            ("tx1", "text1"),
            ("bg2", "background2"),
            ("tx2", "text2"),
            ("hlink", "hyperlink"),
            ("folHlink", "followedHyperlink"),
            ("accent1", "accent1"),
            ("accent2", "accent2"),
            ("accent3", "accent3"),
            ("accent4", "accent4"),
            ("accent5", "accent5"),
            ("accent6", "accent6"),
        ] {
            if let Some(color) = self.scheme_color(word) {
                colors.insert(drawing.into(), color);
            }
        }
        colors
    }

    fn scheme_color(&self, name: &str) -> Option<[u8; 3]> {
        let name = self.mapping.get(name).map(String::as_str).unwrap_or(name);
        let name = match name {
            "dark1" | "text1" => "dk1",
            "light1" | "background1" => "lt1",
            "dark2" | "text2" => "dk2",
            "light2" | "background2" => "lt2",
            "hyperlink" => "hlink",
            "followedHyperlink" => "folHlink",
            _ => name,
        };
        self.colors.get(name).copied()
    }

    fn resolve_color(&self, property: &Element, [role, tint, shade]: [&str; 3]) -> Option<[u8; 3]> {
        let color = self.scheme_color(property.attr(role)?)?;
        let byte = |name| {
            property
                .attr(name)
                .filter(|s| s.len() == 2 && s.is_ascii())
                .and_then(|s| u8::from_str_radix(s, 16).ok())
        };
        if let Some(tint) = byte(tint) {
            Some(colors::tint(color, 1. - tint as f64 / 255.))
        } else if let Some(shade) = byte(shade) {
            Some(colors::tint(color, shade as f64 / 255. - 1.))
        } else {
            Some(color)
        }
    }
    pub(super) fn font(&self, token: &str) -> Option<&str> {
        let (collection, suffix) = if let Some(suffix) = token.strip_prefix("major") {
            (&self.major, suffix)
        } else {
            (&self.minor, token.strip_prefix("minor")?)
        };
        let region = match suffix {
            "Ascii" | "HAnsi" => 0,
            "EastAsia" => 1,
            "Bidi" => 2,
            _ => return None,
        };
        collection.resolve(region, self.languages[region].as_deref())
    }

    pub(super) fn apply(&self, properties: &mut Element) {
        if let Some(color) = properties.child_mut("color")
            && let Some(rgb) = self.color(color)
        {
            color.set(
                "w:val",
                &format!("{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]),
            );
        }
        if let Some(underline) = properties.child_ns_mut("u", W)
            && let Some([red, green, blue]) = self.color(underline)
        {
            underline.set("w:color", &format!("{red:02X}{green:02X}{blue:02X}"));
        }
        if let Some(fonts) = properties.child_mut("rFonts") {
            for (attribute, theme_attribute) in FONT_ATTRIBUTES {
                if let Some(face) = fonts
                    .attr(theme_attribute)
                    .and_then(|token| self.font(token))
                {
                    fonts.set(attribute, face);
                }
            }
        }
    }
}
