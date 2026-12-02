use super::*;
use crate::formats;

fn members(sheet: &Sheet, group: u32) -> BTreeSet<(u8, String, usize)> {
    sheet
        .grouped_shapes
        .iter()
        .filter(|member| member.shape.z_order == group)
        .map(|member| {
            (
                0,
                member.shape.source_id.clone().unwrap_or_default(),
                member.order,
            )
        })
        .chain(
            sheet
                .grouped_pictures
                .iter()
                .filter(|member| member.picture.z_order == group)
                .map(|member| {
                    (
                        1,
                        member.picture.source_id.clone().unwrap_or_default(),
                        member.order,
                    )
                }),
        )
        .chain(
            sheet
                .grouped_charts
                .iter()
                .filter(|member| member.chart.z_order == group)
                .map(|member| {
                    (
                        2,
                        member.chart.source_part.clone().unwrap_or_default(),
                        member.order,
                    )
                }),
        )
        .collect()
}

pub(super) fn apply(doc: &mut Document, before: &Document, sheet: usize, edit: Edit) -> Result<()> {
    let Content::Sheets(original) = &before.content else {
        unreachable!()
    };
    if !original
        .iter()
        .any(|sheet| sheet.group_placements().next().is_some())
    {
        return Ok(());
    }
    let placements = original[sheet]
        .group_placements()
        .map(|(order, (anchor, _))| (order, anchor.clone()))
        .collect::<BTreeMap<_, _>>();
    let mut removed = Vec::new();
    for (order, mut anchor) in placements {
        let Content::Sheets(sheets) = &doc.content else {
            unreachable!()
        };
        if !edit.anchor(&mut anchor, &sheets[sheet])? {
            removed.push(order);
            continue;
        }
        let expected = members(&sheets[sheet], order);
        let update = formats::relocate_group(doc, sheet, order, &anchor, None)?;
        let Content::Sheets(sheets) = &mut doc.content else {
            unreachable!()
        };
        update(&mut sheets[sheet]);
        if members(&sheets[sheet], order) != expected {
            return Err(
                "グループの移動で読み取れないメンバーがあるため行列編集を中止しました".into(),
            );
        }
    }
    // All source anchors were validated above. Enable the existing ID-based
    // removal path while materializing this sheet, then import its true flags.
    let mut staged = doc.clone();
    let Content::Sheets(sheets) = &mut staged.content else {
        unreachable!()
    };
    sheets[sheet].source_drawings_supported = true;
    staged = formats::materialize_sheet_edit(&staged)?;
    // Removing in descending order keeps the remaining source anchor indices valid.
    for order in removed.into_iter().rev() {
        staged = formats::remove_drawing_group(&staged, sheet, order)?;
    }
    *doc = staged;
    Ok(())
}
