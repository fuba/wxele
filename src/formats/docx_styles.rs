use super::{Element, Package, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
pub(super) const RUN_FONT_SLOTS: [(&str, &str); 4] = [
    ("w:ascii", "w:asciiTheme"),
    ("w:hAnsi", "w:hAnsiTheme"),
    ("w:eastAsia", "w:eastAsiaTheme"),
    ("w:cs", "w:cstheme"),
];
type StyledParagraph<'a, 's> = (&'a Element, Rc<[&'s Element]>);

#[derive(Default)]
pub(super) struct Styles {
    pub(super) theme: super::docx_theme::Theme,
    definitions: BTreeMap<String, Element>,
    default_paragraph: Option<String>,
    default_table: Option<String>,
    paragraph: Option<Element>,
    run: Option<Element>,
}
fn child<'a>(e: &'a Element, name: &str) -> Option<&'a Element> {
    e.elements()
        .find(|c| c.namespace_uri() == Some(W) && c.local() == name)
}
pub(super) fn on(e: &Element) -> bool {
    !matches!(e.attr("w:val").map(str::trim), Some("0" | "false" | "off"))
}
pub(super) fn first_run(e: &Element) -> Option<&Element> {
    fn has_text(e: &Element) -> bool {
        e.elements().any(|c| {
            if c.namespace_uri() == Some(W) {
                match c.local() {
                    "p" | "pPr" | "rPr" => return false,
                    "t" => return !c.text().is_empty(),
                    "tab" | "br" | "cr" | "noBreakHyphen" | "softHyphen" => return true,
                    _ => {}
                }
            }
            has_text(c)
        })
    }
    fn visit<'a>(e: &'a Element, fallback: &mut Option<&'a Element>) -> Option<&'a Element> {
        for c in e.elements() {
            if c.namespace_uri() == Some(W) {
                if c.local() == "r" {
                    if fallback.is_none() {
                        *fallback = Some(c);
                    }
                    if has_text(c) {
                        return Some(c);
                    }
                    continue;
                }
                if matches!(c.local(), "p" | "pPr" | "rPr") {
                    continue;
                }
            }
            if let Some(run) = visit(c, fallback) {
                return Some(run);
            }
        }
        None
    }
    let mut fallback = None;
    visit(e, &mut fallback).or(fallback)
}
impl Styles {
    pub(super) fn read(package: &Package) -> Result<Self> {
        let theme = super::docx_theme::Theme::read(package)?;
        let Some(path) = super::docx_theme::related_part(package, "styles", "word/styles.xml")?
        else {
            return Ok(Self {
                theme,
                ..Self::default()
            });
        };
        let root = package.get(&path)?;
        if root.namespace_uri() != Some(W) || root.local() != "styles" {
            return Err("Word スタイルの名前空間が不正です".into());
        }
        let mut styles = Self {
            theme,
            ..Self::default()
        };
        if let Some(defaults) = child(&root, "docDefaults") {
            styles.paragraph = child(defaults, "pPrDefault")
                .and_then(|p| child(p, "pPr"))
                .cloned();
            styles.run = child(defaults, "rPrDefault")
                .and_then(|p| child(p, "rPr"))
                .cloned();
        }
        for definition in root
            .elements()
            .filter(|e| e.namespace_uri() == Some(W) && e.local() == "style")
        {
            let Some(id) = definition.attr("w:styleId") else {
                continue;
            };
            if !matches!(
                definition.attr("w:type"),
                Some("paragraph" | "character" | "table")
            ) {
                continue;
            }
            if matches!(definition.attr("w:default"), Some("1" | "true" | "on")) {
                match definition.attr("w:type") {
                    Some("paragraph") => styles.default_paragraph = Some(id.into()),
                    Some("table") => styles.default_table = Some(id.into()),
                    _ => {}
                }
            }
            if styles
                .definitions
                .insert(id.into(), definition.clone())
                .is_some()
            {
                return Err(format!("Word スタイル ID が重複しています: {id}"));
            }
        }
        Ok(styles)
    }
    pub(super) fn table_chain(&self, id: Option<&str>) -> Result<Vec<&Element>> {
        self.chain(id.or(self.default_table.as_deref()), "table")
    }
    pub(super) fn table_defaults(&self, table: &Element) -> Result<Vec<&Element>> {
        let id = child(table, "tblPr")
            .and_then(|properties| child(properties, "tblStyle"))
            .and_then(|style| style.attr("w:val"));
        Ok(self
            .table_chain(id)?
            .into_iter()
            .flat_map(|style| {
                std::iter::once(style).chain(style.elements().filter(|e| {
                    e.namespace_uri() == Some(W)
                        && e.local() == "tblStylePr"
                        && e.attr("w:type") == Some("wholeTable")
                }))
            })
            .collect())
    }

