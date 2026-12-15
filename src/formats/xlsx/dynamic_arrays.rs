use super::*;

const PART: &str = "xl/metadata.xml";
const XDA: &str = "http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray";

/// cm and t are one-based. The future metadata record v is zero-based.
pub(super) fn indices(package: &Package, rels: &Element) -> Result<BTreeSet<usize>> {
    let mut ids = BTreeSet::new();
    let Some(path) = linked_workbook_part(rels, "sheetMetadata", "セルメタデータ")? else {
        return Ok(ids);
    };
    let metadata = package.get(&path)?;
    let Some(types) = metadata.child_ns("metadataTypes", NS) else { return Ok(ids) };
    let Some(kind) = types.elements().filter(|e| is_sheet_element(e, "metadataType"))
        .position(|e| e.attr("name") == Some("XLDAPR")) else { return Ok(ids) };
    let Some(future) = metadata.elements().find(|e|
        is_sheet_element(e, "futureMetadata") && e.attr("name") == Some("XLDAPR")
    ) else { return Ok(ids) };
    let dynamic: BTreeSet<_> = future.elements().filter(|e| is_sheet_element(e, "bk"))
        .enumerate().filter_map(|(index, block)| {
            block.child_ns("extLst", NS)?.elements().any(|ext|
                is_sheet_element(ext, "ext") && ext.child_ns("dynamicArrayProperties", XDA)
                    .is_some_and(|p| matches!(p.attr("fDynamic"), Some("1" | "true")))
            ).then_some(index)
        }).collect();
    if let Some(cells) = metadata.child_ns("cellMetadata", NS) {
        for (index, block) in cells.elements().filter(|e| is_sheet_element(e, "bk")).enumerate() {
            let mut records = block.elements();
            if let Some(rc) = records.next()
                && records.next().is_none() && is_sheet_element(rc, "rc")
                && rc.attr("t").and_then(|v| v.parse().ok()) == Some(kind + 1)
                && rc.attr("v").and_then(|v| v.parse::<usize>().ok()).is_some_and(|v| dynamic.contains(&v))
            {
                ids.insert(index + 1);
            }
        }
    }
    Ok(ids)
}

pub(super) fn install(p: &mut Package) -> Result<()> {
    let xml = format!(r#"<metadata xmlns="{NS}" xmlns:xda="{XDA}">
<metadataTypes count="1"><metadataType name="XLDAPR" minSupportedVersion="120000" copy="1" pasteAll="1" pasteValues="1" merge="1" splitFirst="1" rowColShift="1" clearFormats="1" clearComments="1" assign="1" coerce="1" cellMeta="1"/></metadataTypes>
<futureMetadata name="XLDAPR" count="1"><bk><extLst><ext uri="{{bdbb8cdc-fa1e-496e-a857-3c3f30c029c3}}"><xda:dynamicArrayProperties fDynamic="1" fCollapsed="0"/></ext></extLst></bk></futureMetadata>
<cellMetadata count="1"><bk><rc t="1" v="0"/></bk></cellMetadata>
</metadata>"#);
    p.parts.insert(PART.into(), xml.into_bytes());
    super::super::xlsx_header_images::add_relationship(p, "xl/workbook.xml", PART, "sheetMetadata")?;
    add_type(p, "/xl/metadata.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheetMetadata+xml")
}

/// Drop only cached followers. Styles and the original inputs remain available
/// to the differential writer, including when a result contracts on reopening.
pub(super) fn restore(sheet: &mut Sheet, anchors: Vec<String>) {
    let mut budget = crate::sheet_clipboard::MAX_CELLS;
    for anchor in anchors {
        let Some(&(a, b, z, d)) = sheet.result_ranges.get(&anchor) else { continue };
        if a == 0 || b == 0 || z > 1_048_576 || d > 16_384 {
            continue;
        }
        let size = u64::from(z - a + 1) * u64::from(d - b + 1);
        if size > budget || parse_address(&anchor) != Some((a, b))
            || !sheet.cells.get(&anchor).is_some_and(|master| master.input.starts_with('=')
                && !master.input.contains('[') && !needs_saved_result(&master.input))
        {
            continue;
        }
        budget -= size;
        if (a..=z).any(|row| (b..=d).any(|col| {
            let key = address(row, col);
            key != anchor && (sheet.result_ranges.contains_key(&key)
                || sheet.cells.get(&key).is_some_and(|cell| cell.input.starts_with('=')))
        })) {
            continue;
        }
        for row in a..=z {
            for col in b..=d {
                if (row, col) != (a, b)
                    && let Some(cell) = sheet.cells.get_mut(&address(row, col))
                {
                    cell.input.clear();
                }
            }
        }
        if let Some(area) = sheet.result_ranges.remove(&anchor) {
            sheet.spill_ranges.insert(anchor, area);
        }
    }
}

#[test]
fn dynamic_indices_follow_metadata_links_and_exclude_other_records() {
    let mut package = Package::default();
    let rels = super::super::xml::parse(br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
        <Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sheetMetadata" Target="custom/metadata.xml"/>
    </Relationships>"#).unwrap();
    let xml = format!(r#"<metadata xmlns="{NS}" xmlns:x="{XDA}">
        <metadataTypes count="2"><metadataType name="OTHER"/><metadataType name="XLDAPR"/></metadataTypes>
        <futureMetadata name="XLDAPR" count="2">
           <bk><extLst><ext><x:dynamicArrayProperties fDynamic="0"/></ext></extLst></bk>
           <bk><extLst><ext><x:dynamicArrayProperties fDynamic="true"/></ext></extLst></bk>
        </futureMetadata>
        <cellMetadata count="4">
            <bk><rc t="1" v="1"/></bk>
            <bk><rc t="2" v="0"/></bk>
            <bk><rc t="2" v="1"/></bk>
            <bk><rc t="2" v="1"/><rc t="1" v="1"/></bk>
        </cellMetadata>
    </metadata>"#);
    package.parts.insert("xl/custom/metadata.xml".into(), xml.into_bytes());
    assert_eq!(indices(&package, &rels).unwrap(), BTreeSet::from([3]));
}
