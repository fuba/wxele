use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use wxele::{
    formats::{self, Element, Package},
    model::*,
};
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const THEME_PART: &str = "word/palette/custom.xml";
const SETTINGS_PART: &str = "word/prefs/settings.xml";
const STYLES_PART: &str = "word/format/styles.xml";
const THEME: &str = r#"<d:theme xmlns:d="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:f="urn:foreign" name="Test"><d:themeElements><d:clrScheme name="Colors"><d:dk1><d:sysClr val="windowText" lastClr="112233"/></d:dk1><d:lt1><d:srgbClr val="FFFFFF"/></d:lt1><d:accent1><f:srgbClr val="FF0000"/><d:srgbClr val="4F81BD"/></d:accent1><d:accent2><d:srgbClr val="C0504D"/></d:accent2><d:hlink><d:srgbClr val="008844"/></d:hlink></d:clrScheme><d:fontScheme name="Fonts">
<d:majorFont><d:latin typeface="Major Latin"/><d:ea typeface="Major EA"/><d:cs typeface="Major CS"/><d:font script="Jpan" typeface="Major Jpan"/><d:font script="Hans" typeface="Major Hans"/><d:font script="Hant" typeface="Major Hant"/><d:font script="Hang" typeface="Major Hang"/><d:font script="Viet" typeface="Major Viet"/><d:font script="Arab" typeface="Major Arab"/></d:majorFont>
<d:minorFont><d:latin typeface="Minor Latin"/><d:ea typeface="Minor EA"/><d:cs typeface="Minor CS"/><d:font script="Jpan" typeface="Minor Jpan"/><d:font script="Hans" typeface="Minor Hans"/><d:font script="Hant" typeface="Minor Hant"/><d:font script="Hang" typeface="Minor Hang"/><d:font script="Viet" typeface="Minor Viet"/><d:font script="Arab" typeface="Minor Arab"/></d:minorFont>
</d:fontScheme><d:fmtScheme name="Effects"/></d:themeElements></d:theme>"#;
const SETTINGS: &str = r#"<word:settings xmlns:word="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><word:themeFontLang word:val="en-US" word:eastAsia="ja-JP" word:bidi="ar-SA"/><word:clrSchemeMapping word:t1="accent2" word:accent6="accent1"/></word:settings>"#;
const STYLES: &str = r#"<s:styles xmlns:s="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><s:docDefaults><s:rPrDefault><s:rPr><s:rFonts s:asciiTheme="minorAscii" s:hAnsiTheme="minorHAnsi" s:eastAsiaTheme="minorEastAsia" s:cstheme="minorBidi"/><s:sz s:val="24"/><s:color s:val="000000" s:themeColor="text1"/></s:rPr></s:rPrDefault></s:docDefaults><s:style s:type="paragraph" s:styleId="Heading"><s:rPr><s:rFonts s:asciiTheme="majorAscii" s:hAnsiTheme="majorHAnsi" s:eastAsiaTheme="majorEastAsia" s:cstheme="majorBidi"/><s:color s:val="000000" s:themeColor="accent1" s:themeTint="99"/><s:b/><s:sz s:val="40"/></s:rPr></s:style></s:styles>"#;
const DOCUMENT: &str = r#"<word:document xmlns:word="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><word:body>
<word:p><word:r><word:t>English</word:t></word:r></word:p>
<word:p><word:pPr><word:pStyle word:val="Heading"/></word:pPr><word:r><word:t>日本語</word:t></word:r></word:p>
<word:p><word:r><word:rPr><word:rFonts word:ascii="Direct Latin" word:hAnsi="Direct Vietnamese" word:eastAsia="Direct CJK"/><word:color word:val="123456"/></word:rPr><word:t>Tiếng Việt</word:t></word:r></word:p>
<word:p><word:r><word:rPr><word:rFonts word:asciiTheme="majorAscii"/><word:color word:val="FFFFFF" word:themeColor="accent2" word:themeShade="BF"/></word:rPr><word:t>Shade</word:t></word:r></word:p>
<word:p><word:r><word:rPr><word:color word:val="000000" word:themeColor="accent1" word:themeTint="99" word:themeShade="00"/></word:rPr><word:t>Tint wins</word:t></word:r></word:p>
<word:p><word:r><word:rPr><word:color word:val="000000" word:themeColor="accent6"/></word:rPr><word:t>Mapped accent</word:t></word:r></word:p>
<word:p><word:r><word:rPr><word:color word:val="000000" word:themeColor="hyperlink"/></word:rPr><word:t>Link</word:t></word:r></word:p>
<word:p><word:r><word:rPr><word:rFonts word:ascii="Cached font" word:asciiTheme="invalid"/><word:color word:val="556677" word:themeColor="invalid"/></word:rPr><word:t>Cached</word:t></word:r></word:p>
<word:p><word:r><word:rPr><word:rFonts word:cstheme="majorBidi"/></word:rPr><word:t>العربية</word:t></word:r></word:p>
<word:sectPr/></word:body></word:document>"#;
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "wxele-word-theme-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        if let Ok(entries) = std::fs::read_dir(&self.0) {
            for entry in entries.flatten() {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        let _ = std::fs::remove_dir(&self.0);
    }
}
fn fixture(
    temp: &Temp,
    name: &str,
    settings: Option<&str>,
    styles: Option<&str>,
    theme: Option<&str>,
    document: &str,
) -> PathBuf {
    let path = temp.0.join(name);
    formats::save(&mut Document::new(Kind::Document), &path).unwrap();
    let mut package = Package::read(&path).unwrap();
    package
        .parts
        .insert("word/document.xml".into(), document.as_bytes().to_vec());
    let mut rels = package.get("word/_rels/document.xml.rels").unwrap();
    let mut types = package.get("[Content_Types].xml").unwrap();
    for (kind, part, content, typ) in [
        (
            "theme",
            THEME_PART,
            theme,
            "application/vnd.openxmlformats-officedocument.theme+xml",
        ),
        (
            "settings",
            SETTINGS_PART,
            settings,
            "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml",
        ),
        (
            "styles",
            STYLES_PART,
            styles,
            "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml",
        ),
    ] {
        if let Some(content) = content {
            package
                .parts
                .insert(part.into(), content.as_bytes().to_vec());
            rels.push(Element::new("Relationship").with("Id",kind).with("Type",&format!("http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}")).with("Target",part.strip_prefix("word/").unwrap()));
            types.push(
                Element::new("Override")
                    .with("PartName", &format!("/{part}"))
                    .with("ContentType", typ),
            );
        }
    }
    package.put("word/_rels/document.xml.rels", &rels);
    package.put("[Content_Types].xml", &types);
    package.write(&path).unwrap();
    path
}
fn paragraphs(doc: &Document) -> &[Paragraph] {
    let Content::Text(p) = &doc.content else {
        panic!()
    };
    p
}