    pub(super) fn body_styles<'a, 's>(
        &'s self,
        root: &'a Element,
    ) -> Result<Vec<StyledParagraph<'a, 's>>> {
        use super::docx_tables::{TableRegions, conditional_flags, conditional_layers};
        struct CellContext<'a, 's> {
            conditions: &'a TableRegions,
            layers: &'a [Vec<&'s Element>; 12],
            position: [usize; 2],
            last: [bool; 2],
            row_flags: [Option<bool>; 12],
            cell_flags: [Option<bool>; 12],
        }
        fn walk<'a, 's>(
            styles: &'s Styles,
            element: &'a Element,
            base: &Rc<[&'s Element]>,
            cell: Option<&CellContext<'_, 's>>,
            result: &mut Vec<StyledParagraph<'a, 's>>,
        ) -> Result<()> {
            if element.namespace_uri() == Some(W) {
                match element.local() {
                    "p" => {
                        let mut layers = Rc::clone(base);
                        if let Some(cell) = cell {
                            let regions = cell.conditions.resolve(
                                cell.position,
                                cell.last,
                                cell.row_flags,
                                cell.cell_flags,
                                conditional_flags(child(element, "pPr")),
                            );
                            let overrides = regions
                                .into_iter()
                                .zip(cell.layers)
                                .filter(|(enabled, _)| *enabled)
                                .flat_map(|(_, layers)| layers.iter().copied())
                                .filter(|layer| {
                                    child(layer, "pPr").is_some() || child(layer, "rPr").is_some()
                                });
                            let mut overrides = overrides.peekable();
                            if overrides.peek().is_some() {
                                layers = base.iter().copied().chain(overrides).collect();
                            }
                        }
                        result.push((element, layers));
                        return Ok(());
                    }
                    "tbl" => {
                        let properties = child(element, "tblPr");
                        let id = properties
                            .and_then(|p| child(p, "tblStyle"))
                            .and_then(|p| p.attr("w:val"));
                        let chain = styles.table_chain(id)?;
                        let layers = conditional_layers(&chain);
                        let base: Rc<[_]> = styles.table_defaults(element)?.into();
                        let conditions = TableRegions::new(|name| {
                            properties
                                .into_iter()
                                .chain(base.iter().rev().filter_map(|p| child(p, "tblPr")))
                                .find_map(|p| child(p, name))
                        });
                        let is_row =
                            |e: &Element| e.namespace_uri() == Some(W) && e.local() == "tr";
                        let is_cell =
                            |e: &Element| e.namespace_uri() == Some(W) && e.local() == "tc";
                        let rows = element.elements().filter(|e| is_row(e)).count();
                        let mut ri = 0;
                        for row in element.elements() {
                            if !is_row(row) {
                                walk(styles, row, &base, None, result)?;
                                continue;
                            }
                            let rp = child(row, "trPr");
                            let omit = |name| {
                                rp.and_then(|p| child(p, name))
                                    .and_then(|p| p.attr("w:val"))
                                    .and_then(|v| v.parse::<usize>().ok())
                                    .unwrap_or(0)
                            };
                            let mut column = omit("gridBefore");
                            let mut remaining = row.elements().filter(|e| is_cell(e)).count();
                            let mut cells = row.elements().peekable();
                            while let Some(tc) = cells.next() {
                                if !is_cell(tc) {
                                    walk(styles, tc, &base, None, result)?;
                                    continue;
                                }
                                let cp = child(tc, "tcPr");
                                remaining -= 1;
                                let width = |tc| {
                                    child(tc, "tcPr")
                                        .and_then(|p| child(p, "gridSpan"))
                                        .and_then(|p| p.attr("w:val"))
                                        .and_then(|v| v.parse::<usize>().ok())
                                        .filter(|&v| v > 0)
                                        .unwrap_or(1)
                                };
                                let mut end = column.saturating_add(width(tc));
                                let mut group = vec![tc];
                                if super::docx_tables::horizontal_merge(tc) == Some("restart") {
                                    while cells.peek().is_some_and(|next| {
                                        is_cell(next)
                                            && super::docx_tables::horizontal_merge(next)
                                                == Some("continue")
                                    }) {
                                        let next = cells.next().unwrap();
                                        remaining -= 1;
                                        group.push(next);
                                        end = end.saturating_add(width(next));
                                    }
                                }
                                let context = CellContext {
                                    conditions: &conditions,
                                    layers: &layers,
                                    position: [ri, column],
                                    last: [
                                        ri + 1 == rows,
                                        omit("gridAfter") == 0 && remaining == 0,
                                    ],
                                    row_flags: conditional_flags(rp),
                                    cell_flags: conditional_flags(cp),
                                };
                                for member in group {
                                    walk(styles, member, &base, Some(&context), result)?;
                                }
                                column = end;
                            }
                            ri += 1;
                        }
                        return Ok(());
                    }
                    _ => {}
                }
            }
            for child in element.elements() {
                walk(styles, child, base, cell, result)?;
            }
            Ok(())
        }
        let mut result = Vec::new();
        walk(self, root, &Rc::from([]), None, &mut result)?;
        Ok(result)
    }
    fn chain<'a>(&'a self, id: Option<&str>, kind: &str) -> Result<Vec<&'a Element>> {
        let mut chain = Vec::new();
        let mut seen = BTreeSet::new();
        let mut current = id;
        while let Some(id) = current {
            if !seen.insert(id.to_string()) || seen.len() > 256 {
                return Err(format!("Word スタイルの継承が循環または深すぎます: {id}"));
            }
            let Some(style) = self.definitions.get(id) else {
                break;
            };
            if style.attr("w:type") != Some(kind) {
                break;
            }
            chain.push(style);
            current = child(style, "basedOn").and_then(|p| p.attr("w:val"));
        }
        chain.reverse();
        Ok(chain)
    }
    pub(super) fn resolve(&self, paragraph: &Element) -> Result<Element> {
        self.resolve_run(paragraph, first_run(paragraph))
    }

    pub(super) fn note_default_size(&mut self) {
        let run = self
            .run
            .get_or_insert_with(|| Element::new("w:rPr").with("xmlns:w", W));
        if child(run, "sz").is_none() {
            run.push(run.new_child("sz").with("w:val", "18"));
        }
    }
    pub(super) fn has_explicit_ruby_run_size(&self, run: &Element) -> Result<bool> {
        self.has_ruby_run_property(run, "sz")
    }

    pub(super) fn has_ruby_run_property(&self, run: &Element, name: &str) -> Result<bool> {
        let Some(properties) = child(run, "rPr") else {
            return Ok(false);
        };
        if child(properties, name).is_some() {
            return Ok(true);
        }
        let id = child(properties, "rStyle").and_then(|style| style.attr("w:val"));
        Ok(self.chain(id, "character")?.into_iter().any(|style| {
            child(style, "rPr")
                .and_then(|properties| child(properties, name))
                .is_some()
        }))
    }

    pub(super) fn ruby_run_font_attributes(&self, run: &Element) -> Result<([bool; 4], bool)> {
        let Some(properties) = child(run, "rPr") else {
            return Ok(([false; 4], false));
        };
        let id = child(properties, "rStyle").and_then(|style| style.attr("w:val"));
        let inherited = self.chain(id, "character")?;
        let fonts = std::iter::once(properties)
            .chain(inherited.iter().filter_map(|style| child(style, "rPr")))
            .filter_map(|properties| child(properties, "rFonts"));
        Ok((
            RUN_FONT_SLOTS.map(|(font, theme)| {
                fonts
                    .clone()
                    .any(|fonts| fonts.attr(font).is_some() || fonts.attr(theme).is_some())
            }),
            fonts.clone().any(|fonts| fonts.attr("w:hint").is_some()),
        ))
    }

    pub(super) fn resolve_run(
        &self,
        paragraph: &Element,
        selected: Option<&Element>,
    ) -> Result<Element> {
        self.resolve_table_run(paragraph, selected, &[])
    }

    pub(super) fn resolve_table_run(
        &self,
        paragraph: &Element,
        selected: Option<&Element>,
        table: &[&Element],
    ) -> Result<Element> {
        let mut ppr = paragraph.new_child("pPr");
        let mut rpr = paragraph.new_child("rPr");
        if let Some(p) = &self.paragraph {
            merge(&mut ppr, p, false);
        }
        if let Some(r) = &self.run {
            merge(&mut rpr, r, false);
        }
        for layer in table {
            if let Some(p) = child(layer, "pPr") {
                merge(&mut ppr, p, false);
            }
            if let Some(r) = child(layer, "rPr") {
                merge(&mut rpr, r, true);
            }
        }
        let direct = child(paragraph, "pPr");
        let id = direct
            .and_then(|p| child(p, "pStyle"))
            .and_then(|s| s.attr("w:val"))
            .or(self.default_paragraph.as_deref());
        for style in self.chain(id, "paragraph")? {
            if let Some(p) = child(style, "pPr") {
                merge(&mut ppr, p, false);
            }
            if let Some(r) = child(style, "rPr") {
                merge(&mut rpr, r, true);
            }
        }
        if let Some(p) = direct {
            merge(&mut ppr, p, false);
        }
        if let Some(id) = id {
            ppr.push(ppr.new_child("pStyle").with("w:val", id));
        }
        let run = selected.and_then(|r| child(r, "rPr")).or_else(|| {
            if selected.is_none() {
                direct.and_then(|p| child(p, "rPr"))
            } else {
                None
            }
        });
        let id = run
            .and_then(|r| child(r, "rStyle"))
            .and_then(|r| r.attr("w:val"));
        for style in self.chain(id, "character")? {
            if let Some(r) = child(style, "rPr") {
                merge(&mut rpr, r, true);
            }
        }
        if let Some(r) = run {
            merge(&mut rpr, r, false);
        }
        self.theme.apply(&mut rpr);
        let mut result = paragraph.new_child("p");
        result.push(ppr);
        let mut run = paragraph.new_child("r");
        run.push(rpr);
        result.push(run);
        Ok(result)
    }
}
#[test]
fn clear_tab_matches_inherited_stop_in_equivalent_units() {
    let properties = |tabs| {
        super::xml::parse(
            format!(r#"<w:pPr xmlns:w="{W}"><w:tabs>{tabs}</w:tabs></w:pPr>"#).as_bytes(),
        )
        .unwrap()
    };
    let mut inherited = properties(r#"<w:tab w:val="left" w:pos="2.54cm"/>"#);
    let direct = properties(r#"<w:tab w:val="clear" w:pos="1440"/>"#);
    merge(&mut inherited, &direct, false);
    assert_eq!(inherited.child_ns("tabs", W).unwrap().elements().count(), 0);
}

fn merge(target: &mut Element, source: &Element, toggles: bool) {
    // A direct level can refine a list inherited from the paragraph style.
    // Keep an explicit numId=0 so it can cancel inherited numbering.
    if let Some(numbering) = child(source, "numPr") {
        let mut effective = target.child_ns("numPr", W).cloned()
            .unwrap_or_else(|| target.new_child("numPr"));
        for key in ["ilvl", "numId"] {
            if let Some(value) = child(numbering, key) {
                effective.remove_ns(key, W);
                effective.push(value.clone());
            }
        }
        target.remove_ns("numPr", W);
        target.push(effective);
    }
    if let Some(borders) = child(source, "pBdr") {
        let mut effective = target
            .child_ns("pBdr", W)
            .cloned()
            .unwrap_or_else(|| target.new_child("pBdr"));
        for edge in borders
            .elements()
            .filter(|edge| edge.namespace_uri() == Some(W))
        {
            effective.remove_ns(edge.local(), W);
            effective.push(edge.clone());
        }
        target.remove_ns("pBdr", W);
        target.push(effective);
    }
    if let Some(shading) = child(source, "shd") {
        target.remove_ns("shd", W);
        target.push(shading.clone());
    }
    if let Some(tabs) = child(source, "tabs") {
        let mut stops = BTreeMap::new();
        for tab in target
            .child("tabs")
            .into_iter()
            .flat_map(Element::elements)
            .chain(tabs.elements())
            .filter(|tab| tab.namespace_uri() == Some(W) && tab.local() == "tab")
        {
            let Some(position) = tab.attr("w:pos").and_then(super::docx::measure_twips) else {
                continue;
            };
            if tab.attr("w:val") == Some("clear") {
                stops.remove(&position);
            } else {
                stops.insert(position, tab);
            }
        }
        let mut effective = target.new_child("tabs");
        for tab in stops.into_values() {
            effective.push(tab.clone());
        }
        target.remove("tabs");
        target.push(effective);
    }
    for (name, attributes) in [
        ("jc", &["w:val"][..]),
        ("outlineLvl", &["w:val"]),
        ("bidi", &["w:val"]),
        ("pageBreakBefore", &["w:val"]),
        ("keepNext", &["w:val"]),
        ("keepLines", &["w:val"]),
        ("widowControl", &["w:val"]),
        ("suppressLineNumbers", &["w:val"]),
        ("contextualSpacing", &["w:val"]),
        ("snapToGrid", &["w:val"]),
        ("wordWrap", &["w:val"]),
        ("kinsoku", &["w:val"]),
        (
            "ind",
            &[
                "w:left",
                "w:right",
                "w:start",
                "w:end",
                "w:leftChars",
                "w:rightChars",
                "w:startChars",
                "w:endChars",
                "w:firstLine",
                "w:hanging",
                "w:firstLineChars",
                "w:hangingChars",
            ],
        ),
        (
            "spacing",
            &[
                "w:before",
                "w:after",
                "w:line",
                "w:lineRule",
                "w:beforeLines",
                "w:afterLines",
                "w:beforeAutospacing",
                "w:afterAutospacing",
                "w:val",
            ],
        ),
        (
            "rFonts",
            &[
                "w:ascii",
                "w:hAnsi",
                "w:eastAsia",
                "w:cs",
                "w:asciiTheme",
                "w:hAnsiTheme",
                "w:eastAsiaTheme",
                "w:cstheme",
                "w:hint",
            ],
        ),
        ("sz", &["w:val"]),
        (
            "u",
            &[
                "w:val",
                "w:color",
                "w:themeColor",
                "w:themeTint",
                "w:themeShade",
            ],
        ),
        ("dstrike", &["w:val"]),
        ("vanish", &["w:val"]),
        ("vertAlign", &["w:val"]),
        ("eastAsianLayout", &["w:vert", "w:combine"]),
        ("fitText", &["w:val"]),
        ("position", &["w:val"]),
        ("highlight", &["w:val"]),
        (
            "color",
            &["w:val", "w:themeColor", "w:themeTint", "w:themeShade"],
        ),
        ("b", &["w:val"]),
        ("i", &["w:val"]),
        ("strike", &["w:val"]),
    ] {
        let Some(value) = child(source, name) else {
            continue;
        };
        let resets_underline_color = name == "u"
            && (value.attr("w:color").is_some() || value.attr("w:themeColor").is_some());
        let mut property = if matches!(name, "color" | "bidi") || resets_underline_color {
            target.new_child(name)
        } else {
            target
                .child(name)
                .cloned()
                .unwrap_or_else(|| target.new_child(name))
        };
        if name == "spacing" {
            for (points, lines) in [("w:before", "w:beforeLines"), ("w:after", "w:afterLines")] {
                if value.attr(points).is_some() && value.attr(lines).is_none() {
                    property.remove_attribute(lines);
                }
            }
        }
        if name == "ind" {
            for (physical, logical) in [
                ("w:leftChars", "w:startChars"),
                ("w:rightChars", "w:endChars"),
                ("w:firstLineChars", "w:hangingChars"),
            ] {
                if value.attr(physical).is_some() && value.attr(logical).is_none() {
                    property.remove_attribute(logical);
                }
            }
            if value.attr("w:hangingChars").is_some() && value.attr("w:firstLineChars").is_none() {
                property.remove_attribute("w:firstLineChars");
            }
            if value.attr("w:firstLine").is_some() && value.attr("w:hanging").is_none() {
                property.remove_attribute("w:hanging");
            }
            if value.attr("w:hanging").is_some() && value.attr("w:firstLine").is_none() {
                property.remove_attribute("w:firstLine");
            }
            for (physical, logical) in [("w:left", "w:start"), ("w:right", "w:end")] {
                if value.attr(physical).is_some() && value.attr(logical).is_none() {
                    property.remove_attribute(logical);
                }
            }
        }
        if name == "rFonts" {
            for (font, theme) in RUN_FONT_SLOTS {
                if value.attr(font).is_some() && value.attr(theme).is_none() {
                    property.remove_attribute(theme);
                }
            }
        }
        if matches!(name, "b" | "i" | "strike" | "dstrike" | "vanish") {
            if toggles && !on(value) {
                continue;
            }
            let enabled = if toggles {
                !target.child(name).is_some_and(on)
            } else {
                on(value)
            };
            property.set("w:val", if enabled { "1" } else { "0" });
        } else if matches!(
            name,
            "pageBreakBefore"
                | "keepNext"
                | "keepLines"
                | "widowControl"
                | "suppressLineNumbers"
                | "contextualSpacing"
                | "snapToGrid"
                | "wordWrap"
                | "kinsoku"
        ) {
            property.set("w:val", if on(value) { "1" } else { "0" });
        } else {
            for attribute in attributes {
                if let Some(value) = value.attr(attribute) {
                    property.set(attribute, value);
                }
            }
            if name == "u" && value.attr("w:val").is_none() {
                property.set("w:val", "single");
            }
        }
        target.remove(name);
        target.push(property);
    }
}
