use super::*;

#[test]
fn header_ruby_replacement_and_removal_preserve_bookmark_link() {
    let xml = format!(
        r#"<w:p xmlns:w="{W}"><w:r><w:rPr><w:b/></w:rPr><w:ruby><w:rt><w:r><w:t>とうきょう</w:t></w:r></w:rt><w:rubyBase><w:hyperlink w:anchor="city"><w:r><w:rPr><w:i/></w:rPr><w:t>東京</w:t></w:r></w:hyperlink></w:rubyBase></w:ruby></w:r></w:p>"#
    );
    let mut paragraph = crate::formats::xml::parse(xml.as_bytes()).unwrap();
    let mut atoms = read(&paragraph).unwrap();
    assert_eq!(
        edit_ruby(&mut atoms, 0.."東京".len(), "きょうとし", Some("京都市")).unwrap(),
        Some(true)
    );
    write(&mut paragraph, atoms);
    let mut paragraph = crate::formats::xml::parse(&paragraph.bytes()).unwrap();
    let ruby = child(child(&paragraph, "r").unwrap(), "ruby").unwrap();
    let link = child(child(ruby, "rubyBase").unwrap(), "hyperlink").unwrap();
    assert_eq!(link.attr("w:anchor"), Some("city"));
    assert_eq!(docx::paragraph_text(link), "京都市");
    let mut atoms = read(&paragraph).unwrap();
    remove_ruby(&mut atoms, 0.."京都市".len(), &Styles::default()).unwrap();
    write(&mut paragraph, atoms);
    let paragraph = crate::formats::xml::parse(&paragraph.bytes()).unwrap();
    let link = child(&paragraph, "hyperlink").unwrap();
    assert_eq!(link.attr("w:anchor"), Some("city"));
    assert_eq!(docx::paragraph_text(link), "京都市");
    let style = docx::style(link, "京都市");
    assert!(style.bold && style.italic);
}

#[test]
fn header_ruby_length_change_keeps_reading_run_properties() {
    let xml = format!(
        r#"<w:p xmlns:w="{W}"><w:r><w:ruby><w:rt><w:r><w:rPr><w:b/></w:rPr><w:t>とう</w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>きょう</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>東京</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p>"#
    );
    let mut paragraph = crate::formats::xml::parse(xml.as_bytes()).unwrap();
    let mut atoms = read(&paragraph).unwrap();
    assert_eq!(
        edit_ruby(
            &mut atoms,
            0.."東京".len(),
            "ひがしきょうと",
            Some("東京都")
        )
        .unwrap(),
        Some(true)
    );
    write(&mut paragraph, atoms);
    let paragraph = crate::formats::xml::parse(&paragraph.bytes()).unwrap();
    assert_eq!(text(&read(&paragraph).unwrap()), "東京都");
    let ruby = child(child(&paragraph, "r").unwrap(), "ruby").unwrap();
    let mut runs = child(ruby, "rt").unwrap().elements();
    for (expected, property) in [("ひがし", "b"), ("きょうと", "i")] {
        let run = runs.next().unwrap();
        assert_eq!(docx::paragraph_text(run), expected);
        assert!(child(child(run, "rPr").unwrap(), property).is_some());
    }
    assert!(runs.next().is_none());
}
fn ruby_boundaries(atoms: &[Atom], range: &Range<usize>) -> Result<()> {
    if !super::super::word_selection::ruby_range_is_whole(&text(atoms), range) {
        return Err("文字の途中にルビは付けられません".into());
    }
    Ok(())
}

#[test]
fn ruby_edit_respects_graphemes_spanning_separate_runs() {
    let xml = format!(
        r#"<w:p xmlns:w="{W}"><w:r><w:ruby><w:rt><w:r><w:t>か</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>か</w:t></w:r></w:rubyBase></w:ruby></w:r><w:r><w:t>&#x3099;</w:t></w:r></w:p>"#
    );
    let mut atoms = read(&super::super::xml::parse(xml.as_bytes()).unwrap()).unwrap();
    assert_eq!(text(&atoms), "か\u{3099}");
    let range = 0.."か".len();
    assert!(ruby_source(&atoms, &range).is_err());
    assert!(ruby_at(&atoms, range.clone()).is_none());
    assert!(edit_ruby(&mut atoms, range.clone(), "が", None).is_err());
    assert!(remove_ruby(&mut atoms, range, &Styles::default()).is_err());
    assert_eq!(text(&atoms), "か\u{3099}");
}

