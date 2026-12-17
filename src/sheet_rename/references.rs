use crate::Result;
use std::collections::{BTreeMap, BTreeSet};
mod scopes;
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Atom,
    Bang,
    Colon,
    Opaque,
    Other,
}
struct Token {
    start: usize,
    end: usize,
    kind: Kind,
    text: String,
}
pub(crate) struct References {
    old: String,
    new: String,
    names: BTreeSet<String>,
    deleted: Option<Vec<String>>,
    tables: BTreeMap<String, Option<String>>,
}
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}
impl References {
    pub fn new(names: impl Iterator<Item = String>, old: &str, new: &str) -> Self {
        Self {
            old: old.to_lowercase(),
            new: new.into(),
            names: names.map(|n| n.to_lowercase()).collect(),
            deleted: None,
            tables: BTreeMap::new(),
        }
    }
    pub(crate) fn copied_table(&self, name: &str) -> Option<&str> {
        self.tables.get(&name.to_lowercase())?.as_deref()
    }
    pub(crate) fn copy_table(&mut self, old: &str, new: &str) -> Result<()> {
        if self
            .tables
            .insert(old.to_lowercase(), Some(new.into()))
            .is_some()
        {
            return Err("テーブル名が重複しています".into());
        }
        Ok(())
    }
    pub fn deleting(names: &[String], index: usize, tables: &[String]) -> Self {
        Self {
            old: names[index].to_lowercase(),
            new: String::new(),
            names: names.iter().map(|n| n.to_lowercase()).collect(),
            deleted: Some(names.to_vec()),
            tables: tables.iter().map(|t| (t.to_lowercase(), None)).collect(),
        }
    }
    pub fn is_deleting(&self) -> bool {
        self.deleted.is_some()
    }
    pub fn is_old(&self, s: &str) -> bool {
        s.to_lowercase() == self.old
    }
    fn known(&self, s: &str) -> bool {
        self.names.contains(&s.to_lowercase())
    }
    fn qualifier(&self, s: &str) -> Option<String> {
        if s.contains(['[', ']']) {
            return None;
        }
        if self.is_old(s) {
            return Some(if self.is_deleting() {
                "#REF!".into()
            } else {
                quote(&self.new)
            });
        }
        if let Some(names) = &self.deleted
            && let Some((a, b)) = s.split_once(':')
        {
            if !self.is_old(a) && !self.is_old(b) {
                return None;
            }
            let ia = names
                .iter()
                .position(|n| n.to_lowercase() == a.to_lowercase())?;
            let ib = names
                .iter()
                .position(|n| n.to_lowercase() == b.to_lowercase())?;
            if ia == ib {
                return Some("#REF!".into());
            }
            let aa = if self.is_old(a) {
                &names[if ia < ib { ia + 1 } else { ia - 1 }]
            } else {
                a
            };
            let bb = if self.is_old(b) {
                &names[if ib < ia { ib + 1 } else { ib - 1 }]
            } else {
                b
            };
            return Some(quote(&if aa.to_lowercase() == bb.to_lowercase() {
                aa.to_string()
            } else {
                format!("{aa}:{bb}")
            }));
        }
        if let Some((a, b)) = s.split_once(':')
            && (self.is_old(a) || self.is_old(b))
        {
            return Some(quote(&format!(
                "{}:{}",
                if self.is_old(a) { &self.new } else { a },
                if self.is_old(b) { &self.new } else { b }
            )));
        }
        None
    }
    pub fn formula(&self, value: &str) -> Result<String> {
        let ts = tokens(value)?;
        let mut replacements = vec![];
        let mut i = 0;
        while i < ts.len() {
            let t = &ts[i];
            // Only the opening literal of HYPERLINK's location argument is
            // a destination. Preserve labels, external URLs and computed suffixes.
            if !self.is_deleting() && i >= 2 && t.kind == Kind::Opaque
                && ts[i - 2].kind == Kind::Atom
                && ts[i - 2].text.eq_ignore_ascii_case("HYPERLINK")
                && &value[ts[i - 1].start..ts[i - 1].end] == "("
                && let Some(raw) = t.text.strip_prefix('#')
                && let Some((sheet, suffix)) = crate::model::split_sheet_reference(raw)
                && self.is_old(&sheet)
            {
                let target = format!("#{}!{suffix}", quote(&self.new)).replace('"', r#""""#);
                replacements.push((t.start, t.end, format!(r#""{target}""#)));
            }
            let external = i > 0
                && ts[i - 1].kind == Kind::Opaque
                && ts[i - 1].end == t.start
                && value[ts[i - 1].start..].starts_with('[');
            let external = external || t.text.contains(['[', ']']);
            if t.kind == Kind::Atom
                && external
                && i + 3 < ts.len()
                && ts[i + 1].kind == Kind::Colon
                && ts[i + 2].kind == Kind::Atom
                && ts[i + 3].kind == Kind::Bang
            {
                i += 4;
                continue;
            }
            if t.kind == Kind::Atom && !external {
                if i + 3 < ts.len()
                    && ts[i + 1].kind == Kind::Colon
                    && ts[i + 2].kind == Kind::Atom
                    && ts[i + 3].kind == Kind::Bang
                    && self.known(&t.text)
                    && self.known(&ts[i + 2].text)
                    && (i == 0 || ts[i - 1].kind != Kind::Bang)
                {
                    if let Some(new) = self.qualifier(&format!("{}:{}", t.text, ts[i + 2].text)) {
                        if new == "#REF!" {
                            let (end, after) = reference_end(value, &ts, i + 4)?;
                            replacements.push((t.start, end, new));
                            i = after;
                            continue;
                        }
                        replacements.push((t.start, ts[i + 2].end, new));
                    }
                    i += 4;
                    continue;
                }
                if i + 1 < ts.len() && ts[i + 1].kind == Kind::Bang {
                    if let Some(new) = self.qualifier(&t.text) {
                        if new == "#REF!" {
                            let (end, after) = reference_end(value, &ts, i + 2)?;
                            replacements.push((t.start, end, new));
                            i = after;
                            continue;
                        }
                        replacements.push((t.start, t.end, new));
                    }
                    i += 2;
                    continue;
                }
            }
            if t.kind == Kind::Atom
                && !external
                && !self.tables.is_empty()
                && let Some(replacement) = self.tables.get(&t.text.to_lowercase())
            {
                let structured = i + 1 < ts.len()
                    && ts[i + 1].kind == Kind::Opaque
                    && value[ts[i + 1].start..].starts_with('[')
                    && ts[i + 1].start == t.end;
                let call = ts.get(i + 1).is_some_and(|t| &value[t.start..t.end] == "(");
                let qualified = i > 0 && ts[i - 1].kind == Kind::Bang;
                if call || (!structured && !qualified && scopes::local(value, &ts, i)?) {
                    i += 1;
                    continue;
                }
                if let Some(new) = replacement {
                    replacements.push((t.start, t.end, new.clone()));
                    i += 1;
                    continue;
                }
                let end = if structured {
                    i += 1;
                    ts[i].end
                } else {
                    t.end
                };
                replacements.push((t.start, end, "#REF!".into()));
            }
            i += 1;
        }
        let mut out = String::new();
        let mut at = 0;
        for (start, end, new) in replacements {
            out.push_str(&value[at..start]);
            out.push_str(&new);
            at = end;
        }
        out.push_str(&value[at..]);
        Ok(out)
    }
}
fn reference_end(s: &str, ts: &[Token], mut i: usize) -> Result<(usize, usize)> {
    let start = i;
    loop {
        let t = ts.get(i).ok_or("削除先シートの参照先がありません")?;
        if t.kind == Kind::Atom {
            i += 1;
            if ts.get(i).is_some_and(|t| t.kind == Kind::Bang) {
                i += 1;
                continue;
            }
            if ts.get(i).is_some_and(|t| {
                t.kind == Kind::Opaque && s[t.start..].starts_with('[') && t.start == ts[i - 1].end
            }) {
                i += 1;
            }
        } else if t.kind == Kind::Opaque
            && (s[t.start..].starts_with('#') || s[t.start..].starts_with('['))
        {
            i += 1;
            if s[t.start..].starts_with('[') && ts.get(i).is_some_and(|t| t.kind == Kind::Atom) {
                continue;
            }
        } else {
            return Err("削除先シートの参照形式は対応中です".into());
        }
        if ts.get(i).is_some_and(|t| t.kind == Kind::Colon) {
            i += 1;
            continue;
        }
        if ts
            .get(i)
            .is_some_and(|t| t.kind == Kind::Other && s[t.start..].starts_with('('))
        {
            return Err("シートスコープの関数参照の削除は対応中です".into());
        }
        break;
    }
    if i == start {
        return Err("削除先の参照が空です".into());
    }
    Ok((ts[i - 1].end, i))
}
fn tokens(s: &str) -> Result<Vec<Token>> {
    let mut out = vec![];
    let mut at = 0;
    while at < s.len() {
        let ch = s[at..].chars().next().unwrap();
        let start = at;
        if ch.is_whitespace() {
            at += ch.len_utf8();
            continue;
        }
        let (kind, text) = if ch == '\'' || ch == '"' {
            at += 1;
            let mut text = String::new();
            let mut closed = false;
            while at < s.len() {
                let c = s[at..].chars().next().unwrap();
                at += c.len_utf8();
                if c == ch {
                    if s[at..].starts_with(ch) {
                        text.push(ch);
                        at += 1;
                    } else {
                        closed = true;
                        break;
                    }
                } else {
                    text.push(c);
                }
            }
            if !closed {
                return Err("数式中の引用符が閉じていないためシート名を変更できません".into());
            }
            (if ch == '\'' { Kind::Atom } else { Kind::Opaque }, text)
        } else if ch == '[' {
            let mut depth = 0;
            while at < s.len() {
                let c = s[at..].chars().next().unwrap();
                at += c.len_utf8();
                if c == '\'' && at < s.len() {
                    let escaped = s[at..].chars().next().unwrap();
                    if "[]#'@".contains(escaped) {
                        at += escaped.len_utf8();
                        continue;
                    }
                }
                if c == '[' {
                    depth += 1;
                } else if c == ']' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            if depth != 0 {
                return Err("数式の角括弧が閉じていません".into());
            }
            (Kind::Opaque, String::new())
        } else if ch == '#' {
            let error = [
                "#REF!", "#DIV/0!", "#VALUE!", "#NAME?", "#NUM!", "#N/A", "#NULL!", "#SPILL!",
                "#CALC!", "#CIRC!",
            ]
            .into_iter()
            .find(|e| {
                s[at..]
                    .get(..e.len())
                    .is_some_and(|x| x.eq_ignore_ascii_case(e))
            });
            at += error.map_or(1, str::len);
            (Kind::Opaque, String::new())
        } else if "!:]+-*/^&=<>(),;{}%@\\".contains(ch) {
            at += ch.len_utf8();
            (
                match ch {
                    '!' => Kind::Bang,
                    ':' => Kind::Colon,
                    _ => Kind::Other,
                },
                String::new(),
            )
        } else {
            while at < s.len() {
                let c = s[at..].chars().next().unwrap();
                if c.is_whitespace() || "\"'[]:!+-*/^&=<>(),;{}%#@\\".contains(c) {
                    break;
                }
                at += c.len_utf8();
            }
            (Kind::Atom, s[start..at].into())
        };
        out.push(Token {
            start,
            end: at,
            kind,
            text,
        });
    }
    Ok(out)
}
/// Convert Excel's storage spelling only at editor boundaries. Keep original
/// offsets for quoted strings, sheet names, table fields and unsupported calls.
pub(crate) fn editor_formula(value: &str) -> Option<String> {
    if !value.starts_with('=') || !value.contains("_xlfn.") { return None; }
    let ts = tokens(value).ok()?;
    let raw = |i: usize| &value[ts[i].start..ts[i].end];
    let mut out = String::new();
    let mut copied = 0;
    for (i, t) in ts.iter().enumerate() {
        if t.start < copied || t.kind != Kind::Atom || !raw(i).starts_with('_') {
            continue;
        }
        let mut end = t.end;
        let replacement;
        let text = if let Some(name) = raw(i).strip_prefix("_xlpm.") {
            if !scopes::local(value, &ts, i).ok()? { continue; }
            name
        } else if let Some(name) = raw(i).strip_prefix("_xlfn.") {
            if i + 1 >= ts.len() || raw(i + 1) != "(" { continue; }
            let function = name.strip_prefix("_xlws.").unwrap_or(name);
            if name.eq_ignore_ascii_case("ANCHORARRAY") {
                let mut cell = i + 2;
                if ts.get(cell + 1).is_some_and(|t| t.kind == Kind::Bang) { cell += 2; }
                if cell + 1 >= ts.len() || raw(cell + 1) != ")"
                    || crate::model::parse_address(raw(cell)).is_none()
                {
                    continue;
                }
                replacement = format!("{}#", &value[ts[i + 2].start..ts[cell].end]);
                end = ts[cell + 1].end;
                &replacement
            } else if name.eq_ignore_ascii_case("LET") || name.eq_ignore_ascii_case("LAMBDA")
                || ironcalc_base::xlsx_function_name(function)
                    .is_some_and(|stored| stored.eq_ignore_ascii_case(raw(i)))
            {
                function
            } else {
                continue;
            }
        } else {
            continue;
        };
        out.push_str(&value[copied..t.start]);
        out.push_str(text);
        copied = end;
    }
    if copied == 0 { return None; }
    out.push_str(&value[copied..]);
    Some(out)
}

#[test]
fn editor_spelling_preserves_literals_scopes_and_unrecognized_extensions() {
    let input = r#"=_xlfn.LET(_xlpm.金額,_xlfn.ANCHORARRAY('月 報'!$G2),_xlfn._xlws.FILTER(_xlpm.金額,A1:A3>0,"_xlfn.LET("))"#;
    assert_eq!(editor_formula(input).unwrap(),
        r#"=LET(金額,'月 報'!$G2#,FILTER(金額,A1:A3>0,"_xlfn.LET("))"#);
    let other = r#"=_xlfn.UNKNOWN(_xlpm.x,表[_xlfn.XLOOKUP],'_xlfn.LET'!A1,"_xlfn.LET(")"#;
    assert_eq!(editor_formula(other), None);
    assert_eq!(editor_formula("=_xlfn.LAMBDA(_xlpm.x,_xlpm.x+1)(3)").unwrap(),
        "=LAMBDA(x,x+1)(3)");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hyperlink_rename_changes_only_the_local_destination() {
        let r = References::new(["旧 月".into()].into_iter(), "旧 月", "新'月");
        assert_eq!(
            r.formula(r##"=hyperlink( "#'旧 月'!D"&B1,"#'旧 月'!A1")"##).unwrap(),
            r##"=hyperlink( "#'新''月'!D"&B1,"#'旧 月'!A1")"##,
        );
        for input in [r##"=HYPERLINK("https://example.org/#'旧 月'!D2")"##,
                      r##"=HYPERLINK("#'[book]旧 月'!D2")"##, r##"=IF(A1,"#'旧 月'!D2","")"##] {
            assert_eq!(r.formula(input).unwrap(), input);
        }
    }

    #[test]
    fn lexical_references_preserve_literals_external_books_and_structured_fields() {
        let r = References::new(
            ["Old".into(), "Last".into()].into_iter(),
            "Old",
            "新 O'Brien 😀",
        );
        assert_eq!(r.formula("=SUM(Old!$A$1,'Old'!B2,\"Old!A1\",Table[Old!A1],'[book.xlsx]Old'!A1,[book.xlsx]Old!A1)").unwrap(),"=SUM('新 O''Brien 😀'!$A$1,'新 O''Brien 😀'!B2,\"Old!A1\",Table[Old!A1],'[book.xlsx]Old'!A1,[book.xlsx]Old!A1)");
        assert_eq!(
            r.formula("=SUM(Old:Last!A1,'Old:Last'!B2)").unwrap(),
            "=SUM('新 O''Brien 😀:Last'!A1,'新 O''Brien 😀:Last'!B2)"
        );
        let other = References::new(["Old".into(), "Last".into()].into_iter(), "Last", "New");
        let external = "=SUM([book]Old:Last!A1,'[book]Old:Last'!A2)";
        assert_eq!(other.formula(external).unwrap(), external);
        assert_eq!(
            r.formula("=Old!A1:Old!B2+#REF!").unwrap(),
            "='新 O''Brien 😀'!A1:'新 O''Brien 😀'!B2+#REF!"
        );
    }
}

#[cfg(test)]
mod deletion_tests {
    use super::*;
    #[test]
    fn delete_reference_spans_and_3d_endpoints_preserve_other_tokens() {
        let names = vec!["First".into(), "Gone".into(), "Last".into()];
        let r = References::deleting(&names, 1, &["DataTable".into()]);
        assert_eq!(
            r.formula("=SUM(Gone!A1:B2)+Gone!$C$3+\"Gone!A1\"+Table[Gone!A1]")
                .unwrap(),
            "=SUM(#REF!)+#REF!+\"Gone!A1\"+Table[Gone!A1]"
        );
        assert_eq!(
            r.formula("=SUM(First:Gone!A1,Gone:Last!B1,'First:Last'!C1)")
                .unwrap(),
            "=SUM('First'!A1,'Last'!B1,'First:Last'!C1)"
        );
        assert_eq!(r.formula("=Gone!A1:Gone!B2").unwrap(), "=#REF!");
        let external = "=SUM([book]Gone!A1,'[book]Gone'!A1,[book]First:Gone!A1)";
        assert_eq!(r.formula(external).unwrap(), external);
        assert_eq!(
            r.formula("=SUM(DataTable[Amount])+DataTable").unwrap(),
            "=SUM(#REF!)+#REF!"
        );
        assert_eq!(
            r.formula("=SUM(DataTable[A']Gone!A1])").unwrap(),
            "=SUM(#REF!)"
        );
    }
}

#[cfg(test)]
mod scope_tests {
    use super::*;
    #[test]
    fn deleted_tables_obey_let_and_lambda_binding_scopes() {
        let r = References::deleting(&["Keep".into(), "Gone".into()], 1, &["DataTable".into()]);
        for (before, after) in [
            ("=LET(DataTable,1,DataTable)", "=LET(DataTable,1,DataTable)"),
            (
                "=LET(DataTable,DataTable,DataTable)",
                "=LET(DataTable,#REF!,DataTable)",
            ),
            (
                "=LET(x,DataTable,DataTable,2,DataTable+x)",
                "=LET(x,#REF!,DataTable,2,DataTable+x)",
            ),
            (
                "=LAMBDA(DataTable,DataTable+1)(3)+DataTable",
                "=LAMBDA(DataTable,DataTable+1)(3)+#REF!",
            ),
            (
                "=LAMBDA(x,SUM(DataTable[Amount])+x)",
                "=LAMBDA(x,SUM(#REF!)+x)",
            ),
            (
                "=LET(DataTable,1,SUM(DataTable[Amount])+DataTable)",
                "=LET(DataTable,1,SUM(#REF!)+DataTable)",
            ),
            (
                "=LET(DataTable,1,LET(x,DataTable,x))+DataTable",
                "=LET(DataTable,1,LET(x,DataTable,x))+#REF!",
            ),
            ("=LET(x,SUM(1,2),DataTable)", "=LET(x,SUM(1,2),#REF!)"),
            ("=LET(x,{1,2;3,4},DataTable)", "=LET(x,{1,2;3,4},#REF!)"),
            (
                "=_xlfn.LET(DataTable,1,DataTable)+DataTable",
                "=_xlfn.LET(DataTable,1,DataTable)+#REF!",
            ),
            ("=DataTable(1)+DataTable", "=DataTable(1)+#REF!"),
        ] {
            assert_eq!(r.formula(before).unwrap(), after, "{before}");
        }
        assert!(r.formula("=LET(DataTable,1)").is_err());
        assert!(r.formula("=LAMBDA(DataTable,DataTable").is_err());
    }
}
