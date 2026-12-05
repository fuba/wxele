use super::colors::WorkbookColors;
use super::*;

const X14: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";
const XM: &str = "http://schemas.microsoft.com/office/excel/2006/main";
const CONDITIONAL_EXTENSION: &str = "{78C0D931-6437-407D-A8EE-F0AAD7539E65}";
const DATA_BAR_ID: &str = "{B025F937-C7B1-47D3-B67F-A62EFF666E3E}";

pub(crate) const ICON_SETS: [(&str, IconFamily, usize); 17] = [
    ("3Arrows", IconFamily::Arrows { gray: false }, 3),
    ("3ArrowsGray", IconFamily::Arrows { gray: true }, 3),
    ("4Arrows", IconFamily::Arrows { gray: false }, 4),
    ("4ArrowsGray", IconFamily::Arrows { gray: true }, 4),
    ("5Arrows", IconFamily::Arrows { gray: false }, 5),
    ("5ArrowsGray", IconFamily::Arrows { gray: true }, 5),
    ("3Flags", IconFamily::Flags, 3),
    ("3TrafficLights1", IconFamily::Lights { rim: false }, 3),
    ("3TrafficLights2", IconFamily::Lights { rim: true }, 3),
    ("4TrafficLights", IconFamily::Lights { rim: false }, 4),
    ("3Signs", IconFamily::Signs, 3),
    ("3Symbols", IconFamily::Symbols { circled: true }, 3),
    ("3Symbols2", IconFamily::Symbols { circled: false }, 3),
    ("4RedToBlack", IconFamily::RedToBlack, 4),
    ("4Rating", IconFamily::Rating, 4),
    ("5Rating", IconFamily::Rating, 5),
    ("5Quarters", IconFamily::Quarters, 5),
];

pub(crate) struct IconSet {
    pub name: &'static str,
    pub family: IconFamily,
    pub reverse: bool,
    pub show_value: bool,
    pub cuts: Vec<(ConditionalThreshold, bool)>,
    pub custom: Option<Vec<ConditionalIcon>>,
}

impl IconSet {
    pub fn new(name: &str) -> Option<Self> {
        lookup_icon_type(name, false).map(Self::with_type)
    }