#[test]
fn theme_roles_fonts_tint_and_shade_resolve_after_style_inheritance() {
    let t = Temp::new();
    let path = fixture(
        &t,
        "theme.docx",
        Some(SETTINGS),
        Some(STYLES),
        Some(THEME),
        DOCUMENT,
    );
    let doc = formats::open(&path).unwrap();
    let p = paragraphs(&doc);
    assert_eq!(p[0].style.font, "Minor Latin");
    assert_eq!(p[0].style.color, [0xC0, 0x50, 0x4D]);
    assert_eq!(p[1].style.font, "Major Jpan");
    assert!(p[1].style.bold);
    assert_eq!(p[1].style.size, 20.);
    assert_eq!(p[1].style.color, [0x95, 0xB3, 0xD7]);
    assert_eq!(p[2].style.font, "Direct Vietnamese");
    assert_eq!(p[2].style.color, [0x12, 0x34, 0x56]);
    assert_eq!(p[3].style.font, "Major Latin");
    // Full-precision HSL rounds to 953735. The Microsoft example's cached
    // 943634 has a one-unit quantization difference in each RGB channel.
    assert_eq!(p[3].style.color, [0x95, 0x37, 0x35]);
    assert!(
        p[3].style
            .color
            .into_iter()
            .zip([0x94u8, 0x36, 0x34])
            .all(|(a, b)| a.abs_diff(b) <= 1)
    );
    assert_eq!(p[4].style.color, [0x95, 0xB3, 0xD7]);
    assert_eq!(p[5].style.color, [0x4F, 0x81, 0xBD]);
    assert_eq!(p[6].style.color, [0, 0x88, 0x44]);
    assert_eq!(p[7].style.color, [0x55, 0x66, 0x77]);
    assert_eq!(p[7].style.font, "Cached font");
    assert_eq!(p[8].style.font, "Major Arab");
}