#[test]
fn ruby_source_accepts_a_link_but_rejects_crossing_links_and_fields() {
    let xml = format!(
        r#"<w:p xmlns:w="{W}"><w:r><w:t>前</w:t></w:r><w:hyperlink w:anchor="bookmark"><w:r><w:t>東京</w:t></w:r></w:hyperlink><w:fldSimple w:instr="PAGE"><w:r><w:t>1</w:t></w:r></w:fldSimple><w:r><w:t>後</w:t></w:r></w:p>"#
    );
    let atoms = read(&super::super::xml::parse(xml.as_bytes()).unwrap()).unwrap();
    let link = "前".len().."前東京".len();
    assert_eq!(ruby_source(&atoms, &link).unwrap().1, "東京");
    assert!(insert_ruby(&atoms, link.clone(), "とうきょう", 22, "center", |_| Ok(())).is_ok());
    for range in [0..link.end, link.end..text(&atoms).len()] {
        assert!(ruby_source(&atoms, &range).is_err());
        assert!(insert_ruby(&atoms, range, "よみ", 22, "center", |_| Ok(())).is_err());
    }
}

#[derive(Clone)]
pub(super) struct Atom {
    pub text: String,
    pub nodes: Vec<Node>,
    editable: bool,
    pub(super) prototype: Element,
    wrappers: Vec<Element>,
    mark: i8,
}

