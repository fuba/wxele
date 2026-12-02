use iced::advanced::text::{self, editor::Editor as _, highlighter::Highlighter as _};
#[test]
fn iced_editor_shapes_initial_unicode_content() {
    type Editor = <iced::Renderer as text::Renderer>::Editor;
    let mut editor = Editor::with_text("Initial text 日本語\nTiếng Việt 한국어");
    let mut highlighter = text::highlighter::PlainText::new(&());
    editor.update(
        iced::Size::new(800., 500.),
        iced::Font::DEFAULT,
        iced::Pixels(16.),
        text::LineHeight::default(),
        text::Wrapping::Word,
        &mut highlighter,
    );
    let runs = editor.buffer().layout_runs().collect::<Vec<_>>();
    eprintln!(
        "runs {} glyphs {}",
        runs.len(),
        runs.iter().map(|r| r.glyphs.len()).sum::<usize>()
    );
    assert!(runs.iter().map(|r| r.glyphs.len()).sum::<usize>() > 15);
}

#[test]
fn shaped_editor_snapshot_survives_owner_replacement() {
    type Editor = <iced::Renderer as text::Renderer>::Editor;
    let mut editor = Editor::with_text("Initial text 日本語");
    let mut highlighter = text::highlighter::PlainText::new(&());
    editor.update(
        iced::Size::new(800., 500.),
        iced::Font::DEFAULT,
        iced::Pixels(16.),
        text::LineHeight::default(),
        text::Wrapping::Word,
        &mut highlighter,
    );
    let reference = editor.downgrade();
    editor.perform(text::editor::Action::Edit(text::editor::Edit::Insert('X')));
    drop(editor);
    let snapshot = reference
        .upgrade()
        .expect("render replay must retain the original shaped buffer");
    assert!(
        snapshot
            .buffer()
            .layout_runs()
            .map(|r| r.glyphs.len())
            .sum::<usize>()
            > 10
    );
    assert!(snapshot.buffer().lines[0].text().starts_with("Initial"));
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires the release fonts directory"]
fn italic_single_line_input_keeps_cjk_and_latin_glyphs() {
    use iced::advanced::{graphics::text as graphics, text::Paragraph as _};
    use iced::font;
    use std::path::PathBuf;

    type Paragraph = <iced::Renderer as text::Renderer>::Paragraph;
    let font_dir = PathBuf::from(std::env::var_os("WXELE_TEST_PACKAGED_FONT_DIR").unwrap());
    {
        let mut fonts = graphics::font_system().write().unwrap();
        let mut db = graphics::cosmic_text::fontdb::Database::new();
        for name in ["DejaVuSans.ttf", "NotoSansCJK-Regular.ttc"] {
            db.load_font_data(std::fs::read(font_dir.join(name)).unwrap());
        }
        db.set_sans_serif_family("DejaVu Sans");
        *fonts.raw() =
            graphics::cosmic_text::FontSystem::new_with_locale_and_db("ja-JP".into(), db);
    }
    let content = "東京 Tiếng Việt 한국어";
    let paragraph = Paragraph::with_text(text::Text {
        content,
        bounds: iced::Size::new(800., 40.),
        size: iced::Pixels(20.),
        line_height: text::LineHeight::default(),
        font: iced::Font {
            style: font::Style::Italic,
            ..iced::Font::DEFAULT
        },
        align_x: text::Alignment::Left,
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    });
    let runs: Vec<_> = paragraph.buffer().layout_runs().collect();
    assert_eq!(runs.len(), 1);
    for glyph in runs[0].glyphs {
        assert_ne!(
            glyph.glyph_id,
            0,
            "missing {:?}",
            &content[glyph.start..glyph.end]
        );
    }
    for expected in ["東", "T", "한"] {
        assert!(
            runs[0]
                .glyphs
                .iter()
                .any(|glyph| { content[glyph.start..glyph.end].contains(expected) })
        );
    }
    assert!(runs[0].glyphs.iter().any(|glyph| {
        content[glyph.start..glyph.end].contains('東')
            && glyph
                .cache_key_flags
                .contains(graphics::cosmic_text::CacheKeyFlags::FAKE_ITALIC)
    }));
}
