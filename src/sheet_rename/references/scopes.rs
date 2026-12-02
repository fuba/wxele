//! Lexical bindings in LET/LAMBDA must not be mistaken for workbook tables.
use super::{Kind, Token};
use crate::Result;

fn name(s: &str) -> String {
    s.strip_prefix("_xlpm.").unwrap_or(s).to_lowercase()
}

pub(super) fn local(value: &str, ts: &[Token], target: usize) -> Result<bool> {
    let text = |i: usize| &value[ts[i].start..ts[i].end];
    for start in 0..target {
        if ts[start].kind != Kind::Atom || start + 1 >= ts.len() || text(start + 1) != "(" {
            continue;
        }
        let function = ts[start].text.to_ascii_uppercase();
        let function = function.strip_prefix("_XLFN.").unwrap_or(&function);
        if !matches!(function, "LET" | "LAMBDA") {
            continue;
        }
        let mut depth = 0usize;
        let mut begin = start + 2;
        let mut args = vec![];
        let mut end = None;
        for (i, _) in ts.iter().enumerate().skip(begin) {
            match text(i) {
                "(" | "{" => depth += 1,
                ")" if depth == 0 => {
                    args.push(begin..i);
                    end = Some(i);
                    break;
                }
                ")" | "}" => depth = depth.saturating_sub(1),
                "," if depth == 0 => {
                    args.push(begin..i);
                    begin = i + 1;
                }
                _ => {}
            }
        }
        let end = end.ok_or("LET/LAMBDAの引数が閉じていません")?;
        if target >= end {
            continue;
        }
        let valid = if function == "LET" {
            args.len() >= 3 && args.len() % 2 == 1
        } else {
            !args.is_empty()
        };
        if !valid {
            return Err("LET/LAMBDAの引数構成が不正です".into());
        }
        let step = if function == "LET" { 2 } else { 1 };
        for a in (0..args.len() - 1).step_by(step) {
            let binding = &args[a];
            if binding.len() != 1 || ts[binding.start].kind != Kind::Atom {
                return Err("LET/LAMBDAの変数名を解釈できません".into());
            }
            if binding.contains(&target) {
                return Ok(true);
            }
            let visible = if function == "LET" {
                args[a + 1].end
            } else {
                args.last().unwrap().start
            };
            if target >= visible && name(&ts[binding.start].text) == name(&ts[target].text) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