    fn with_type((name, family, levels): (&'static str, IconFamily, usize)) -> Self {
        Self {
            name,
            family,
            reverse: false,
            show_value: true,
            custom: None,
            cuts: (1..levels)
                .map(|i| {
                    (
                        ConditionalThreshold {
                            kind: "percent".into(),
                            value: (100 * i / levels).to_string(),
                        },
                        true,
                    )
                })
                .collect(),
        }
    }
}

fn lookup_icon_type(name: &str, extended: bool) -> Option<(&'static str, IconFamily, usize)> {
    ICON_SETS
        .iter()
        .copied()
        .find(|(key, _, _)| *key == name)
        .or(match (extended, name) {
            (true, "3Stars") => Some(("3Stars", IconFamily::Stars, 3)),
            (true, "3Triangles") => Some(("3Triangles", IconFamily::Triangles, 3)),
            (true, "5Boxes") => Some(("5Boxes", IconFamily::Boxes, 5)),
            (true, "NoIcons") => Some(("NoIcons", IconFamily::None, 1)),
            _ => None,
        })
}

pub(crate) fn read_icons(rule: &ConditionalRule) -> Result<IconSet> {
    let source = rule
        .source_rule
        .as_deref()
        .ok_or("アイコンセットの定義がありません")?;
    let xml = xml::parse(source.as_bytes())?;
    let set = xml
        .child("iconSet")
        .ok_or("アイコンセットの定義がありません")?;
    let extended = xml.namespace_uri() == Some(X14);
    let custom = extended && matches!(set.attr("custom"), Some("1" | "true"));
    let name = set.attr("iconSet").unwrap_or("3TrafficLights1");
    let icon_type = lookup_icon_type(name, extended)
        .ok_or_else(|| format!("アイコンセット {name} の表示は未対応です"))?;
    let mut config = IconSet::with_type(icon_type);
    let levels = config.cuts.len() + 1;
    let values = set
        .elements()
        .filter(|v| v.local() == "cfvo" && v.namespace_uri() == set.namespace_uri())
        .collect::<Vec<_>>();
    if extended && !(3..=5).contains(&values.len()) {
        return Err("拡張アイコンセットのしきい値は3〜5個必要です".into());
    }
    if !custom && values.len() != levels {
        return Err(format!("このアイコンセットのしきい値は{levels}個必要です"));
    }
    let count = values.len();
    let cuts = values
        .into_iter()
        .skip(1)
        .map(|e| {
            (
                ConditionalThreshold {
                    kind: e.attr("type").unwrap_or_default().into(),
                    value: if extended {
                        e.child_ns("f", XM).map(Element::text).unwrap_or_default()
                    } else {
                        e.attr("val").unwrap_or_default().into()
                    },
                },
                !matches!(e.attr("gte"), Some("0" | "false")),
            )
        })
        .collect();
    config.reverse = matches!(set.attr("reverse"), Some("1" | "true"));
    config.show_value = !matches!(set.attr("showValue"), Some("0" | "false"));
    config.cuts = cuts;
    if custom {
        config.reverse = false;
        let icons = set
            .elements()
            .filter(|e| e.local() == "cfIcon" && e.namespace_uri() == Some(X14))
            .map(|e| {
                let (_, family, levels) = e
                    .attr("iconSet")
                    .and_then(|name| lookup_icon_type(name, true))
                    .ok_or("カスタムアイコンの種類が不正です")?;
                let level = e
                    .attr("iconId")
                    .and_then(|id| id.parse::<u8>().ok())
                    .filter(|&id| usize::from(id) < levels)
                    .ok_or("カスタムアイコンの番号が不正です")?;
                Ok(ConditionalIcon {
                    level,
                    levels: levels as u8,
                    family,
                    show_value: config.show_value,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        if icons.len() != count {
            return Err("カスタムアイコンとしきい値の個数が一致しません".into());
        }
        config.custom = Some(icons);
    }
    Ok(config)
}

fn is_conditional_extension(element: &Element) -> bool {
    element.local() == "ext"
        && element
            .attr("uri")
            .is_some_and(|uri| uri.eq_ignore_ascii_case(CONDITIONAL_EXTENSION))
}

pub(super) fn extended_source(root: &Element) -> Option<String> {
    let ext = root
        .child("extLst")?
        .elements()
        .find(|element| is_conditional_extension(element))?;
    ext.child_ns("conditionalFormattings", X14)?;
    String::from_utf8(ext.bytes()).ok()
}

pub(crate) fn extended_icons(source: &str) -> Result<Vec<ConditionalRule>> {
    let xml = xml::parse(source.as_bytes())?;
    let Some(groups) = xml.child_ns("conditionalFormattings", X14) else {
        return Ok(vec![]);
    };
    let mut result = Vec::new();
    for group in groups
        .elements()
        .filter(|e| e.local() == "conditionalFormatting" && e.namespace_uri() == Some(X14))
    {
        let range = group
            .child_ns("sqref", XM)
            .map(Element::text)
            .unwrap_or_default();
        for rule in group.elements().filter(|e| {
            e.local() == "cfRule"
                && e.namespace_uri() == Some(X14)
                && e.attr("type") == Some("iconSet")
        }) {
            let Some(priority) = positive_priority(rule) else {
                continue;
            };
            result.push(ConditionalRule {
                kind: "iconSet".into(),
                range: range.clone(),
                priority,
                stop_if_true: matches!(rule.attr("stopIfTrue"), Some("1" | "true")),
                source_rule: Some(String::from_utf8(rule.bytes()).map_err(|e| e.to_string())?),
                ..Default::default()
            });
        }
    }
    Ok(result)
}

fn positive_priority(rule: &Element) -> Option<u32> {
    rule.attr("priority")?
        .parse::<i32>()
        .ok()
        .filter(|&n| n > 0)
        .map(|n| n as u32)
}

pub(crate) fn max_extended_priority(source: &str) -> u32 {
    let Ok(ext) = xml::parse(source.as_bytes()) else {
        return 0;
    };
    ext.child_ns("conditionalFormattings", X14)
        .into_iter()
        .flat_map(Element::elements)
        .flat_map(Element::elements)
        .filter(|e| e.local() == "cfRule" && e.namespace_uri() == Some(X14))
        .filter_map(positive_priority)
        .max()
        .unwrap_or(0)
}

pub(super) fn restore_extended(root: &mut Element, sheet: &Sheet) -> Result<()> {
    let Some(source) = &sheet.extended_conditional_xml else {
        return Ok(());
    };
    if source.is_empty() {
        if let Some(list) = root.child_mut("extLst") {
            list.children
                .retain(|node| !matches!(node, Node::Element(e) if is_conditional_extension(e)));
            if list.elements().next().is_none() {
                root.remove("extLst");
            }
        }
        return Ok(());
    }
    if root.child("extLst").is_none() {
        root.push(root.new_child("extLst"));
    }
    let list = root.child_mut("extLst").unwrap();
    let existing = list
        .children
        .iter()
        .position(|node| matches!(node, Node::Element(e) if is_conditional_extension(e)));
    if existing.is_some_and(
        |i| matches!(&list.children[i], Node::Element(e) if e.bytes() == source.as_bytes()),
    ) {
        return Ok(());
    }
    let mut extension = xml::parse(source.as_bytes())?;
    if extension.namespace_uri().is_none() {
        let mut scoped = list.new_child("ext");
        scoped.attrs = extension.attrs;
        scoped.children = extension.children;
        extension = scoped;
    }
    if let Some(index) = existing {
        list.children[index] = Node::Element(extension);
    } else {
        list.push(extension);
    }
    Ok(())
}

fn linked_bar_id(source: &str) -> Option<String> {
    let rule = xml::parse(source.as_bytes()).ok()?;
    let link = rule.child("extLst")?.elements().find(|ext| {
        ext.attr("uri")
            .is_some_and(|uri| uri.eq_ignore_ascii_case(DATA_BAR_ID))
    })?;
    Some(link.child_ns("id", X14)?.text().trim().to_ascii_lowercase())
}

pub(crate) fn edit_linked_bar(
    sheet: &Sheet,
    index: usize,
    config: ExtendedDataBar,
    range: &str,
) -> Result<Option<(ConditionalRule, String)>> {
    let rule = sheet
        .conditional_rules
        .get(index)
        .ok_or("更新するルールを選択してください")?;
    let old = rule
        .extended_data_bar
        .as_ref()
        .ok_or("拡張データバーがありません")?;
    if old == &config && rule.range == range {
        return Ok(None);
    }
    let source = rule
        .source_rule
        .as_deref()
        .ok_or("通常のデータバー定義がありません")?;
    let id = linked_bar_id(source).ok_or("拡張データバーの参照がありません")?;
    let mut base = xml::parse(source.as_bytes())?;
    let mut extension = xml::parse(
        sheet
            .extended_conditional_xml
            .as_deref()
            .ok_or("拡張データバーの XML がありません")?
            .as_bytes(),
    )?;
    let set = extension
        .child_ns_mut("conditionalFormattings", X14)
        .ok_or("拡張条件付き書式の定義がありません")?;
    let mut matches = set
        .elements_mut()
        .flat_map(Element::elements_mut)
        .filter(|e| is_linked_bar(e, &id));
    let target = matches.next().ok_or("対応する拡張データバーがありません")?;
    if matches.next().is_some() {
        return Err("拡張データバーの参照が重複しています".into());
    }
    drop(matches);
    let extended = target
        .child_ns_mut("dataBar", X14)
        .ok_or("拡張データバーの定義がありません")?;
    let base_bar = base
        .child_mut("dataBar")
        .ok_or("通常のデータバー定義がありません")?;
    let mut next = rule.clone();
    let fallback = next
        .data_bar
        .as_mut()
        .ok_or("通常のデータバー定義がありません")?;
    if old.bar.color != config.bar.color {
        let color = base_bar
            .child_mut("color")
            .ok_or("通常のデータバーの色がありません")?;
        set_bar_rgb(color, config.bar.color);
        fallback.color = config.bar.color;
    }
    let bit = |value| if value { "1" } else { "0" };
    if old.bar.show_value != config.bar.show_value {
        base_bar.set("showValue", bit(config.bar.show_value));
        extended.set("showValue", bit(config.bar.show_value));
        fallback.show_value = config.bar.show_value;
    }
    update_extended_bar_style(extended, Some(old), &config);
    if (old.bar.min_length, old.bar.max_length) != (config.bar.min_length, config.bar.max_length) {
        extended.set("minLength", &config.bar.min_length.to_string());
        extended.set("maxLength", &config.bar.max_length.to_string());
        (fallback.min_length, fallback.max_length) =
            if (config.bar.min_length, config.bar.max_length) == (0, 100) {
                (10, 90)
            } else {
                (config.bar.min_length, config.bar.max_length)
            };
        base_bar.set("minLength", &fallback.min_length.to_string());
        base_bar.set("maxLength", &fallback.max_length.to_string());
    }
    if old.bar.minimum != config.bar.minimum {
        fallback.minimum = edit_bar_threshold(base_bar, extended, 0, &config.bar.minimum)?;
    }
    if old.bar.maximum != config.bar.maximum {
        fallback.maximum = edit_bar_threshold(base_bar, extended, 1, &config.bar.maximum)?;
    }
    if rule.range != range {
        move_extended_bar_range(set, |rule| is_linked_bar(rule, &id), range)?;
        next.range = range.into();
    }
    next.original_data_bar = next.data_bar.clone();
    next.extended_data_bar = Some(config);
    next.source_rule = Some(String::from_utf8(base.bytes()).map_err(|e| e.to_string())?);
    Ok(Some((
        next,
        String::from_utf8(extension.bytes()).map_err(|e| e.to_string())?,
    )))
}

fn update_extended_bar_style(
    extended: &mut Element,
    old: Option<&ExtendedDataBar>,
    config: &ExtendedDataBar,
) {
    let bit = |value| if value { "1" } else { "0" };
    if old.is_none_or(|old| old.gradient != config.gradient) {
        extended.set("gradient", bit(config.gradient));
    }
    if old.is_none_or(|old| old.right_to_left != config.right_to_left) {
        extended.set(
            "direction",
            match config.right_to_left {
                None => "context",
                Some(true) => "rightToLeft",
                Some(false) => "leftToRight",
            },
        );
    }
    if old.is_none_or(|old| old.negative_color != config.negative_color)
        || (old.is_some_and(|old| old.bar.color != config.bar.color)
            && matches!(
                extended.attr("negativeBarColorSameAsPositive"),
                Some("1" | "true")
            ))
    {
        extended.set("negativeBarColorSameAsPositive", "0");
        replace_bar_color(extended, "negativeFillColor", Some(config.negative_color));
    }
    if old.is_none_or(|old| {
        old.border != config.border || old.negative_border != config.negative_border
    }) {
        extended.set("border", bit(config.border.is_some()));
        let same = config.border == config.negative_border;
        extended.set("negativeBarBorderColorSameAsPositive", bit(same));
        replace_bar_color(extended, "borderColor", config.border);
        replace_bar_color(
            extended,
            "negativeBorderColor",
            if same { None } else { config.negative_border },
        );
    }
    if old.is_none_or(|old| old.axis != config.axis) {
        extended.set(
            "axisPosition",
            match config.axis {
                DataBarAxis::Automatic => "automatic",
                DataBarAxis::Midpoint => "middle",
                DataBarAxis::None => "none",
            },
        );
    }
    if old.is_none_or(|old| old.axis != config.axis || old.axis_color != config.axis_color) {
        replace_bar_color(
            extended,
            "axisColor",
            (config.axis != DataBarAxis::None).then_some(config.axis_color),
        );
    }
}

fn is_linked_bar(e: &Element, id: &str) -> bool {
    e.local() == "cfRule"
        && e.namespace_uri() == Some(X14)
        && e.attr("type") == Some("dataBar")
        && e.attr("priority").is_none()
        && e.attr("id")
            .is_some_and(|value| value.trim().eq_ignore_ascii_case(id))
}

pub(crate) fn edit_standalone_bar(
    sheet: &Sheet,
    selected: Option<usize>,
    config: ExtendedDataBar,
    range: &str,
) -> Result<Option<(Vec<ConditionalRule>, String)>> {
    let previous = selected
        .map(|index| {
            sheet
                .extended_bar_rules
                .get(index)
                .ok_or("更新するルールを選択してください")
        })
        .transpose()?;
    let old = previous.and_then(|rule| rule.extended_data_bar.as_ref());
    if previous.is_some_and(|rule| rule.range == range) && old == Some(&config) {
        return Ok(None);
    }
    let mut extension = if let Some(source) = sheet
        .extended_conditional_xml
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        xml::parse(source.as_bytes())?
    } else {
        xml::parse(format!(
            r#"<ext uri="{CONDITIONAL_EXTENSION}" xmlns:x14="{X14}" xmlns:xm="{XM}"><x14:conditionalFormattings/></ext>"#
        ).as_bytes())?
    };
    let priority = if let Some(previous) = previous {
        previous.priority
    } else {
        sheet
            .conditional_rules
            .iter()
            .map(|rule| rule.priority)
            .max()
            .unwrap_or(0)
            .max(
                sheet
                    .extended_conditional_xml
                    .as_deref()
                    .map_or(0, max_extended_priority),
            )
            .checked_add(1)
            .filter(|&priority| i32::try_from(priority).is_ok())
            .ok_or("条件付き書式の優先度が上限に達しています")?
    };
    let set = extension
        .child_ns_mut("conditionalFormattings", X14)
        .ok_or("拡張条件付き書式の定義がありません")?;
    let matches_rule = |e: &Element| {
        e.local() == "cfRule"
            && e.namespace_uri() == Some(X14)
            && e.attr("type") == Some("dataBar")
            && positive_priority(e) == Some(priority)
    };
    if previous.is_none() {
        let mut group = set.new_child("conditionalFormatting");
        let mut rule = group
            .new_child("cfRule")
            .with("type", "dataBar")
            .with("priority", &priority.to_string());
        let mut bar = rule.new_child("dataBar");
        for _ in 0..2 {
            bar.push(bar.new_child("cfvo"));
        }
        rule.push(bar);
        group.push(rule);
        let mut sqref = Element::value("xm:sqref", range).with("xmlns:xm", XM);
        sqref.resolve_created_namespaces();
        group.push(sqref);
        set.push(group);
    }
    let mut candidates = set
        .elements_mut()
        .flat_map(Element::elements_mut)
        .filter(|e| matches_rule(e));
    let rule = candidates
        .next()
        .ok_or("対応する拡張データバーがありません")?;
    if candidates.next().is_some() {
        return Err("拡張データバーの優先度が重複しています".into());
    }
    drop(candidates);
    let bar = rule
        .child_ns_mut("dataBar", X14)
        .ok_or("拡張データバーの定義がありません")?;
    update_extended_bar_style(bar, old, &config);
    if old.is_none_or(|old| old.bar.color != config.bar.color) {
        replace_bar_color(bar, "fillColor", Some(config.bar.color));
    }
    if old.is_none_or(|old| old.bar.show_value != config.bar.show_value) {
        bar.set("showValue", if config.bar.show_value { "1" } else { "0" });
    }
    if old.is_none_or(|old| {
        (old.bar.min_length, old.bar.max_length) != (config.bar.min_length, config.bar.max_length)
    }) {
        bar.set("minLength", &config.bar.min_length.to_string());
        bar.set("maxLength", &config.bar.max_length.to_string());
    }
    if old.is_none_or(|old| old.bar.minimum != config.bar.minimum) {
        write_extended_bar_threshold(bar, 0, &config.bar.minimum)?;
    }
    if old.is_none_or(|old| old.bar.maximum != config.bar.maximum) {
        write_extended_bar_threshold(bar, 1, &config.bar.maximum)?;
    }
    if previous.is_some_and(|rule| rule.range != range) {
        move_extended_bar_range(set, matches_rule, range)?;
    }
    let mut next = sheet.extended_bar_rules.clone();
    let mut rule = previous.cloned().unwrap_or_else(|| ConditionalRule {
        kind: "dataBar".into(),
        priority,
        ..Default::default()
    });
    rule.range = range.into();
    rule.extended_data_bar = Some(config);
    if let Some(index) = selected {
        next[index] = rule;
    } else {
        next.push(rule);
    }
    Ok(Some((
        next,
        String::from_utf8(extension.bytes()).map_err(|e| e.to_string())?,
    )))
}

pub(crate) fn remove_extended_bar(
    source: &str,
    rule: &ConditionalRule,
    standalone: bool,
) -> Result<String> {
    let mut extension = xml::parse(source.as_bytes())?;
    let set = extension
        .child_ns_mut("conditionalFormattings", X14)
        .ok_or("拡張条件付き書式の定義がありません")?;
    let id = if standalone {
        None
    } else {
        Some(
            rule.source_rule
                .as_deref()
                .and_then(linked_bar_id)
                .ok_or("拡張データバーの参照がありません")?,
        )
    };
    let matches_rule = |e: &Element| {
        id.as_ref().map_or_else(
            || is_standalone_bar(e, rule.priority),
            |id| is_linked_bar(e, id),
        )
    };
    if set
        .elements()
        .flat_map(Element::elements)
        .filter(|e| matches_rule(e))
        .count()
        != 1
    {
        return Err("削除対象の拡張データバーを特定できません".into());
    }
    set.children.retain_mut(|node| {
        let Node::Element(group) = node else {
            return true;
        };
        let len = group.children.len();
        group
            .children
            .retain(|node| !matches!(node, Node::Element(e) if matches_rule(e)));
        group.children.len() == len
            || group
                .elements()
                .any(|e| e.local() == "cfRule" && e.namespace_uri() == Some(X14))
    });
    if set.elements().next().is_none() {
        return Ok(String::new());
    }
    String::from_utf8(extension.bytes()).map_err(|e| e.to_string())
}

pub(crate) fn reorder_extended_bars(source: &str, changes: &[(u32, u32)]) -> Result<String> {
    let mut extension = xml::parse(source.as_bytes())?;
    let set = extension
        .child_ns_mut("conditionalFormattings", X14)
        .ok_or("拡張条件付き書式の定義がありません")?;
    let mut counts = vec![0; changes.len()];
    for rule in set.elements_mut().flat_map(Element::elements_mut) {
        if let Some((i, &(_, priority))) = changes
            .iter()
            .enumerate()
            .find(|(_, (old, _))| is_standalone_bar(rule, *old))
        {
            if i32::try_from(priority).is_err() || priority == 0 {
                return Err("拡張ルールの優先度が範囲外です".into());
            }
            rule.set("priority", &priority.to_string());
            counts[i] += 1;
        }
    }
    if counts.iter().any(|&count| count != 1) {
        return Err("移動対象の拡張データバーを特定できません".into());
    }
    String::from_utf8(extension.bytes()).map_err(|e| e.to_string())
}

fn is_standalone_bar(e: &Element, priority: u32) -> bool {
    e.local() == "cfRule"
        && e.namespace_uri() == Some(X14)
        && e.attr("type") == Some("dataBar")
        && positive_priority(e) == Some(priority)
}

fn edit_bar_threshold(
    base: &mut Element,
    extended: &mut Element,
    index: usize,
    threshold: &ConditionalThreshold,
) -> Result<ConditionalThreshold> {
    let automatic = write_extended_bar_threshold(extended, index, threshold)?;
    let node = base
        .elements_mut()
        .filter(|e| e.local() == "cfvo")
        .nth(index)
        .ok_or("通常のデータバーのしきい値がありません")?;
    let kind = match threshold.kind.as_str() {
        "autoMin" => "min",
        "autoMax" => "max",
        kind => kind,
    };
    node.set("type", kind);
    let value = if automatic {
        node.remove_attribute("val");
        "0".into()
    } else {
        node.set("val", &threshold.value);
        threshold.value.clone()
    };
    Ok(ConditionalThreshold {
        kind: kind.into(),
        value,
    })
}

fn write_extended_bar_threshold(
    extended: &mut Element,
    index: usize,
    threshold: &ConditionalThreshold,
) -> Result<bool> {
    let node = extended
        .elements_mut()
        .filter(|e| e.local() == "cfvo" && e.namespace_uri() == Some(X14))
        .nth(index)
        .ok_or("拡張データバーのしきい値がありません")?;
    node.set("type", &threshold.kind);
    let automatic = matches!(
        threshold.kind.as_str(),
        "min" | "max" | "autoMin" | "autoMax"
    );
    if automatic {
        node.remove_ns("f", XM);
    } else if let Some(formula) = node.child_ns_mut("f", XM) {
        formula.children = vec![Node::Text(threshold.value.clone())];
    } else {
        let mut formula = Element::value("xm:f", &threshold.value).with("xmlns:xm", XM);
        formula.resolve_created_namespaces();
        node.children.insert(0, Node::Element(formula));
    }
    Ok(automatic)
}

fn move_extended_bar_range(
    set: &mut Element,
    matches_rule: impl Fn(&Element) -> bool,
    range: &str,
) -> Result<()> {
    let mut moved = set.new_child("conditionalFormatting");
    let group = set
        .elements_mut()
        .find(|group| group.elements().any(&matches_rule))
        .ok_or("拡張データバーの適用範囲がありません")?;
    let original_range = group
        .child_ns("sqref", XM)
        .ok_or("拡張データバーの適用範囲がありません")?;
    let mut new_range = original_range.clone();
    new_range.children = vec![Node::Text(range.into())];
    if group
        .elements()
        .filter(|e| e.local() == "cfRule" && e.namespace_uri() == Some(X14))
        .count()
        == 1
    {
        *group.child_ns_mut("sqref", XM).unwrap() = new_range;
    } else {
        let at = group
            .children
            .iter()
            .position(|node| matches!(node, Node::Element(rule) if matches_rule(rule)))
            .unwrap();
        moved.attrs.clone_from(&group.attrs);
        moved.children.push(group.children.remove(at));
        moved.push(new_range);
        set.push(moved);
    }
    Ok(())
}

fn set_bar_rgb(element: &mut Element, [r, g, b]: [u8; 3]) {
    for attr in ["rgb", "theme", "indexed", "auto", "tint"] {
        element.remove_attribute(attr);
    }
    element.set("rgb", &format!("FF{r:02X}{g:02X}{b:02X}"));
}

fn replace_bar_color(parent: &mut Element, key: &str, color: Option<[u8; 3]>) {
    let Some(color) = color else {
        parent.remove_ns(key, X14);
        return;
    };
    if let Some(existing) = parent.child_ns_mut(key, X14) {
        set_bar_rgb(existing, color);
        return;
    }
    let order = [
        "cfvo",
        "fillColor",
        "borderColor",
        "negativeFillColor",
        "negativeBorderColor",
        "axisColor",
    ];
    let rank = order.iter().position(|&name| name == key).unwrap();
    let at = parent
        .children
        .iter()
        .position(|node| {
            matches!(node, Node::Element(e)
        if order.iter().position(|&name| name == e.local()).unwrap_or(order.len()) > rank)
        })
        .unwrap_or(parent.children.len());
    let mut node = parent.new_child(key);
    set_bar_rgb(&mut node, color);
    parent.children.insert(at, Node::Element(node));
}

pub(super) fn extended_bars(
    source: &str,
    base: &mut [ConditionalRule],
    colors: &WorkbookColors,
) -> Result<Vec<ConditionalRule>> {
    let ext = xml::parse(source.as_bytes())?;
    let mut links = BTreeMap::new();
    for (index, rule) in base.iter().enumerate() {
        if rule.kind == "dataBar"
            && let Some(id) = rule.source_rule.as_deref().and_then(linked_bar_id)
        {
            links.insert(id, index);
        }
    }
    let mut result = Vec::new();
    for group in ext
        .child_ns("conditionalFormattings", X14)
        .into_iter()
        .flat_map(Element::elements)
    {
        let range = group
            .child_ns("sqref", XM)
            .map(Element::text)
            .unwrap_or_default();
        for rule in group
            .elements()
            .filter(|e| e.namespace_uri() == Some(X14) && e.attr("type") == Some("dataBar"))
        {
            let Some(bar) = rule.child_ns("dataBar", X14) else {
                continue;
            };
            if let Some(priority) = positive_priority(rule) {
                if let Some(extended_data_bar) = read_extended_bar(bar, None, colors) {
                    result.push(ConditionalRule {
                        kind: "dataBar".into(),
                        range: range.clone(),
                        priority,
                        stop_if_true: matches!(rule.attr("stopIfTrue"), Some("1" | "true")),
                        extended_data_bar: Some(extended_data_bar),
                        ..Default::default()
                    });
                }
            } else if let Some(index) = rule
                .attr("id")
                .and_then(|id| links.get(&id.trim().to_ascii_lowercase()))
            {
                let base = &mut base[*index];
                if let Some(fallback) = base.data_bar.as_ref() {
                    base.extended_data_bar = read_extended_bar(bar, Some(fallback), colors);
                }
            }
        }
    }
    Ok(result)
}

fn read_extended_bar(
    e: &Element,
    fallback: Option<&ConditionalDataBar>,
    colors: &WorkbookColors,
) -> Option<ExtendedDataBar> {
    let thresholds: Vec<_> = e
        .elements()
        .filter(|v| v.local() == "cfvo" && v.namespace_uri() == Some(X14))
        .collect();
    let [min, max] = thresholds.as_slice() else {
        return None;
    };
    let threshold = |e: &Element| ConditionalThreshold {
        kind: e.attr("type").unwrap_or("num").into(),
        value: e
            .child_ns("f", XM)
            .map(Element::text)
            .unwrap_or_else(|| "0".into()),
    };
    let color = |key, default| {
        e.child_ns(key, X14)
            .map_or(default, |node| colors.resolve(node, default))
    };
    let flag = |key, default| match e.attr(key) {
        Some("true" | "1") => true,
        Some("false" | "0") => false,
        _ => default,
    };
    let positive = color(
        "fillColor",
        fallback.map_or([99, 142, 198], |bar| bar.color),
    );
    let border = flag("border", false).then(|| color("borderColor", positive));
    let negative_color = if flag("negativeBarColorSameAsPositive", false) {
        positive
    } else {
        color("negativeFillColor", [255, 0, 0])
    };
    let negative_border = border.map(|border| {
        if flag("negativeBarBorderColorSameAsPositive", true) {
            border
        } else {
            color("negativeBorderColor", negative_color)
        }
    });
    Some(ExtendedDataBar {
        bar: ConditionalDataBar {
            minimum: threshold(min),
            maximum: threshold(max),
            color: positive,
            min_length: e
                .attr("minLength")
                .and_then(|n| n.parse().ok())
                .unwrap_or(0),
            max_length: e
                .attr("maxLength")
                .and_then(|n| n.parse().ok())
                .unwrap_or(100),
            show_value: flag("showValue", fallback.is_none_or(|bar| bar.show_value)),
        },
        negative_color,
        border,
        negative_border,
        axis_color: color("axisColor", [0; 3]),
        axis: match e.attr("axisPosition") {
            Some("middle") => DataBarAxis::Midpoint,
            Some("none") => DataBarAxis::None,
            _ => DataBarAxis::Automatic,
        },
        right_to_left: match e.attr("direction") {
            Some("leftToRight") => Some(false),
            Some("rightToLeft") => Some(true),
            _ => None,
        },
        gradient: flag("gradient", true),
    })
}

pub(crate) fn write_icon_source(
    config: &IconSet,
    previous: Option<&ConditionalRule>,
) -> Result<String> {
    for (threshold, _) in &config.cuts {
        threshold.validate()?;
    }
    if config.cuts.windows(2).any(|pair| {
        let (a, b) = (&pair[0].0, &pair[1].0);
        a.kind == b.kind
            && matches!(a.kind.as_str(), "num" | "percent" | "percentile")
            && a.value.trim().parse::<f64>().unwrap() > b.value.trim().parse::<f64>().unwrap()
    }) {
        return Err("アイコンセットのしきい値は昇順で指定してください".into());
    }
    let mut rule = if let Some(previous) = previous.filter(|r| r.kind == "iconSet") {
        read_icons(previous)?;
        xml::parse(previous.source_rule.as_deref().unwrap().as_bytes())?
    } else {
        Element::new("cfRule").with("type", "iconSet")
    };
    if rule.child("extLst").is_some() {
        return Err("拡張アイコンセットの編集は未対応です".into());
    }
    let mut set = rule
        .child("iconSet")
        .cloned()
        .unwrap_or_else(|| rule.new_child("iconSet"));
    if set.elements().any(|child| child.local() != "cfvo") {
        return Err("拡張アイコンセットの編集は未対応です".into());
    }
    let old: Vec<_> = set.elements().cloned().collect();
    set.remove("cfvo");
    set.set("iconSet", config.name);
    set.set("reverse", if config.reverse { "1" } else { "0" });
    set.set("showValue", if config.show_value { "1" } else { "0" });
    let first = old.first().cloned().unwrap_or_else(|| {
        set.new_child("cfvo")
            .with("type", "percent")
            .with("val", "0")
    });
    set.push(first);
    for (index, (threshold, inclusive)) in config.cuts.iter().enumerate() {
        let mut element = old
            .get(index + 1)
            .cloned()
            .unwrap_or_else(|| set.new_child("cfvo"));
        element.set("type", &threshold.kind);
        element.set("val", threshold.value.trim());
        element.set("gte", if *inclusive { "1" } else { "0" });
        set.push(element);
    }
    rule.remove("iconSet");
    rule.push(set);
    String::from_utf8(rule.bytes()).map_err(|error| error.to_string())
}
fn inherit_namespaces(element: &mut Element, parent: &Element) {
    for (key, value) in &parent.attrs {
        if (key == "xmlns" || key.starts_with("xmlns:")) && element.attr(key).is_none() {
            element.set(key, value);
        }
    }
}

fn qualify_icon_source(parent: &Element, mut source: Element) -> Element {
    let mut qualified = parent.new_child(source.local());
    qualified.attrs = std::mem::take(&mut source.attrs);
    for child in source.children {
        let child = match child {
            Node::Element(child) => Node::Element(qualify_icon_source(&qualified, child)),
            other => other,
        };
        qualified.children.push(child);
    }
    qualified
}

pub(super) fn read_border_edge(edge: &Element, colors: &WorkbookColors) -> DifferentialBorder {
    let name = edge.attr("style").unwrap_or("none");
    DifferentialBorder {
        style: Some(name.to_owned()),
        color: edge
            .child("color")
            .map(|c| colors.resolve(c, [0; 3]))
            .or_else(|| (name != "none").then_some([0; 3])),
        ..Default::default()
    }
}

pub(super) fn read_format(dxf: &Element, colors: &WorkbookColors) -> DifferentialStyle {
    let mut s = DifferentialStyle::default();
    if let Some(alignment) = dxf.child("alignment") {
        let attr = |name| alignment.attr(name).map(str::trim);
        let boolean = |name| match attr(name) {
            Some("1" | "true") => Some(true),
            Some("0" | "false") => Some(false),
            _ => None,
        };
        s.horizontal = attr("horizontal")
            .filter(|v| {
                matches!(
                    *v,
                    "general"
                        | "left"
                        | "center"
                        | "right"
                        | "fill"
                        | "justify"
                        | "centerContinuous"
                        | "distributed"
                )
            })
            .map(str::to_owned);
        s.vertical = attr("vertical")
            .filter(|v| matches!(*v, "top" | "center" | "bottom" | "justify" | "distributed"))
            .map(str::to_owned);
        s.wrap = boolean("wrapText");
        s.shrink_to_fit = boolean("shrinkToFit");
        s.justify_last_line = boolean("justifyLastLine");
        s.indent = attr("indent").and_then(|v| v.parse().ok());
        s.relative_indent = attr("relativeIndent").and_then(|v| v.parse().ok());
        s.text_rotation = attr("textRotation")
            .and_then(|v| v.parse().ok())
            .filter(|v| matches!(*v, 0..=180 | 255));
        s.reading_order = match attr("readingOrder") {
            Some("0") => Some(CellReadingOrder::Context),
            Some("1") => Some(CellReadingOrder::LeftToRight),
            Some("2") => Some(CellReadingOrder::RightToLeft),
            _ => None,
        };
    }
    if let Some(font) = dxf.child("font") {
        let flag = |key| {
            font.child(key)
                .map(|e| !matches!(e.attr("val"), Some("0" | "false")))
        };
        s.bold = flag("b");
        s.italic = flag("i");
        s.strike = flag("strike");
        s.underline = font
            .child("u")
            .map(|e| e.attr("val").unwrap_or("single").into());
        s.color = font.child("color").map(|c| colors.resolve(c, [0; 3]));
    }
    if let Some(pattern) = dxf.child("fill").and_then(|f| f.child("patternFill")) {
        let code = pattern
            .attr("patternType")
            .map_or(Some(1), StripeFill::pattern_code);
        let foreground = pattern.child("fgColor");
        let background = pattern.child("bgColor");
        if code == Some(1) {
            s.fill = foreground.or(background).map(|c| colors.resolve(c, [0; 3]));
        } else if let Some(code) = code {
            let foreground = foreground.map_or([0; 3], |c| colors.resolve(c, [0; 3]));
            let background = background.map_or([255; 3], |c| colors.resolve(c, [255; 3]));
            s.stripe_fill = StripeFill::from_code(code, foreground, background);
        }
    } else if let Some(gradient) = dxf
        .child("fill")
        .and_then(|fill| fill.child("gradientFill"))
    {
        s.gradient_fill =
            super::xlsx::read_cell_gradient(gradient, |color| colors.resolve(color, [0; 3]));
    }
    s.number_format = dxf
        .child("numFmt")
        .and_then(|n| n.attr("formatCode"))
        .map(crate::header_footer::decode_xml_text);
    if let Some(border) = dxf.child("border") {
        for (i, side) in ["left", "right", "top", "bottom", "diagonal"]
            .into_iter()
            .enumerate()
        {
            let edge = border.child(side).or_else(|| match side {
                "left" => border.child("start"),
                "right" => border.child("end"),
                _ => None,
            });
            if let Some(edge) = edge {
                *s.borders.sides_mut()[i] = read_border_edge(edge, colors);
            }
        }
        s.borders.diagonal_up = border.attr("diagonalUp").map(|v| matches!(v, "1" | "true"));
        s.borders.diagonal_down = border
            .attr("diagonalDown")
            .map(|v| matches!(v, "1" | "true"));
    }
    s
}
fn threshold(e: &Element) -> ConditionalThreshold {
    ConditionalThreshold {
        kind: e.attr("type").unwrap_or("num").into(),
        value: e.attr("val").unwrap_or("0").into(),
    }
}
pub fn read(
    root: &Element,
    styles: Option<&Element>,
    colors: &WorkbookColors,
) -> (Vec<ConditionalRule>, Vec<String>) {
    let mut rules = vec![];
    let mut warnings = vec![];
    for group in root
        .elements()
        .filter(|e| e.local() == "conditionalFormatting")
    {
        let mut group_shell = group.clone();
        group_shell.remove("cfRule");
        inherit_namespaces(&mut group_shell, root);
        let group_xml = String::from_utf8_lossy(&group_shell.bytes()).into_owned();
        for rule in group.elements().filter(|e| e.local() == "cfRule") {
            let dxf = rule
                .attr("dxfId")
                .and_then(|v| v.parse::<usize>().ok())
                .and_then(|i| styles?.child("dxfs")?.elements().nth(i));
            let format = dxf.map(|e| read_format(e, colors)).unwrap_or_default();
            let color_scale = rule.child("colorScale").map(|e| ConditionalColorScale {
                thresholds: e
                    .elements()
                    .filter(|c| c.local() == "cfvo")
                    .map(threshold)
                    .collect(),
                colors: e
                    .elements()
                    .filter(|c| c.local() == "color")
                    .map(|c| colors.resolve(c, [0; 3]))
                    .collect(),
            });
            let data_bar = rule.child("dataBar").and_then(|e| {
                let thresholds = e
                    .elements()
                    .filter(|c| c.local() == "cfvo")
                    .collect::<Vec<_>>();
                if thresholds.len() != 2 {
                    return None;
                }
                Some(ConditionalDataBar {
                    minimum: threshold(thresholds[0]),
                    maximum: threshold(thresholds[1]),
                    color: e
                        .child("color")
                        .map(|c| colors.resolve(c, [99, 142, 198]))
                        .unwrap_or([99, 142, 198]),
                    min_length: e
                        .attr("minLength")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(10),
                    max_length: e
                        .attr("maxLength")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(90),
                    show_value: !matches!(e.attr("showValue"), Some("0" | "false")),
                })
            });
            if let Some(alignment) = dxf.and_then(|e| e.child("alignment"))
                && alignment.attrs.iter().any(|(name, _)| match name.as_str() {
                    "horizontal" => format.horizontal.is_none(),
                    "vertical" => format.vertical.is_none(),
                    "wrapText" => format.wrap.is_none(),
                    "shrinkToFit" => format.shrink_to_fit.is_none(),
                    "justifyLastLine" => format.justify_last_line.is_none(),
                    "indent" => format.indent.is_none(),
                    "relativeIndent" => format.relative_indent.is_none(),
                    "textRotation" => format.text_rotation.is_none(),
                    "readingOrder" => format.reading_order.is_none(),
                    _ => !name.starts_with("xmlns:") && name != "xmlns",
                })
            {
                warnings
                    .push("条件付き書式: 未対応の文字配置の設定は元のファイルに保持します".into());
            }
            if dxf
                .and_then(|e| e.child("border"))
                .is_some_and(|b| b.child("vertical").is_some() || b.child("horizontal").is_some())
            {
                warnings.push("条件付き書式: 内部罫線の差分は保持しますが表示は未対応です".into());
            }
            rules.push(ConditionalRule {
                range: group.attr("sqref").unwrap_or("").into(),
                kind: rule.attr("type").unwrap_or("").into(),
                operator: rule.attr("operator").unwrap_or("").into(),
                formulas: rule
                    .elements()
                    .filter(|e| e.local() == "formula")
                    .map(Element::text)
                    .collect(),
                text: rule.attr("text").unwrap_or("").into(),
                priority: rule
                    .attr("priority")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(u32::MAX),
                stop_if_true: matches!(rule.attr("stopIfTrue"), Some("1" | "true")),
                rank: rule.attr("rank").and_then(|v| v.parse().ok()).unwrap_or(10),
                percent: matches!(rule.attr("percent"), Some("1" | "true")),
                bottom: matches!(rule.attr("bottom"), Some("1" | "true")),
                above_average: !matches!(rule.attr("aboveAverage"), Some("0" | "false")),
                equal_average: matches!(rule.attr("equalAverage"), Some("1" | "true")),
                std_dev: rule
                    .attr("stdDev")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0),
                original_format: Some(format.clone()),
                outline_borders: false,
                format,
                original_color_scale: color_scale.clone(),
                color_scale,
                original_data_bar: data_bar.clone(),
                data_bar,
                extended_data_bar: None,
                source_rule: Some(String::from_utf8_lossy(&rule.bytes()).into_owned()),
                source_group: Some(group_xml.clone()),
                source_dxf: dxf.map(|e| {
                    let mut e = e.clone();
                    if let Some(styles) = styles {
                        inherit_namespaces(&mut e, styles);
                    }
                    String::from_utf8_lossy(&e.bytes()).into_owned()
                }),
            });
        }
    }
    rules.sort_by_key(|r| r.priority);
    (rules, warnings)
}
fn rgb(parent: &Element, key: &str, c: [u8; 3]) -> Element {
    parent
        .new_child(key)
        .with("rgb", &format!("FF{:02X}{:02X}{:02X}", c[0], c[1], c[2]))
}
fn write_threshold(parent: &Element, t: &ConditionalThreshold) -> Result<Element> {
    t.validate()?;
    if !["min", "max", "num", "percent", "percentile", "formula"].contains(&t.kind.as_str()) {
        return Err("しきい値の種類が未対応です".into());
    }
    Ok(parent
        .new_child("cfvo")
        .with("type", &t.kind)
        .with("val", &t.value))
}
fn write_visual(rule: &ConditionalRule, r: &mut Element, has_source: bool) -> Result<()> {
    if rule.kind == "colorScale"
        && let Some(scale) = &rule.color_scale
    {
        if has_source
            && rule.original_color_scale.as_ref() == Some(scale)
            && r.child("colorScale").is_some()
        {
            return Ok(());
        }
        if !(2..=3).contains(&scale.colors.len()) || scale.thresholds.len() != scale.colors.len() {
            return Err("カラースケールは2色または3色で指定してください".into());
        }
        let mut element = r
            .child("colorScale")
            .cloned()
            .unwrap_or_else(|| r.new_child("colorScale"));
        element.remove("cfvo");
        element.remove("color");
        let mut known = vec![];
        for t in &scale.thresholds {
            known.push(Node::Element(write_threshold(&element, t)?));
        }
        for c in &scale.colors {
            known.push(Node::Element(rgb(&element, "color", *c)));
        }
        known.append(&mut element.children);
        element.children = known;
        r.remove("colorScale");
        r.children.insert(0, Node::Element(element));
    }
    if rule.kind == "dataBar"
        && let Some(bar) = &rule.data_bar
    {
        if has_source
            && rule.original_data_bar.as_ref() == Some(bar)
            && r.child("dataBar").is_some()
        {
            return Ok(());
        }
        if bar.min_length > bar.max_length || bar.max_length > 100 {
            return Err("データバーの長さは0〜100%で指定してください".into());
        }
        let mut element = r
            .child("dataBar")
            .cloned()
            .unwrap_or_else(|| r.new_child("dataBar"));
        element.remove("cfvo");
        element.remove("color");
        element.set("minLength", &bar.min_length.to_string());
        element.set("maxLength", &bar.max_length.to_string());
        element.set("showValue", if bar.show_value { "1" } else { "0" });
        let mut known = vec![
            Node::Element(write_threshold(&element, &bar.minimum)?),
            Node::Element(write_threshold(&element, &bar.maximum)?),
            Node::Element(rgb(&element, "color", bar.color)),
        ];
        known.append(&mut element.children);
        element.children = known;
        r.remove("dataBar");
        r.children.insert(0, Node::Element(element));
    }
    Ok(())
}
fn write_format(rule: &ConditionalRule, has_source: bool) -> Result<Element> {
    let mut dxf = rule
        .source_dxf
        .as_ref()
        .map(|s| xml::parse(s.as_bytes()))
        .transpose()?
        .unwrap_or_else(|| Element::new("dxf"));
    if has_source && rule.original_format.as_ref() == Some(&rule.format) {
        return Ok(dxf);
    }
    let old = if has_source {
        rule.original_format.as_ref()
    } else {
        None
    };
    let s = &rule.format;
    let mut font = dxf
        .child("font")
        .cloned()
        .unwrap_or_else(|| dxf.new_child("font"));
    for (key, value, original) in [
        ("b", s.bold, old.and_then(|o| o.bold)),
        ("i", s.italic, old.and_then(|o| o.italic)),
        ("strike", s.strike, old.and_then(|o| o.strike)),
    ] {
        if old.is_none() || value != original {
            font.remove(key);
            if let Some(v) = value {
                font.push(font.new_child(key).with("val", if v { "1" } else { "0" }));
            }
        }
    }
    if old.is_none_or(|o| o.underline != s.underline) {
        font.remove("u");
        if let Some(v) = &s.underline {
            font.push(font.new_child("u").with("val", v));
        }
    }
    if old.is_none_or(|o| o.color != s.color) {
        font.remove("color");
        if let Some(c) = s.color {
            font.push(rgb(&font, "color", c));
        }
    }
    dxf.remove("font");
    if font.elements().next().is_some() {
        dxf.children.insert(0, Node::Element(font));
    }
    if old.is_none_or(|o| {
        o.fill != s.fill || o.stripe_fill != s.stripe_fill || o.gradient_fill != s.gradient_fill
    }) {
        dxf.remove("fill");
        if let Some(gradient) = &s.gradient_fill {
            let mut fill = dxf.new_child("fill");
            super::xlsx::write_cell_gradient(&mut fill, gradient)?;
            dxf.push(fill);
        } else if let Some(stripe) = s.stripe_fill {
            let mut fill = dxf.new_child("fill");
            let mut pattern = fill
                .new_child("patternFill")
                .with("patternType", stripe.pattern());
            pattern.push(rgb(&pattern, "fgColor", stripe.foreground));
            pattern.push(rgb(&pattern, "bgColor", stripe.background));
            fill.push(pattern);
            dxf.push(fill);
        } else if let Some(c) = s.fill {
            let mut fill = dxf.new_child("fill");
            let mut pattern = fill.new_child("patternFill").with("patternType", "solid");
            pattern.push(rgb(&pattern, "fgColor", c));
            fill.push(pattern);
            dxf.push(fill);
        }
    }
    if old.is_none_or(|o| o.number_format != s.number_format) {
        dxf.remove("numFmt");
        if let Some(code) = &s.number_format {
            dxf.push(
                dxf.new_child("numFmt")
                    .with("numFmtId", "164")
                    .with("formatCode", &super::xlsx::encode_xstring_attribute(code)),
            );
        }
    }
    if old.is_none_or(|o| o.borders != s.borders) {
        let mut border = dxf
            .child("border")
            .cloned()
            .unwrap_or_else(|| dxf.new_child("border"));
        let names = ["left", "right", "top", "bottom", "diagonal"];
        for (i, change) in s.borders.sides().into_iter().enumerate() {
            if change.color.is_some() && change.style.is_none() {
                return Err("罫線色を保存するには線種も明示してください".into());
            }
            let original = old.map(|o| o.borders.sides()[i]);
            if original == Some(change) {
                continue;
            }
            let name = names[i];
            let mut edge = border
                .child(name)
                .or_else(|| match name {
                    "left" => border.child("start"),
                    "right" => border.child("end"),
                    _ => None,
                })
                .cloned()
                .unwrap_or_else(|| border.new_child(name));
            edge.name = name.into();
            if old.is_none() || original.is_none_or(|o| o.style != change.style) {
                edge.attrs.retain(|(k, _)| k != "style");
                if let Some(style) = &change.style {
                    if ![
                        "none",
                        "hair",
                        "thin",
                        "medium",
                        "thick",
                        "double",
                        "dotted",
                        "dashed",
                        "dashDot",
                        "dashDotDot",
                        "mediumDashed",
                        "mediumDashDot",
                        "mediumDashDotDot",
                        "slantDashDot",
                    ]
                    .contains(&style.as_str())
                    {
                        return Err("差分罫線の線種が未対応です".into());
                    }
                    edge.set("style", style);
                }
            }
            if old.is_none() || original.is_none_or(|o| o.color != change.color) {
                edge.remove("color");
                if let Some(color) = change.color {
                    edge.push(rgb(&edge, "color", color));
                }
            }
            border.remove(name);
            if i == 0 {
                border.remove("start");
            } else if i == 1 {
                border.remove("end");
            }
            if change.style.is_some()
                || change.color.is_some()
                || !edge.attrs.is_empty()
                || !edge.children.is_empty()
            {
                let order = [
                    "start",
                    "end",
                    "left",
                    "right",
                    "top",
                    "bottom",
                    "diagonal",
                    "vertical",
                    "horizontal",
                ];
                let rank = order.iter().position(|n| *n == name).unwrap();
                let pos=border.children.iter().position(|n|matches!(n,Node::Element(e)if order.iter().position(|n|*n==e.local()).is_none_or(|v|v>rank))).unwrap_or(border.children.len());
                border.children.insert(pos, Node::Element(edge));
            }
        }
        for (key, value, original) in [
            (
                "diagonalUp",
                s.borders.diagonal_up,
                old.and_then(|o| o.borders.diagonal_up),
            ),
            (
                "diagonalDown",
                s.borders.diagonal_down,
                old.and_then(|o| o.borders.diagonal_down),
            ),
        ] {
            if old.is_none() || value != original {
                border.attrs.retain(|(k, _)| k != key);
                if let Some(v) = value {
                    border.set(key, if v { "1" } else { "0" });
                }
            }
        }
        dxf.remove("border");
        if !border.children.is_empty() || !border.attrs.is_empty() {
            dxf.push(border);
        }
    }
    let mut alignment = dxf
        .child("alignment")
        .cloned()
        .unwrap_or_else(|| dxf.new_child("alignment"));
    macro_rules! alignment_attribute {
        ($name:literal, $field:ident, $encode:expr) => {
            if old.is_none_or(|original| original.$field != s.$field) {
                match s.$field.as_ref() {
                    Some(value) => alignment.set($name, &($encode)(value)),
                    None if old.is_some() => alignment.remove_attribute($name),
                    None => {}
                }
            }
        };
    }
    let flag = |value: &bool| u8::from(*value).to_string();
    alignment_attribute!("horizontal", horizontal, Clone::clone);
    alignment_attribute!("vertical", vertical, Clone::clone);
    alignment_attribute!("wrapText", wrap, flag);
    alignment_attribute!("shrinkToFit", shrink_to_fit, flag);
    alignment_attribute!("justifyLastLine", justify_last_line, flag);
    alignment_attribute!("indent", indent, ToString::to_string);
    alignment_attribute!("relativeIndent", relative_indent, ToString::to_string);
    alignment_attribute!("textRotation", text_rotation, ToString::to_string);
    alignment_attribute!("readingOrder", reading_order, |value: &CellReadingOrder| {
        (*value as u8).to_string()
    });
    dxf.remove("alignment");
    if !alignment.attrs.is_empty() || !alignment.children.is_empty() {
        dxf.push(alignment);
    }
    // Differential style children have a fixed order in SpreadsheetML.
    let order = [
        "font",
        "numFmt",
        "fill",
        "alignment",
        "border",
        "protection",
        "extLst",
    ];
    dxf.children.sort_by_key(|n| {
        if let Node::Element(e) = n {
            order.iter().position(|v| *v == e.local()).unwrap_or(99)
        } else {
            99
        }
    });
    Ok(dxf)
}
fn expand_outline_rules(sheet: &Sheet) -> Result<Vec<ConditionalRule>> {
    if sheet.has_extended_conditional() {
        return Err("外枠の条件付き罫線と拡張ルールの併用は XLSX へ変換できません。".into());
    }
    let mut ordered: Vec<_> = sheet.conditional_rules.iter().collect();
    ordered.sort_by_key(|rule| rule.priority);
    let mut expanded = Vec::new();
    let mut compiler = super::xls_formula::Compiler::new(std::slice::from_ref(sheet));
    for rule in ordered {
        if !rule.outline_borders {
            expanded.push(rule.clone());
            continue;
        }
        let error = "外枠の条件付き罫線を XLSX へ変換できません。";
        let expression = rule.kind == "expression";
        if (!expression
            && !matches!(
                rule.kind.as_str(),
                "cellIs"
                    | "containsText"
                    | "notContainsText"
                    | "beginsWith"
                    | "endsWith"
                    | "containsBlanks"
                    | "notContainsBlanks"
                    | "containsErrors"
                    | "notContainsErrors"
            ))
            || rule.format.borders.diagonal != DifferentialBorder::default()
            || rule.format.borders.diagonal_up.is_some()
            || rule.format.borders.diagonal_down.is_some()
        {
            return Err(error.into());
        }
        let areas: Vec<_> = rule
            .range
            .split_whitespace()
            .map(range)
            .collect::<Option<_>>()
            .ok_or(error)?;
        if areas.is_empty()
            || areas.len() > 1026
            || areas
                .iter()
                .any(|&(a, b, z, d)| a == 0 || b == 0 || z > 65_536 || d > 256)
        {
            return Err(error.into());
        }
        let operands = rule
            .formulas
            .iter()
            .map(|formula| {
                super::xls_conditional::compile_operand(
                    &mut compiler,
                    &sheet.name,
                    formula,
                    &areas,
                    expression,
                )
            })
            .collect::<Result<Vec<_>>>()?;
        let mut rows = Vec::new();
        for &(top, _, bottom, _) in &areas {
            for row in [top, bottom + 1] {
                rows.extend([row.saturating_sub(1).max(1), row, row + 1]);
            }
        }
        rows.sort_unstable();
        rows.dedup();
        // Every row in a band has the same coverage and the same adjacent-row coverage.
        let coverage = |row| {
            let mut covered = [false; 258];
            for &(top, left, bottom, right) in &areas {
                if (top..=bottom).contains(&row) {
                    covered[left as usize..=right as usize].fill(true);
                }
            }
            covered
        };
        let mut partitions: [Vec<PrintArea>; 16] = std::array::from_fn(|_| Vec::new());
        let mut previous: BTreeMap<(u8, usize, usize), usize> = BTreeMap::new();
        for band in rows.windows(2) {
            let (top, bottom) = (band[0], band[1] - 1);
            let here = coverage(top);
            let above = coverage(top - 1);
            let below = coverage(top + 1);
            let edge_mask = |column: usize| {
                u8::from(!here[column - 1])
                    | (u8::from(!here[column + 1]) << 1)
                    | (u8::from(!above[column]) << 2)
                    | (u8::from(!below[column]) << 3)
            };
            let mut current = BTreeMap::new();
            let mut col = 1;
            while col <= 256 {
                if !here[col] {
                    col += 1;
                    continue;
                }
                let left = col;
                let mask = edge_mask(col);
                col += 1;
                while col <= 256 && here[col] && edge_mask(col) == mask {
                    col += 1;
                }
                let right = col - 1;
                let key = (mask, left, right);
                let rectangles = &mut partitions[usize::from(mask)];
                let index = if let Some(&index) = previous.get(&key) {
                    rectangles[index].2 = bottom;
                    index
                } else {
                    rectangles.push((top, left as u32, bottom, right as u32));
                    rectangles.len() - 1
                };
                current.insert(key, index);
            }
            previous = current;
        }
        for (mask, rectangles) in partitions.into_iter().enumerate() {
            if rectangles.is_empty() {
                continue;
            }
            let mut fragment = rule.clone();
            fragment.outline_borders = false;
            fragment.formulas = operands
                .iter()
                .map(|operand| {
                    super::xls_conditional::decode_operand(operand, &rectangles, expression)
                })
                .collect::<Option<_>>()
                .ok_or(error)?;
            fragment.range = rectangles
                .into_iter()
                .map(|(a, b, z, d)| {
                    let first = address(a, b);
                    if (a, b) == (z, d) {
                        first
                    } else {
                        format!("{first}:{}", address(z, d))
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            for (side, edge) in fragment
                .format
                .borders
                .sides_mut()
                .into_iter()
                .take(4)
                .enumerate()
            {
                if mask & (1 << side) == 0 {
                    *edge = DifferentialBorder::default();
                }
            }
            expanded.push(fragment);
        }
    }
    for (index, rule) in expanded.iter_mut().enumerate() {
        rule.priority = index as u32 + 1;
    }
    Ok(expanded)
}

pub fn write(
    root: &mut Element,
    styles: &mut Element,
    sheet: &Sheet,
    has_source: bool,
) -> Result<()> {
    let mut groups = BTreeMap::<(usize, String, Option<String>), Element>::new();
    let mut group_order = Vec::<(String, Option<String>)>::new();
    let expanded;
    let rules = if sheet
        .conditional_rules
        .iter()
        .any(|rule| rule.outline_borders)
    {
        expanded = expand_outline_rules(sheet)?;
        &expanded
    } else {
        &sheet.conditional_rules
    };
    for rule in rules {
        if rule.range.split_whitespace().any(|s| range(s).is_none()) || rule.range.trim().is_empty()
        {
            return Err("条件付き書式の範囲が不正です".into());
        }
        let group_key = (rule.range.clone(), rule.source_group.clone());
        let group_index = if let Some(i) = group_order.iter().position(|key| *key == group_key) {
            i
        } else {
            group_order.push(group_key);
            group_order.len() - 1
        };
        let group = groups
            .entry((group_index, rule.range.clone(), rule.source_group.clone()))
            .or_insert_with(|| {
                let mut g = rule
                    .source_group
                    .as_ref()
                    .and_then(|s| xml::parse(s.as_bytes()).ok())
                    .unwrap_or_else(|| root.new_child("conditionalFormatting"));
                g.remove("cfRule");
                g.set("sqref", &rule.range);
                g
            });
        let mut r = rule
            .source_rule
            .as_ref()
            .map(|s| xml::parse(s.as_bytes()))
            .transpose()?
            .unwrap_or_else(|| group.new_child("cfRule"));
        if rule.kind == "iconSet" && r.namespace_uri().is_none() && group.namespace_uri().is_some()
        {
            r = qualify_icon_source(group, r);
        }
        if r.attr("type") != Some(&rule.kind) {
            for name in ["colorScale", "dataBar", "iconSet"] {
                r.remove(name);
            }
            r.attrs.retain(|(k, _)| {
                ![
                    "operator",
                    "text",
                    "rank",
                    "percent",
                    "bottom",
                    "aboveAverage",
                    "stdDev",
                    "equalAverage",
                    "timePeriod",
                ]
                .contains(&k.as_str())
            });
        }
        r.set("type", &rule.kind);
        r.set("priority", &rule.priority.to_string());
        r.set("stopIfTrue", if rule.stop_if_true { "1" } else { "0" });
        if !rule.operator.is_empty() {
            r.set("operator", &rule.operator);
        }
        if !rule.text.is_empty() {
            r.set("text", &rule.text);
        }
        if rule.kind == "top10" {
            r.set("rank", &rule.rank.to_string());
            r.set("percent", if rule.percent { "1" } else { "0" });
            r.set("bottom", if rule.bottom { "1" } else { "0" });
        }
        if rule.kind == "aboveAverage" {
            r.set("aboveAverage", if rule.above_average { "1" } else { "0" });
            r.set("equalAverage", if rule.equal_average { "1" } else { "0" });
            r.attrs.retain(|(k, _)| k != "stdDev");
            if rule.std_dev != 0 {
                r.set("stdDev", &rule.std_dev.to_string());
            }
        }
        if rule.source_dxf.is_some() || rule.format != DifferentialStyle::default() {
            let mut dxf = write_format(rule, has_source)?;
            if (!has_source || rule.original_format.as_ref() != Some(&rule.format))
                && let Some(num) = dxf.child_mut("numFmt")
            {
                let mut numbers = vec![];
                styles.all("numFmt", &mut numbers);
                let same = numbers
                    .iter()
                    .find(|e| e.attr("formatCode") == num.attr("formatCode"))
                    .and_then(|e| e.attr("numFmtId"))
                    .and_then(|v| v.parse::<u32>().ok());
                let next = numbers
                    .iter()
                    .filter_map(|e| e.attr("numFmtId").and_then(|v| v.parse::<u32>().ok()))
                    .max()
                    .unwrap_or(163)
                    .max(163)
                    .saturating_add(1);
                num.set("numFmtId", &same.unwrap_or(next).to_string());
            }
            let index = super::xlsx::append_item(styles, "dxfs", dxf);
            r.set("dxfId", &index.to_string());
        }
        if matches!(rule.kind.as_str(), "colorScale" | "dataBar" | "iconSet") {
            r.attrs.retain(|(k, _)| k != "dxfId");
        }
        write_visual(rule, &mut r, has_source)?;
        r.remove("formula");
        for formula in &rule.formulas {
            let pos = r
                .children
                .iter()
                .position(|n| matches!(n,Node::Element(e)if e.local()=="extLst"))
                .unwrap_or(r.children.len());
            r.children
                .insert(pos, Node::Element(r.value_child("formula", formula)));
        }
        group.push(r);
    }
    root.remove("conditionalFormatting");
    let mut pos=root.children.iter().position(|n|matches!(n,Node::Element(e)if matches!(e.local(),"dataValidations"|"hyperlinks"|"printOptions"|"pageMargins"|"pageSetup"|"headerFooter"|"rowBreaks"|"colBreaks"|"drawing"|"extLst"))).unwrap_or(root.children.len());
    for group in groups.into_values() {
        root.children.insert(pos, Node::Element(group));
        pos += 1;
    }
    Ok(())
}

#[test]
fn conditional_alignment_is_printed_and_preserved_when_the_rule_changes() {
    use crate::layout::{Draw, TextEngine, pages};

    let styles = xml::parse(
        br#"<styleSheet><dxfs><dxf><alignment horizontal="right" wrapText="false"
            indent="1" relativeIndent="-2" vendor="keep"/></dxf></dxfs></styleSheet>"#,
    )
    .unwrap();
    let worksheet = xml::parse(
        br#"<worksheet><conditionalFormatting sqref="A1">
            <cfRule type="expression" dxfId="0" priority="1"><formula>A1="X"</formula></cfRule>
        </conditionalFormatting></worksheet>"#,
    )
    .unwrap();
    let colors = WorkbookColors::read(&Default::default(), Some(&styles));
    let (rules, warnings) = read(&worksheet, Some(&styles), &colors);
    assert_eq!(warnings.len(), 1);
    let mut doc = Document::new(Kind::Spreadsheet);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let cell = sheets[0].ensure_cell(1, 1);
    cell.input = "X".into();
    cell.style.horizontal = "left".into();
    cell.style.wrap = true;
    sheets[0].conditional_rules = rules;
    let mut engine = TextEngine::default();
    let glyph_x = |doc: &Document, engine: &mut TextEngine, letter: &str| {
        pages(doc, engine).unwrap()[0]
            .draws
            .iter()
            .find_map(|draw| match draw {
                Draw::Glyph(glyph) if glyph.unicode == letter => Some(glyph.x),
                _ => None,
            })
            .unwrap()
    };
    doc.recalculate();
    let aligned = glyph_x(&doc, &mut engine, "X");
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    let formatted = &sheets[0].conditional_cells["A1"].style;
    assert_eq!(formatted.horizontal, "right");
    assert!(!formatted.wrap);
    assert_eq!(formatted.indent, 1);
    assert_eq!(sheets[0].conditional_cells["A1"].relative_indent, -2);
    let rule = &mut sheets[0].conditional_rules[0];
    rule.format.color = Some([255, 0, 0]);
    rule.format.relative_indent = Some(4);
    let changed = write_format(rule, true).unwrap();
    let alignment = changed.child("alignment").unwrap();
    assert_eq!(alignment.attr("relativeIndent"), Some("4"));
    assert_eq!(alignment.attr("vendor"), Some("keep"));
    assert_eq!(alignment.attr("wrapText"), Some("false"));
    assert_eq!(read_format(&changed, &colors), rule.format);
    doc.recalculate();
    let further_from_right = glyph_x(&doc, &mut engine, "X");
    assert!(aligned > further_from_right + 5.);
    let Content::Sheets(sheets) = &mut doc.content else {
        unreachable!()
    };
    sheets[0].ensure_cell(1, 1).input = "Y".into();
    doc.recalculate();
    assert!(aligned > glyph_x(&doc, &mut engine, "Y") + 10.);
}
