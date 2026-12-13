use crate::{formats, model::*};

const TEAL: [u8; 3] = [15, 86, 99];

fn line(text: &str, size: f32, bold: bool) -> Paragraph {
    Paragraph {
        text: text.into(),
        style: Style {
            size,
            bold,
            color: if bold { TEAL } else { [38, 49, 62] },
            ..Default::default()
        },
        format: ParagraphFormat {
            before: if bold { 12. } else { 0. },
            after: Some(9.),
            line: Some(ParagraphLineSpacing::Multiple(1.25)),
            kinsoku: Some(true),
            pagination: ParagraphPagination {
                keep_next: bold,
                ..Default::default()
            },
            ..Default::default()
        },
        page_break_before: false,
    }
}

fn heading(text: &str) -> Paragraph {
    let mut p = line(text, 15., true);
    p.format.outline_level = Some(0);
    p
}

pub(super) fn create() -> crate::Result<Document> {
    let mut doc = Document::new(Kind::Document);
    doc.title = "月次報告書".into();
    doc.print.paper = "A4".into();
    let mut date = line("2027年2月5日", 11., false);
    date.format.alignment = ParagraphAlignment::Right;
    let mut page_two = heading("04　課題と対応方針");
    page_two.page_break_before = true;
    doc.content = Content::Text(vec![
        date,
        line("月次営業報告書", 24., true),
        line(
            "2027年1月分　　青葉デザイン株式会社　営業部　山田 花子",
            11.,
            false,
        ),
        heading("01　今月の概要"),
        line(
            "売上高は計画を30万円上回り、630万円となりました。既存顧客からの追加発注が伸び、法人営業の売上高は計画の115％に達しました。",
            11.,
            false,
        ),
        heading("02　部門別の売上実績"),
        line(
            "対象期間　2027年1月1日～1月31日　　単位　万円（税抜）",
            10.,
            false,
        ),
        heading("03　主な取り組み"),
        line(
            "法人営業では、昨年の納品先12社を訪問しました。うち4社から追加発注を受け、合計45万円の売上につながりました。",
            11.,
            false,
        ),
        line(
            "店舗では新製品の展示を開始しました。来店客から寄せられた質問を集め、接客用の資料に反映しました。",
            11.,
            false,
        ),
        page_two,
        line(
            "オンライン販売は計画を15万円下回りました。商品ページへの訪問数は前月並みでしたが、購入手続きの途中で離脱する人が増えました。",
            11.,
            false,
        ),
        line(
            "問い合わせの多い送料と納期を商品ページに明記し、変更の前後で購入完了率を比較します。",
            11.,
            false,
        ),
        heading("05　来月の対応計画"),
        line("担当者は毎週月曜日に進捗を共有します。", 10., false),
        heading("06　承認をお願いしたい事項"),
        line(
            "店舗の展示を2月末まで延長し、追加の印刷費として3万円を使用したいと考えています。2月10日までにご承認をお願いします。",
            11.,
            false,
        ),
        line("次回報告日　2027年3月5日", 11., false),
    ]);
    add_table(
        &mut doc,
        14,
        &[
            ["対応項目", "担当者", "期限", "確認方法"],
            ["商品ページ改訂", "佐藤", "2月12日", "購入完了率"],
            ["既存顧客訪問", "山田", "2月19日", "受注件数"],
            ["展示の効果測定", "鈴木", "2月26日", "来店者数"],
        ],
        false,
    )?;
    add_table(
        &mut doc,
        6,
        &[
            ["部門", "計画", "実績", "差額"],
            ["法人営業", "300", "345", "＋45"],
            ["店舗", "180", "180", "0"],
            ["オンライン", "120", "105", "－15"],
            ["合計", "600", "630", "＋30"],
        ],
        true,
    )?;
    doc.dirty = true;
    Ok(doc)
}

fn add_table(
    doc: &mut Document,
    after: usize,
    rows: &[[&str; 4]],
    numeric: bool,
) -> crate::Result<()> {
    let start = formats::docx_tables::insert(doc, after, rows.len(), 4)?;
    let Content::Text(ps) = &mut doc.content else {
        unreachable!()
    };
    for (r, row) in rows.iter().enumerate() {
        for (c, value) in row.iter().enumerate() {
            let cell = &mut ps[start + r * 4 + c];
            cell.text = (*value).into();
            cell.format.before = 4.;
            cell.format.after = Some(4.);
            if c == 0 {
                cell.format.table_cant_split = Some(true);
                if r == 0 {
                    cell.format.table_header = Some(true);
                }
            }
            if r == 0 || numeric && r + 1 == rows.len() {
                cell.style.bold = true;
                cell.style.color = TEAL;
                cell.format.word_shading = Some([221, 239, 239]);
                cell.format.word_shading_edited = true;
            }
            if c > 0 {
                cell.format.alignment = if numeric && r > 0 {
                    ParagraphAlignment::Right
                } else {
                    ParagraphAlignment::Center
                };
            }
        }
    }
    let package = formats::docx::write(doc)?;
    doc.word_document_xml = Some(std::sync::Arc::new(
        String::from_utf8(package.parts["word/document.xml"].clone()).map_err(|e| e.to_string())?,
    ));
    Ok(())
}

#[test]
fn report_round_trip() {
    let doc = create().unwrap();
    assert!(doc.path.is_none() && doc.dirty);
    let reopened = formats::docx::read(formats::docx::write(&doc).unwrap()).unwrap();
    assert_eq!(doc.text(), reopened.text());
    let Content::Text(ps) = &reopened.content else {
        panic!()
    };
    assert_eq!(ps.len(), 54);
    assert_eq!(ps[25].text, "630");
    assert_eq!(ps[25].format.alignment, ParagraphAlignment::Right);
    assert!(ps[30].page_break_before);
    assert_eq!(
        crate::layout::pages(&reopened, &mut crate::layout::TextEngine::default())
            .unwrap()
            .len(),
        2
    );
}
