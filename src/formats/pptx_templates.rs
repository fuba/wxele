use super::*;
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MASTER: &str = "ppt/slideMasters/wxeleBlankMaster.xml";
const LAYOUT: &str = "ppt/slideLayouts/wxeleBlankLayout.xml";
pub fn ensure(p: &mut Package, root: &mut Element, rels: &mut Element) -> Result<()> {
    if p.parts.contains_key(MASTER) {
        return Ok(());
    }
    let ns = "xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";
    let tree = "<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr></p:spTree>";
    let master = format!(
        "<p:sldMaster {ns}><p:cSld name=\"Wxele Blank\">{tree}</p:cSld><p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/><p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle/><p:bodyStyle/><p:otherStyle/></p:txStyles></p:sldMaster>"
    );
    let layout = format!(
        "<p:sldLayout {ns} type=\"blank\" preserve=\"1\"><p:cSld name=\"Blank\">{tree}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"
    );
    p.put(MASTER, &super::xml::parse(master.as_bytes())?);
    p.put(LAYOUT, &super::xml::parse(layout.as_bytes())?);
    let relationships = |items: &[(&str, &str, &str)]| {
        let mut e = Element::new("Relationships").with(
            "xmlns",
            "http://schemas.openxmlformats.org/package/2006/relationships",
        );
        for (id, kind, target) in items {
            e.push(
                Element::new("Relationship")
                    .with("Id", id)
                    .with("Type", &format!("{REL}/{kind}"))
                    .with("Target", target),
            );
        }
        e
    };
    p.put(
        "ppt/slideMasters/_rels/wxeleBlankMaster.xml.rels",
        &relationships(&[
            (
                "rId1",
                "slideLayout",
                "../slideLayouts/wxeleBlankLayout.xml",
            ),
            ("rId2", "theme", "../theme/wxeleTheme.xml"),
        ]),
    );
    p.put(
        "ppt/slideLayouts/_rels/wxeleBlankLayout.xml.rels",
        &relationships(&[(
            "rId1",
            "slideMaster",
            "../slideMasters/wxeleBlankMaster.xml",
        )]),
    );
    let colors = [
        ("dk1", "182B30"),
        ("lt1", "FFFFFF"),
        ("dk2", "344858"),
        ("lt2", "F3F6F7"),
        ("accent1", "127D6D"),
        ("accent2", "4385BE"),
        ("accent3", "CF9639"),
        ("accent4", "9D6BA8"),
        ("accent5", "D36C63"),
        ("accent6", "6FA2A0"),
        ("hlink", "0563C1"),
        ("folHlink", "954F72"),
    ]
    .iter()
    .map(|(name, c)| format!("<a:{name}><a:srgbClr val=\"{c}\"/></a:{name}>"))
    .collect::<String>();
    let font = "<a:latin typeface=\"Arial\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/><a:font script=\"Jpan\" typeface=\"Yu Gothic\"/><a:font script=\"Hang\" typeface=\"Malgun Gothic\"/><a:font script=\"Hans\" typeface=\"Microsoft YaHei\"/><a:font script=\"Hant\" typeface=\"Microsoft JhengHei\"/>";
    let fill = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    let line = format!(
        "<a:ln w=\"12700\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\">{fill}<a:prstDash val=\"solid\"/></a:ln>"
    );
    let effect = "<a:effectStyle><a:effectLst/></a:effectStyle>";
    let theme = format!(
        "<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Wxele\"><a:themeElements><a:clrScheme name=\"Wxele\">{colors}</a:clrScheme><a:fontScheme name=\"Wxele\"><a:majorFont>{font}</a:majorFont><a:minorFont>{font}</a:minorFont></a:fontScheme><a:fmtScheme name=\"Wxele\"><a:fillStyleLst>{}</a:fillStyleLst><a:lnStyleLst>{}</a:lnStyleLst><a:effectStyleLst>{}</a:effectStyleLst><a:bgFillStyleLst>{}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>",
        fill.repeat(3),
        line.repeat(3),
        effect.repeat(3),
        fill.repeat(3)
    );
    p.put(
        "ppt/theme/wxeleTheme.xml",
        &super::xml::parse(theme.as_bytes())?,
    );
    for (part, typ) in [
        (MASTER, "slideMaster"),
        (LAYOUT, "slideLayout"),
        ("ppt/theme/wxeleTheme.xml", "theme"),
    ] {
        add_type(
            p,
            &format!("/{part}"),
            &if typ == "theme" {
                "application/vnd.openxmlformats-officedocument.theme+xml".into()
            } else {
                format!("application/vnd.openxmlformats-officedocument.presentationml.{typ}+xml")
            },
        )?;
    }
    let master_rid = (1..)
        .map(|n| format!("rId{n}"))
        .find(|id| !rels.elements().any(|r| r.attr("Id") == Some(id)))
        .unwrap();
    rels.push(
        Element::new("Relationship")
            .with("Id", &master_rid)
            .with("Type", &format!("{REL}/slideMaster"))
            .with("Target", "slideMasters/wxeleBlankMaster.xml"),
    );
    let mut ids = root
        .child("sldMasterIdLst")
        .cloned()
        .unwrap_or_else(|| Element::new("p:sldMasterIdLst"));
    let id = ids
        .elements()
        .filter_map(|e| e.attr("id").and_then(|s| s.parse::<u32>().ok()))
        .max()
        .unwrap_or(2147483647)
        .saturating_add(1);
    ids.push(
        Element::new("p:sldMasterId")
            .with("id", &id.to_string())
            .with("r:id", &master_rid),
    );
    root.remove("sldMasterIdLst");
    root.children.insert(0, Node::Element(ids));
    Ok(())
}
pub fn attach(p: &mut Package, part: &str) {
    let (dir, file) = part.rsplit_once('/').unwrap();
    let key = format!("{dir}/_rels/{file}.rels");
    let mut rels = p.get(&key).unwrap_or_else(|_| {
        Element::new("Relationships").with(
            "xmlns",
            "http://schemas.openxmlformats.org/package/2006/relationships",
        )
    });
    if !rels
        .elements()
        .any(|e| e.attr("Type") == Some(&format!("{REL}/slideLayout")))
    {
        rels.push(
            Element::new("Relationship")
                .with("Id", "rId1")
                .with("Type", &format!("{REL}/slideLayout"))
                .with("Target", "../slideLayouts/wxeleBlankLayout.xml"),
        );
        p.put(&key, &rels);
    }
}
