use std::path::{Path, PathBuf};
use std::sync::OnceLock;

// Freeze the document font source before any of the per-format caches are built.
static PORTABLE: OnceLock<Option<cosmic_text::fontdb::Database>> = OnceLock::new();

pub fn portable_enabled() -> bool {
    PORTABLE.get().is_some_and(Option::is_some)
}

pub fn use_portable_fonts() -> Result<(), String> {
    let mut db = cosmic_text::fontdb::Database::new();
    for path in paths() {
        db.load_font_file(path)
            .map_err(|err| format!("{}: {err}", path.display()))?;
    }
    if db.faces().next().is_none() {
        return Err(
            "同梱フォントが見つかりません。配布版の fonts フォルダーを確認してください。".into(),
        );
    }
    prefer_portable_fonts(&mut db, paths());
    PORTABLE
        .set(Some(db))
        .map_err(|_| "フォント設定は起動時に一度だけ指定できます。".to_owned())
}

pub(crate) fn document_database() -> cosmic_text::fontdb::Database {
    if let Some(db) = PORTABLE.get_or_init(|| None) {
        return db.clone();
    }
    let mut database = cosmic_text::fontdb::Database::new();
    database.load_system_fonts();
    load_portable_fonts(&mut database);
    database
}

pub(crate) fn families() -> &'static [String] {
    static FAMILIES: OnceLock<Vec<String>> = OnceLock::new();
    FAMILIES.get_or_init(|| {
        let database = document_database();
        database
            .faces()
            .flat_map(|face| &face.families)
            .map(|(name, _)| name)
            .filter(|name| {
                !name.is_empty() && name.len() <= 128 && !name.chars().any(char::is_control)
            })
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    })
}

pub(crate) fn canonical_family(name: &str) -> Option<&'static str> {
    let families = families();
    resolve_named_family(name, |candidate| {
        families
            .binary_search_by(|family| family.as_str().cmp(candidate))
            .ok()
            .map(|index| &families[index])
            .or_else(|| {
                families
                    .iter()
                    .find(|family| family.eq_ignore_ascii_case(candidate))
            })
            .map(String::as_str)
    })
}

pub(crate) fn text_family(name: &str) -> cosmic_text::Family<'_> {
    let name = name.trim();
    generic_family(name)
        .unwrap_or_else(|| cosmic_text::Family::Name(canonical_family(name).unwrap_or(name)))
}

pub(crate) fn generic_family(name: &str) -> Option<cosmic_text::Family<'static>> {
    use cosmic_text::Family;
    let name = name.trim();
    Some(if name.eq_ignore_ascii_case("sans-serif") {
        Family::SansSerif
    } else if name.eq_ignore_ascii_case("serif") {
        Family::Serif
    } else if name.eq_ignore_ascii_case("monospace") {
        Family::Monospace
    } else if name.eq_ignore_ascii_case("cursive") {
        Family::Cursive
    } else if name.eq_ignore_ascii_case("fantasy") {
        Family::Fantasy
    } else {
        return None;
    })
}

pub(crate) fn document_sans_serif(db: &cosmic_text::fontdb::Database) -> Option<&str> {
    use cosmic_text::fontdb::{Family, Query};
    let id = db
        .query(&Query {
            families: &[Family::SansSerif],
            ..Default::default()
        })
        .or_else(|| {
            // A system database may point its generic family at an absent
            // font even when a usable sans face is installed.
            ["Arial", "DejaVu Sans", "Noto Sans", "Noto Sans CJK JP", "Ubuntu"]
                .into_iter()
                .find_map(|name| query_named_face(db, name, Query::default()))
        })?;
    db.face(id)?.families.first().map(|(name, _)| name.as_str())
}

pub(crate) fn editor_font(style: &crate::model::Style) -> iced::Font {
    use iced::font::{Family, Style, Weight};
    let name = style.font.trim();
    let family = match name.to_ascii_lowercase().as_str() {
        "sans-serif" => Family::SansSerif,
        "serif" => Family::Serif,
        "monospace" => Family::Monospace,
        "cursive" => Family::Cursive,
        "fantasy" => Family::Fantasy,
        _ => canonical_family(name).map_or(iced::Font::DEFAULT.family, Family::Name),
    };
    iced::Font {
        family,
        weight: if style.bold {
            Weight::Bold
        } else {
            Weight::Normal
        },
        style: if style.italic {
            Style::Italic
        } else {
            Style::Normal
        },
        ..iced::Font::DEFAULT
    }
}

fn resolve_named_family<T>(name: &str, mut find: impl FnMut(&str) -> Option<T>) -> Option<T> {
    let name = name.trim();
    // Windows uses @ on the vertical name of a face. The font's family metadata
    // can list only the unprefixed name.
    let unprefixed = name.strip_prefix('@');
    find(name)
        .or_else(|| unprefixed.and_then(&mut find))
        .or_else(|| compatible_family(unprefixed.unwrap_or(name)).and_then(find))
}