fn is_xml_whitespace(node: &Node) -> bool {
    // The atom may have a run or hyperlink wrapper around the raw XML
    // indentation. A w:t element remains visible text.
    match node {
        Node::Text(value) => value
            .bytes()
            .all(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n')),
        Node::Element(wrapper) if is(wrapper, "r") || is(wrapper, "hyperlink") => {
            let mut content = wrapper.children.iter().filter(
                |node| !matches!(node, Node::Element(element) if is(wrapper, "r") && is(element, "rPr")),
            );
            content.next().is_some_and(is_xml_whitespace) && content.next().is_none()
        }
        _ => false,
    }
}

pub(super) fn ruby_at(
    atoms: &[Atom],
    selection: Range<usize>,
) -> Option<super::super::word_runs::RubyTarget> {
    let mut start = 0;
    let mut preceding = None;
    for atom in atoms {
        let end = start + atom.text.len();
        let range = start..end;
        let matches = if selection.is_empty() {
            range.contains(&selection.start)
        } else {
            selection == range
        };
        if !atom.editable
            && (matches || (selection.is_empty() && range.end == selection.start))
            && let Some(ruby) = child(&atom.prototype, "ruby")
            && let Some(reading) = child(ruby, "rt")
            && ruby_boundaries(atoms, &range).is_ok()
        {
            let properties = child(ruby, "rubyPr");
            let ruby = super::super::word_runs::RubyTarget {
                range,
                reading: docx::paragraph_text(reading),
                alignment: super::RubyAlignment::read(properties),
                size: properties
                    .and_then(|p| child(p, "hps"))
                    .and_then(|p| p.attr("w:val"))
                    .and_then(|value| value.trim().parse().ok()),
            };
            if matches {
                return Some(ruby);
            }
            preceding = Some(ruby);
        }
        start = end;
    }
    preceding
}

pub(super) fn edit_ruby(
    atoms: &mut [Atom],
    selection: Range<usize>,
    reading: &str,
    base: Option<&str>,
) -> Result<Option<bool>> {
    ruby_boundaries(atoms, &selection)?;
    if let Some(base) = base {
        super::super::word_selection::validate_ruby_replacement(
            text(atoms),
            selection.clone(),
            base,
        )?;
    }
    update_existing_ruby(atoms, selection, |ruby| {
        super::super::word_selection::update_ruby_text(ruby, reading, base)
    })
}

pub(super) fn update_existing_ruby(
    atoms: &mut [Atom],
    selection: Range<usize>,
    update: impl FnOnce(&mut Element) -> Result<bool>,
) -> Result<Option<bool>> {
    ruby_boundaries(atoms, &selection)?;
    fn find(e: &mut Element) -> Option<&mut Element> {
        if is(e, "ruby") {
            return Some(e);
        }
        if !is(e, "hyperlink") && !is(e, "r") {
            return None;
        }
        e.elements_mut().find_map(find)
    }
    let mut offset = 0;
    for atom in atoms {
        let start = offset;
        offset += atom.text.len();
        if selection != (start..offset) || selection.is_empty() || atom.editable {
            continue;
        }
        let Some(ruby) = atom.nodes.iter_mut().find_map(|node| match node {
            Node::Element(e) => find(e),
            _ => None,
        }) else {
            break;
        };
        return update(ruby).map(Some);
    }
    Ok(None)
}

pub(super) fn ruby_source<'a>(
    atoms: &'a [Atom],
    range: &Range<usize>,
) -> Result<(&'a Atom, String)> {
    ruby_boundaries(atoms, range)?;
    let value = text(atoms);
    let base = value.get(range.clone()).ok_or("選択範囲が不正です")?;
    if !super::super::word_selection::valid_ruby_text(base) {
        return Err("ルビを付ける文字を選択してください".into());
    }
    let mut first: Option<&Atom> = None;
    let mut offset = 0;
    for atom in atoms {
        let end = offset + atom.text.len();
        if end == offset {
            if range.start < offset
                && offset < range.end
                && !matches!(atom.nodes.as_slice(), [node] if is_xml_whitespace(node))
            {
                return Err("文書要素をまたいでルビは付けられません".into());
            }
            continue;
        }
        if offset < range.end && end > range.start {
            let source = *first.get_or_insert(atom);
            if !atom.editable {
                return Err("既存のルビやフィールドをまたいでルビは付けられません".into());
            }
            if atom
                .wrappers
                .iter()
                .map(Element::bytes)
                .ne(source.wrappers.iter().map(Element::bytes))
            {
                return Err("ルビは同じリンク内またはリンク外の文字を選択してください".into());
            }
        }
        offset = end;
    }
    first
        .map(|atom| (atom, base.to_owned()))
        .ok_or_else(|| "ルビを付ける文字を選択してください".into())
}

pub(super) fn insert_ruby(
    atoms: &[Atom],
    range: Range<usize>,
    reading: &str,
    base_size: u16,
    alignment: &'static str,
    mut prepare_base_run: impl FnMut(&mut Element) -> Result<()>,
) -> Result<Vec<Atom>> {
    use super::super::word_selection::{RubyReading, new_ruby};
    let (source, base) = ruby_source(atoms, &range)?;
    let mut runs = Vec::new();
    let mut offset = 0;
    for atom in atoms {
        let end = offset + atom.text.len();
        if end > offset && offset < range.end && end > range.start {
            let mut part = atom.clone();
            part.wrappers.clear();
            let start = offset.max(range.start) - offset;
            let stop = end.min(range.end) - offset;
            for mut node in fragment(&part, &atom.text[start..stop]).nodes {
                if let Node::Element(run) = &mut node {
                    prepare_base_run(run)?;
                }
                runs.push(node);
            }
        }
        offset = end;
    }
    let mut run = source.prototype.clone();
    // Each base fragment already has its own run properties. Copying the
    // first fragment's properties to the wrapper would affect later runs.
    run.children.clear();
    run.push(new_ruby(
        &run,
        RubyReading {
            text: reading,
            size: None,
            raise_half_points: 0,
            font: None,
            alignment,
            base_sizes: &[],
            format_only: false,
        },
        base_size,
        runs,
    ));
    replace(
        atoms,
        range,
        vec![Atom {
            text: base,
            nodes: wrap(vec![Node::Element(run.clone())], &source.wrappers),
            editable: false,
            prototype: run,
            wrappers: source.wrappers.clone(),
            mark: 0,
        }],
    )
}

