use crate::{formats, model::*};

pub(super) fn create() -> crate::Result<Document> {
    use ParagraphAlignment::{Center, Left, Right};
    let mut doc = Document::new(Kind::Document);
    doc.title = "案内状".into();
    doc.print.paper = "A4".into();
    let mut lines = Vec::new();
    let mut add = |text: &str, alignment, size: f32, bold: bool, before: f32, after: f32| {
        lines.push(Paragraph {
            text: text.into(),
            format: ParagraphFormat {
                alignment,
                before,
                after: Some(after),
                kinsoku: Some(true),
                ..Default::default()
            },
            page_break_before: false,
            style: Style {
                size,
                bold,
                color: if bold { [20, 74, 90] } else { [32, 44, 52] },
                ..Default::default()
            },
        });
    };
    add("2027年1月15日", Right, 11., false, 0., 14.);
    add("お取引先各位", Left, 12., false, 0., 10.);
    add("青葉デザイン株式会社", Right, 11., false, 0., 4.);
    add("営業部　山田 花子", Right, 11., false, 0., 18.);
    add("新製品発表会のご案内", Center, 20., true, 8., 22.);
    add(
        "　平素より格別のお引き立てを賜り、厚く御礼申し上げます。",
        Left,
        11.,
        false,
        0.,
        6.,
    );
    add(
        "　このたび、春の新製品発表会を開催いたします。当日は、開発担当者が製品の特長をご紹介します。会場では実際に製品をお試しいただけます。",
        Left,
        11.,
        false,
        0.,
        6.,
    );
    add(
        "　ご多用の折とは存じますが、ぜひご参加くださいますようお願い申し上げます。",
        Left,
        11.,
        false,
        0.,
        16.,
    );
    add("記", Center, 12., true, 0., 16.);
    add(
        "　日　時　　2027年2月18日（木）14時～16時（13時30分開場）",
        Left,
        11.,
        false,
        0.,
        12.,
    );
    add(
        "　会　場　　青葉会館　2階　多目的ホール",
        Left,
        11.,
        false,
        0.,
        12.,
    );
    add("　参加費　　無料", Left, 11., false, 0., 12.);
    add(
        "　申　込　　2月5日（金）までに会社名と参加者名をお知らせください。",
        Left,
        11.,
        false,
        0.,
        12.,
    );
    add(
        "　連絡先　　営業部　山田　event@example.com",
        Left,
        11.,
        false,
        0.,
        14.,
    );
    add("以上", Right, 11., false, 0., 0.);
    doc.content = Content::Text(lines);
    let venue = "青葉会館";
    let start = doc.text().find(venue).ok_or("会場名が見つかりません")?;
    formats::word_selection::edit_ruby_reading(
        &mut doc,
        start..start + venue.len(),
        Some("あおばかいかん"),
    )?;
    doc.dirty = true;
    Ok(doc)
}

#[test]
fn invitation_reopens_with_venue_and_alignment() {
    let mut doc = create().unwrap();
    assert!(doc.dirty && doc.path.is_none());
    let path = std::env::temp_dir().join(format!("{}.docx", new_chart_id()));
    formats::save(&mut doc, &path).unwrap();
    let reopened = formats::open(&path);
    std::fs::remove_file(path).unwrap();
    let reopened = reopened.unwrap();
    assert_eq!(doc.text(), reopened.text());
    let Content::Text(lines) = &reopened.content else {
        unreachable!()
    };
    assert_eq!(lines[0].format.alignment, ParagraphAlignment::Right);
    assert_eq!(lines[4].format.alignment, ParagraphAlignment::Center);
    assert!(lines[4].style.bold);
    assert!(lines[10].text.contains("青葉会館"));
}