fn compatible_family(name: &str) -> Option<&'static str> {
    Some(match name.to_ascii_lowercase().as_str() {
        "calibri" | "calibri light" => "Carlito",
        "arial" => "Liberation Sans",
        "times new roman" => "Liberation Serif",
        "courier new" => "Liberation Mono",
        "hiragino sans" | "hiragino kaku gothic pro" | "hiragino kaku gothic pron"
        | "hiragino kaku gothic std" | "hiragino kaku gothic stdn" | "ヒラギノ角ゴシック"
        | "ヒラギノ角ゴ pro" | "ヒラギノ角ゴ pron" | "ヒラギノ角ゴ std"
        | "ヒラギノ角ゴ stdn" => "Noto Sans CJK JP",
        "hiragino mincho pro" | "hiragino mincho pron" | "ヒラギノ明朝 pro"
        | "ヒラギノ明朝 pron" => "Noto Serif CJK JP",
        "hiragino sans gb" => "Noto Sans CJK SC",
        "hiragino sans tc" => "Noto Sans CJK TC",
        "yu gothic" | "yu gothic ui" | "游ゴシック" | "meiryo" | "メイリオ" | "ms gothic"
        | "ms pgothic" | "ms ui gothic" | "ＭＳ ゴシック" | "ＭＳ Ｐゴシック" => "Noto Sans CJK JP",
        "yu mincho" | "ms mincho" | "ms pmincho" | "游明朝" | "ＭＳ 明朝" | "ＭＳ Ｐ明朝" => {
            "Noto Serif CJK JP"
        }
        "simsun" | "nsimsun" | "宋体" | "新宋体" => "Noto Serif CJK SC",
        "simhei" | "黑体" | "microsoft yahei" | "microsoft yahei ui" | "微软雅黑" => {
            "Noto Sans CJK SC"
        }
        "mingliu" | "pmingliu" | "細明體" | "新細明體" => "Noto Serif CJK TC",
        "mingliu_hkscs" | "mingliu_hkscs-extb" | "細明體_hkscs" => "Noto Serif CJK HK",
        "microsoft jhenghei" | "microsoft jhenghei ui" | "微軟正黑體" => "Noto Sans CJK TC",
        "batang" | "batangche" | "바탕" | "바탕체" => "Noto Serif CJK KR",
        "malgun gothic" | "맑은 고딕" | "gulim" | "굴림" | "dotum" | "돋움" => "Noto Sans CJK KR",
        _ => return None,
    })
}

pub(crate) fn query_named_face(
    db: &cosmic_text::fontdb::Database,
    name: &str,
    query: cosmic_text::fontdb::Query<'_>,
) -> Option<cosmic_text::fontdb::ID> {
    use cosmic_text::fontdb::{Family, Query};
    let find = |name: &str| {
        db.query(&Query {
            families: &[Family::Name(name)],
            ..query
        })
    };
    resolve_named_family(name, |candidate| {
        find(candidate).or_else(|| {
            let family = db
                .faces()
                .flat_map(|face| &face.families)
                .find(|(family, _)| family.eq_ignore_ascii_case(candidate))?;
            find(&family.0)
        })
    })
}

/// Fonts supplied with the portable application, in addition to OS fonts.
pub fn paths() -> &'static [PathBuf] {
    static PATHS: OnceLock<Vec<PathBuf>> = OnceLock::new();
    PATHS.get_or_init(|| {
        #[cfg(test)]
        if let Some(directory) = std::env::var_os("WXELE_TEST_PACKAGED_FONT_DIR") {
            return font_paths(Path::new(&directory));
        }
        let Ok(executable) = std::env::current_exe() else {
            return Vec::new();
        };
        let Some(parent) = executable.parent() else {
            return Vec::new();
        };
        let directory = if cfg!(target_os = "macos") && parent.ends_with("Contents/MacOS") {
            parent.join("../Resources/fonts")
        } else {
            parent.join("fonts")
        };
        font_paths(&directory)
    })
}

pub(crate) fn load_portable_fonts(db: &mut cosmic_text::fontdb::Database) {
    let paths = paths();
    for path in paths {
        let _ = db.load_font_file(path);
    }
    prefer_portable_fonts(db, paths);
}

pub(crate) fn font_system() -> cosmic_text::FontSystem {
    if let Some(db) = PORTABLE.get_or_init(|| None) {
        return cosmic_text::FontSystem::new_with_locale_and_db("ja-JP".into(), db.clone());
    }
    let mut fonts = cosmic_text::FontSystem::new_with_fonts(
        paths()
            .iter()
            .cloned()
            .map(cosmic_text::fontdb::Source::File),
    );
    prefer_portable_fonts(fonts.db_mut(), paths());
    fonts
}