#[test]
fn language_mapping_covers_cjk_vietnamese_and_absent_language_defaults() {
    let t = Temp::new();
    for (index, (language, expected)) in [
        ("zh-CN", "Major Hans"),
        ("zh-Hans-HK", "Major Hans"),
        ("zh-Hant", "Major Hant"),
        ("zh-TW", "Major Hant"),
        ("ko-KR", "Major Hang"),
    ]
    .into_iter()
    .enumerate()
    {
        let settings = SETTINGS.replace("ja-JP", language);
        let path = fixture(
            &t,
            &format!("lang-{index}.docx"),
            Some(&settings),
            Some(STYLES),
            Some(THEME),
            DOCUMENT,
        );
        assert_eq!(
            paragraphs(&formats::open(&path).unwrap())[1].style.font,
            expected
        );
    }
    for (index, (language, expected)) in [("ja-JP", "Minor Jpan"), ("vi-VN", "Minor Viet")]
        .into_iter()
        .enumerate()
    {
        let settings = SETTINGS.replace("en-US", language);
        let path = fixture(
            &t,
            &format!("latin-{index}.docx"),
            Some(&settings),
            Some(STYLES),
            Some(THEME),
            DOCUMENT,
        );
        assert_eq!(
            paragraphs(&formats::open(&path).unwrap())[0].style.font,
            expected
        );
    }
    let path = fixture(
        &t,
        "defaults.docx",
        None,
        Some(STYLES),
        Some(THEME),
        DOCUMENT,
    );
    assert_eq!(
        paragraphs(&formats::open(&path).unwrap())[1].style.font,
        "Major EA"
    );
    let settings = SETTINGS.replace("ja-JP", "ko-KR");
    let jamo = DOCUMENT.replace("日本語", "\u{1100}\u{1161}");
    let path = fixture(
        &t,
        "jamo.docx",
        Some(&settings),
        Some(STYLES),
        Some(THEME),
        &jamo,
    );
    assert_eq!(
        paragraphs(&formats::open(&path).unwrap())[1].style.font,
        "Major Hang"
    );
}