pub(super) fn remove_ruby(
    atoms: &mut Vec<Atom>,
    selection: Range<usize>,
    styles: &Styles,
) -> Result<()> {
    ruby_boundaries(atoms, &selection)?;
    let mut offset = 0;
    for (index, atom) in atoms.iter().enumerate() {
        let start = offset;
        offset += atom.text.len();
        if atom.editable || selection.is_empty() || selection != (start..offset) {
            continue;
        }
        if !atom.prototype.elements().any(|element| is(element, "ruby")) {
            break;
        }
        let Some(nodes) = super::super::word_selection::unwrap_ruby(
            &atom.prototype,
            &selection,
            start,
            Some(styles),
        )?
        else {
            break;
        };
        let mut base = Vec::new();
        for node in nodes {
            if let Node::Element(run) = node {
                flatten(&run, &atom.wrappers, &mut base);
            }
        }
        if text(&base) != atom.text {
            return Err("このルビの親文字の構造は解除できません".into());
        }
        atoms.splice(index..=index, base);
        return Ok(());
    }
    Err("既存のルビの親文字全体を選択してください".into())
}
fn wrap(mut nodes: Vec<Node>, wrappers: &[Element]) -> Vec<Node> {
    for wrapper in wrappers.iter().rev() {
        let mut e = wrapper.clone();
        e.children = nodes;
        nodes = vec![Node::Element(e)];
    }
    nodes
}
fn label(instruction: &str) -> String {
    match instruction
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_uppercase()
        .as_str()
    {
        "PAGE" => "〈ページ番号〉",
        "NUMPAGES" => "〈総ページ数〉",
        "SECTIONPAGES" => "〈セクション内のページ数〉",
        _ => "〈フィールド〉",
    }
    .into()
}
fn instructions(e: &Element, out: &mut String) {
    if is(e, "instrText") {
        out.push_str(&e.text());
        return;
    }
    for c in e.elements() {
        instructions(c, out);
    }
}
fn flatten(e: &Element, wrappers: &[Element], out: &mut Vec<Atom>) {
    if is(e, "hyperlink") {
        let mut wrappers = wrappers.to_vec();
        wrappers.push(e.clone());
        for node in &e.children {
            if let Node::Element(c) = node {
                flatten(c, &wrappers, out);
            } else {
                out.push(Atom {
                    text: String::new(),
                    nodes: wrap(vec![node.clone()], &wrappers),
                    editable: false,
                    prototype: e.new_child("r"),
                    wrappers: wrappers.clone(),
                    mark: 0,
                });
            }
        }
        return;
    }
    if is(e, "r") {
        let mut any = false;
        for node in &e.children {
            if matches!(node,Node::Element(c) if is(c,"rPr")) {
                continue;
            }
            any = true;
            let mut run = e.clone();
            run.children
                .retain(|n| matches!(n,Node::Element(c) if is(c,"rPr")));
            run.children.push(node.clone());
            let (text, editable, mark) = match node {
                Node::Element(c) if is(c, "t") => (c.text(), true, 0),
                Node::Element(c) if is(c, "ruby") => (docx::paragraph_text(c), false, 0),
                Node::Element(c) if is(c, "tab") => ("\t".into(), true, 0),
                Node::Element(c) if is(c, "br") || is(c, "cr") => ("\n".into(), true, 0),
                Node::Element(c) if is(c, "fldChar") => (
                    String::new(),
                    false,
                    match c.attr("w:fldCharType") {
                        Some("begin") => 1,
                        Some("end") => -1,
                        Some("separate") => 2,
                        _ => 0,
                    },
                ),
                Node::Element(c)
                    if c.namespace_uri() == Some(W)
                        && matches!(c.local(), "drawing" | "pict" | "object") =>
                {
                    ("〈画像・図形〉".into(), false, 0)
                }
                _ => (String::new(), false, 0),
            };
            out.push(Atom {
                text,
                nodes: wrap(vec![Node::Element(run.clone())], wrappers),
                editable,
                prototype: run,
                wrappers: wrappers.to_vec(),
                mark,
            });
        }
        if any {
            return;
        }
    }
    let text = if is(e, "fldSimple") {
        label(e.attr("w:instr").unwrap_or(""))
    } else if is(e, "sdt") {
        "〈コンテンツ〉".into()
    } else if is(e, "ins") || is(e, "moveTo") {
        "〈変更履歴〉".into()
    } else {
        String::new()
    };
    out.push(Atom {
        text,
        nodes: wrap(vec![Node::Element(e.clone())], wrappers),
        editable: false,
        prototype: if is(e, "r") {
            e.clone()
        } else {
            super::super::docx_styles::first_run(e)
                .cloned()
                .unwrap_or_else(|| e.new_child("r"))
        },
        wrappers: wrappers.to_vec(),
        mark: 0,
    });
}
pub(super) fn read(p: &Element) -> Result<Vec<Atom>> {
    let mut flat = Vec::new();
    for node in &p.children {
        match node {
            Node::Element(c) if !is(c, "pPr") => flatten(c, &[], &mut flat),
            Node::Element(_) => {}
            _ => flat.push(Atom {
                text: String::new(),
                nodes: vec![node.clone()],
                editable: false,
                prototype: p.new_child("r"),
                wrappers: vec![],
                mark: 0,
            }),
        }
    }
    let mut output = Vec::new();
    let mut group: Vec<Atom> = Vec::new();
    let mut depth = 0_usize;
    for atom in flat {
        if atom.mark == 1 {
            depth += 1;
            if depth > 64 {
                return Err("Word フィールドの入れ子が深すぎます".into());
            }
        } else if atom.mark == -1 {
            depth = depth
                .checked_sub(1)
                .ok_or("Word フィールドの終端が不正です")?;
        } else if atom.mark == 2 && depth == 0 {
            return Err("Word フィールドの区切りが不正です".into());
        }
        if depth > 0 || atom.mark == -1 {
            group.push(atom);
            if depth == 0 {
                let mut instruction = String::new();
                for node in group.iter().flat_map(|a| &a.nodes) {
                    if let Node::Element(e) = node {
                        instructions(e, &mut instruction);
                    }
                }
                let prototype = group
                    .iter()
                    .find(|a| a.editable && !a.text.is_empty())
                    .unwrap_or(&group[0])
                    .prototype
                    .clone();
                let wrappers = group[0].wrappers.clone();
                output.push(Atom {
                    text: label(&instruction),
                    nodes: group.drain(..).flat_map(|a| a.nodes).collect(),
                    editable: false,
                    prototype,
                    wrappers,
                    mark: 0,
                });
            }
        } else {
            output.push(atom);
        }
    }
    if depth != 0 {
        return Err("Word フィールドが閉じていません".into());
    }
    Ok(output)
}
pub(super) fn text(atoms: &[Atom]) -> String {
    atoms.iter().map(|a| a.text.as_str()).collect()
}
fn fragment(source: &Atom, text: &str) -> Atom {
    let mut run = source.prototype.clone();
    run.children
        .retain(|n| matches!(n,Node::Element(c) if is(c,"rPr")));
    let mut nodes = super::super::docx::text_nodes(&run, text, &[]);
    if let Some(template) = child(&source.prototype, "t") {
        for node in &mut nodes {
            if let Node::Element(e) = node
                && is(e, "t")
            {
                let mut retained = template.clone();
                retained.children = e.children.clone();
                retained.set("xml:space", "preserve");
                *e = retained;
            }
        }
    }
    run.children.extend(nodes);
    Atom {
        text: text.into(),
        nodes: wrap(vec![Node::Element(run)], &source.wrappers),
        editable: true,
        prototype: source.prototype.clone(),
        wrappers: source.wrappers.clone(),
        mark: 0,
    }
}
pub(super) fn format_selection(
    atoms: Vec<Atom>,
    range: Range<usize>,
    format: &Format,
) -> Result<Vec<Atom>> {
    let value = text(&atoms);
    if range.start > range.end
        || range.end > value.len()
        || !value.is_char_boundary(range.start)
        || !value.is_char_boundary(range.end)
    {
        return Err("ヘッダー/フッターの選択範囲が不正です".into());
    }
    let mut output = Vec::new();
    let mut offset = 0;
    for atom in atoms {
        let end = offset + atom.text.len();
        let start = range.start.max(offset);
        let stop = range.end.min(end);
        if start >= stop {
            output.push(atom);
        } else {
            let whole = start == offset && stop == end;
            if !whole && !atom.editable {
                return Err("フィールドやオブジェクトは全体を選択して編集してください".into());
            }
            if start > offset {
                output.push(fragment(&atom, &atom.text[..start - offset]));
            }
            let suffix = (stop < end).then(|| fragment(&atom, &atom.text[stop - offset..]));
            let mut selected = if whole {
                atom
            } else {
                fragment(&atom, &atom.text[start - offset..stop - offset])
            };
            for node in &mut selected.nodes {
                if let Node::Element(element) = node {
                    format_runs(element, format)?;
                }
            }
            format_runs(&mut selected.prototype, format)?;
            output.push(selected);
            output.extend(suffix);
        }
        offset = end;
    }
    Ok(output)
}