/// Prefer packaged faces over installed revisions of those same faces.
pub(crate) fn prefer_portable_fonts(db: &mut cosmic_text::fontdb::Database, paths: &[PathBuf]) {
    use cosmic_text::fontdb::Source;
    const GENERIC_FAMILIES: [&str; 3] = ["DejaVu Sans", "Liberation Serif", "Liberation Mono"];
    let is_packaged = |face: &cosmic_text::fontdb::FaceInfo| match &face.source {
        Source::File(path) | Source::SharedFile(path, _) => paths.contains(path),
        Source::Binary(_) => false,
    };
    let mut packaged_names = std::collections::BTreeSet::new();
    let mut packaged_regular = [false; GENERIC_FAMILIES.len()];
    for face in db.faces().filter(|face| is_packaged(face)) {
        if !face.post_script_name.is_empty() {
            packaged_names.insert(face.post_script_name.clone());
        }
        if face.style == cosmic_text::fontdb::Style::Normal
            && face.weight == cosmic_text::fontdb::Weight::NORMAL
        {
            for (present, family) in packaged_regular.iter_mut().zip(GENERIC_FAMILIES) {
                *present |= face.families.iter().any(|(name, _)| name == family);
            }
        }
    }
    let duplicates: Vec<_> = db
        .faces()
        .filter(|face| !is_packaged(face) && packaged_names.contains(&face.post_script_name))
        .map(|face| face.id)
        .collect();
    for id in duplicates {
        db.remove_face(id);
    }
    let [sans, serif, mono] = GENERIC_FAMILIES;
    if packaged_regular[0] {
        db.set_sans_serif_family(sans);
    }
    if packaged_regular[1] {
        db.set_serif_family(serif);
    }
    if packaged_regular[2] {
        db.set_monospace_family(mono);
    }
}

fn font_paths(directory: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<_> = std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ["ttf", "ttc", "otf", "otc"]
                        .iter()
                        .any(|kind| ext.eq_ignore_ascii_case(kind))
                })
                && path.is_file()
        })
        .collect();
    paths.sort_unstable();
    paths
}

#[test]
fn windows_vertical_names_resolve_before_portable_substitution() {
    let find = |name: &str| match name {
        "MS Gothic" => Some("installed"),
        "Noto Sans CJK JP" => Some("portable"),
        _ => None,
    };
    assert_eq!(resolve_named_family("@MS Gothic", find), Some("installed"));
    assert_eq!(resolve_named_family("@MS PGothic", find), Some("portable"));
    assert_eq!(
        resolve_named_family("@MS Gothic", |name| {
            if name == "@MS Gothic" {
                Some("vertical face")
            } else {
                find(name)
            }
        }),
        Some("vertical face")
    );
    assert_eq!(
        resolve_named_family("@Example CJK", |name| (name == "Example CJK").then_some(1)),
        Some(1)
    );
}

#[test]
fn calibri_light_uses_carlito_when_the_requested_face_is_unavailable() {
    let portable = |name: &str| (name == "Carlito").then_some("Carlito");
    assert_eq!(resolve_named_family(" Calibri Light ", portable), Some("Carlito"));
    assert_eq!(
        resolve_named_family("Calibri Light", |name| {
            (name == "Calibri Light")
                .then_some("Calibri Light")
                .or_else(|| portable(name))
        }),
        Some("Calibri Light")
    );
}

#[test]
fn packaged_cjk_face_wins_without_replacing_other_regional_faces() {
    use cosmic_text::fontdb::{
        Database, FaceInfo, Family, ID, Language, Query, Source, Stretch, Style, Weight,
    };
    let mut db = Database::new();
    let packaged = PathBuf::from("fonts/NotoSansCJK-Regular.ttc");
    let face = |path: &Path, region: &str| FaceInfo {
        id: ID::dummy(),
        source: Source::File(path.into()),
        index: 0,
        families: vec![(
            format!("Noto Sans CJK {region}"),
            Language::English_UnitedStates,
        )],
        post_script_name: format!("NotoSansCJK{region}-Regular"),
        style: Style::Normal,
        weight: Weight::NORMAL,
        stretch: Stretch::Normal,
        monospaced: false,
    };
    let installed = db.push_face_info(face(Path::new("system/NotoSansCJK-Regular.ttc"), "JP"));
    let korean = db.push_face_info(face(Path::new("system/NotoSansCJK-Regular.ttc"), "KR"));
    let japanese = db.push_face_info(face(&packaged, "JP"));
    db.set_sans_serif_family("Missing system default");
    assert_eq!(document_sans_serif(&db), Some("Noto Sans CJK JP"));
    prefer_portable_fonts(&mut db, &[packaged]);
    assert!(db.face(installed).is_none());
    for (name, expected) in [("Noto Sans CJK JP", japanese), ("Noto Sans CJK KR", korean)] {
        assert_eq!(
            db.query(&Query {
                families: &[Family::Name(name)],
                ..Query::default()
            }),
            Some(expected)
        );
    }
}