#[test]
fn text_edits_keep_theme_style_settings_and_cached_attributes_intact() {
    let t = Temp::new();
    let path = fixture(
        &t,
        "preserve.docx",
        Some(SETTINGS),
        Some(STYLES),
        Some(THEME),
        DOCUMENT,
    );
    let mut doc = formats::open(&path).unwrap();
    let expected = paragraphs(&doc)
        .iter()
        .map(|p| p.style.clone())
        .collect::<Vec<_>>();
    doc.set_text(&doc.text().replacen("English", "Edited English", 1));
    for i in 0..3 {
        let output = t.0.join(format!("preserve-{i}.docx"));
        formats::save(&mut doc, &output).unwrap();
        let package = Package::read(&output).unwrap();
        for (part, bytes) in [
            (THEME_PART, THEME),
            (SETTINGS_PART, SETTINGS),
            (STYLES_PART, STYLES),
        ] {
            assert_eq!(package.parts[part], bytes.as_bytes());
        }
        let root = package.get("word/document.xml").unwrap();
        let ps = root
            .child("body")
            .unwrap()
            .elements()
            .filter(|p| p.local() == "p")
            .collect::<Vec<_>>();
        assert!(ps[0].child("r").unwrap().child("rPr").is_none());
        assert_eq!(
            ps[3]
                .child("r")
                .unwrap()
                .child("rPr")
                .unwrap()
                .child("color")
                .unwrap()
                .attr("w:val"),
            Some("FFFFFF")
        );
        doc = formats::open(&output).unwrap();
        assert_eq!(
            paragraphs(&doc)
                .iter()
                .map(|p| p.style.clone())
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn explicit_font_and_rgb_edits_override_inherited_theme_without_changing_other_parts() {
    let t = Temp::new();
    let path = fixture(
        &t,
        "override.docx",
        Some(SETTINGS),
        Some(STYLES),
        Some(THEME),
        DOCUMENT,
    );
    let mut doc = formats::open(&path).unwrap();
    let Content::Text(p) = &mut doc.content else {
        panic!()
    };
    p[1].style.font = "Yu Gothic".into();
    p[1].style.color = [7, 19, 31];
    let expected = p[1].style.clone();
    p[8].style.font = "Direct Complex Script".into();
    let expected_complex = p[8].style.clone();
    for i in 0..3 {
        let output = t.0.join(format!("override-{i}.docx"));
        formats::save(&mut doc, &output).unwrap();
        let package = Package::read(&output).unwrap();
        assert_eq!(package.parts[THEME_PART], THEME.as_bytes());
        assert_eq!(package.parts[STYLES_PART], STYLES.as_bytes());
        doc = formats::open(&output).unwrap();
        assert_eq!(paragraphs(&doc)[1].style, expected);
        assert_eq!(paragraphs(&doc)[8].style, expected_complex);
    }
}

#[test]
fn theme_without_styles_and_missing_theme_caches_and_endpoint_colors_are_safe() {
    let t = Temp::new();
    let xml = format!(
        r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:rPr><w:rFonts w:ascii="Cached" w:asciiTheme="majorAscii"/><w:color w:val="ABCDEF" w:themeColor="dark1"/></w:rPr><w:t>Latin</w:t></w:r></w:p></w:body></w:document>"#
    );
    let path = fixture(&t, "no-theme.docx", None, None, None, &xml);
    let doc = formats::open(&path).unwrap();
    assert_eq!(paragraphs(&doc)[0].style.font, "Cached");
    assert_eq!(paragraphs(&doc)[0].style.color, [0xAB, 0xCD, 0xEF]);
    let path = fixture(&t, "theme-only.docx", None, None, Some(THEME), &xml);
    let doc = formats::open(&path).unwrap();
    assert_eq!(paragraphs(&doc)[0].style.font, "Major Latin");
    assert_eq!(paragraphs(&doc)[0].style.color, [0x11, 0x22, 0x33]);
    for (i, (attribute, expected)) in [
        ("w:themeTint=\"00\"", [255, 255, 255]),
        ("w:themeShade=\"00\"", [0, 0, 0]),
        ("w:themeTint=\"FF\"", [0x11, 0x22, 0x33]),
        ("w:themeShade=\"FF\"", [0x11, 0x22, 0x33]),
    ]
    .into_iter()
    .enumerate()
    {
        let xml = xml.replace(
            "w:themeColor=\"dark1\"",
            &format!("w:themeColor=\"dark1\" {attribute}"),
        );
        let path = fixture(
            &t,
            &format!("endpoint-{i}.docx"),
            None,
            None,
            Some(THEME),
            &xml,
        );
        assert_eq!(
            paragraphs(&formats::open(&path).unwrap())[0].style.color,
            expected
        );
    }
}

#[test]
fn external_or_invalid_theme_parts_are_not_loaded() {
    let t = Temp::new();
    let path = fixture(
        &t,
        "external.docx",
        Some(SETTINGS),
        Some(STYLES),
        Some(THEME),
        DOCUMENT,
    );
    let mut package = Package::read(&path).unwrap();
    let mut rels = package.get("word/_rels/document.xml.rels").unwrap();
    rels.elements_mut()
        .find(|r| r.attr("Id") == Some("theme"))
        .unwrap()
        .set("TargetMode", "External");
    package.put("word/_rels/document.xml.rels", &rels);
    package.write(&path).unwrap();
    assert!(formats::open(&path).unwrap_err().contains("外部"));
    let path = fixture(
        &t,
        "invalid.docx",
        None,
        Some(STYLES),
        Some("<f:theme xmlns:f=\"urn:foreign\"/>"),
        DOCUMENT,
    );
    assert!(formats::open(&path).unwrap_err().contains("名前空間"));
}