pub(super) fn replace(
    atoms: &[Atom],
    range: std::ops::Range<usize>,
    replacement: Vec<Atom>,
) -> Result<Vec<Atom>> {
    let value = text(atoms);
    if range.start > range.end
        || range.end > value.len()
        || !value.is_char_boundary(range.start)
        || !value.is_char_boundary(range.end)
    {
        return Err("ヘッダー/フッターの選択範囲が不正です".into());
    }
    let mut offset = 0;
    for atom in atoms {
        let end = offset + atom.text.len();
        if !atom.editable
            && ((offset < range.start && range.start < end)
                || (offset < range.end && range.end < end))
        {
            return Err("フィールドやオブジェクトは全体を選択して編集してください".into());
        }
        offset = end;
    }
    let mut output = Vec::new();
    let mut insertion = Some(replacement);
    let mut offset = 0;
    for atom in atoms {
        let end = offset + atom.text.len();
        if offset >= range.start
            && let Some(nodes) = insertion.take()
        {
            output.extend(nodes);
        }
        if atom.text.is_empty() || end <= range.start || offset >= range.end {
            output.push(atom.clone());
        } else {
            if offset < range.start {
                output.push(fragment(atom, &atom.text[..range.start - offset]));
            }
            if let Some(nodes) = insertion.take() {
                output.extend(nodes);
            }
            if end > range.end {
                output.push(fragment(atom, &atom.text[range.end - offset..]));
            }
        }
        offset = end;
    }
    if let Some(nodes) = insertion {
        output.extend(nodes);
    }
    Ok(output)
}
pub(super) fn diff(before: &str, after: &str) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
    let prefix = before
        .chars()
        .zip(after.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let suffix = before[prefix..]
        .chars()
        .rev()
        .zip(after[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    (prefix..before.len() - suffix, prefix..after.len() - suffix)
}
pub(super) fn prototype(atoms: &[Atom], offset: usize, p: &Element) -> Atom {
    let mut end = 0;
    let mut found = None;
    for atom in atoms {
        if !atom.text.is_empty() {
            found = Some(atom);
            end += atom.text.len();
            if end >= offset {
                break;
            }
        }
    }
    found
        .or_else(|| atoms.iter().find(|a| a.editable))
        .cloned()
        .unwrap_or(Atom {
            text: String::new(),
            nodes: vec![],
            editable: true,
            prototype: p.new_child("r"),
            wrappers: vec![],
            mark: 0,
        })
}
pub(super) fn literal(source: &Atom, text: &str) -> Atom {
    fragment(source, text)
}
pub(super) fn field(source: &Atom, field: Field) -> Vec<Atom> {
    if field == Field::PageAndTotal {
        let mut out = self::field(source, Field::Page);
        out.push(fragment(source, " / "));
        out.extend(self::field(source, Field::Total));
        return out;
    }
    let instruction = match field {
        Field::Page => "PAGE",
        Field::Total => "NUMPAGES",
        Field::SectionTotal => "SECTIONPAGES",
        Field::PageAndTotal => unreachable!(),
    };
    let mut e = source
        .prototype
        .new_child("fldSimple")
        .with("w:instr", &format!(" {instruction} "))
        .with("w:dirty", "true");
    let result = fragment(source, "1");
    let mut run = source.prototype.clone();
    run.children
        .retain(|n| matches!(n,Node::Element(c) if is(c,"rPr")));
    run.children
        .extend(super::super::docx::text_nodes(&run, "1", &[]));
    e.push(run);
    vec![Atom {
        text: label(instruction),
        nodes: wrap(vec![Node::Element(e)], &source.wrappers),
        editable: false,
        prototype: result.prototype,
        wrappers: source.wrappers.clone(),
        mark: 0,
    }]
}
pub(super) fn changes(
    atoms: &[Atom],
    before: &str,
    after: &str,
) -> Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> {
    if let Some(changes) = super::diff::changes(before, after) {
        return changes;
    }
    let (old, new) = diff(before, after);
    let (mut a, mut b) = (old.start, new.start);
    let mut changes = Vec::new();
    let mut offset = 0;
    let gap = |aa: std::ops::Range<usize>, bb: std::ops::Range<usize>, out: &mut Vec<_>| {
        let (x, y) = diff(&before[aa.clone()], &after[bb.clone()]);
        if !x.is_empty() || !y.is_empty() {
            out.push((
                aa.start + x.start..aa.start + x.end,
                bb.start + y.start..bb.start + y.end,
            ));
        }
    };
    for atom in atoms {
        let end = offset + atom.text.len();
        if !atom.editable
            && !atom.text.is_empty()
            && offset >= a
            && end <= old.end
            && let Some(found) = after[b..new.end].find(&atom.text)
        {
            let found = b + found;
            gap(a..offset, b..found, &mut changes);
            a = end;
            b = found + atom.text.len();
        }
        offset = end;
    }
    gap(a..old.end, b..new.end, &mut changes);
    changes
}
fn text_key(atom: &Atom) -> Option<Vec<u8>> {
    if !atom.editable || atom.nodes.len() != 1 {
        return None;
    }
    let Node::Element(mut e) = atom.nodes[0].clone() else {
        return None;
    };
    for _ in &atom.wrappers {
        if e.children.len() != 1 {
            return None;
        }
        let Node::Element(child) = e.children.remove(0) else {
            return None;
        };
        e = child;
    }
    if !is(&e, "r")
        || e.elements().any(|c| !is(c, "rPr") && !is(c, "t"))
        || e.elements().filter(|c| is(c, "t")).count() != 1
    {
        return None;
    }
    child_mut(&mut e, "t")?.children.clear();
    let mut key = e.bytes();
    for wrapper in &atom.wrappers {
        let mut wrapper = wrapper.clone();
        wrapper.children.clear();
        key.extend(wrapper.bytes());
    }
    Some(key)
}
pub(super) fn write(p: &mut Element, atoms: Vec<Atom>) {
    let mut merged: Vec<Atom> = Vec::new();
    let mut previous = None;
    for atom in atoms {
        let key = text_key(&atom);
        if key.is_some() && key == previous {
            let last = merged.last_mut().unwrap();
            let mut text = last.text.clone();
            text.push_str(&atom.text);
            *last = fragment(last, &text);
        } else {
            merged.push(atom);
        }
        previous = key;
    }
    p.children
        .retain(|n| matches!(n,Node::Element(e) if is(e,"pPr")));
    p.children.extend(merged.into_iter().flat_map(|a| a.nodes));
}
