use std::path::Path;
use wxele::{formats, model::*};
const LINES: [&str; 5] = [
    "前🦀後 / A❤️B / X👩‍💻Y",
    "日本語 中文 한국어 / Tiếng Việt",
    "NFC é / NFD e\u{301} / ✈️ / 🇯🇵 / 👍🏽",
    "繰返し 🦀🦀 / 家族 👨‍👩‍👧‍👦",
    "結合 q\u{301} e\u{31f} / 重ね q\u{301}\u{323}",
];
pub fn generate(dir: &Path) -> wxele::Result<()> {
    let mut word = Document::new(Kind::Document);
    word.set_text(&LINES.join("\n"));
    if let Content::Text(paragraphs) = &mut word.content {
        for p in paragraphs {
            p.style.font = "Yu Gothic".into();
            p.style.size = 14.;
        }
    }
    formats::save(&mut word, &dir.join("絵文字と文字情報の文書.docx"))?;
    let mut book = Document::new(Kind::Spreadsheet);
    if let Content::Sheets(sheets) = &mut book.content {
        let sheet = &mut sheets[0];
        for (i, line) in LINES.iter().enumerate() {
            let cell = sheet.cells.entry(address(i as u32 + 1, 1)).or_default();
            cell.input = (*line).into();
            cell.style.font = "Yu Gothic".into();
            cell.style.size = 14.;
            sheet.heights.insert(i as u32 + 1, 32.);
        }
        sheet.widths.insert(1, 500.);
        sheet.print.range = "A1:A5".into();
    }
    book.recalculate();
    formats::save(&mut book, &dir.join("絵文字と文字情報の表計算.xlsx"))?;
    let mut deck = Document::new(Kind::Presentation);
    if let Content::Slides(slides) = &mut deck.content {
        slides[0].title = "絵文字と文字情報".into();
        slides[0].body = LINES.join("\n");
    }
    formats::save(&mut deck, &dir.join("絵文字と文字情報のスライド.pptx"))?;
    Ok(())
}
