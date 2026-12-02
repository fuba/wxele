use std::ops::Range;
type Change = (Range<usize>, Range<usize>);
/// Bounded Myers diff. Keep unchanged Unicode scalars in their original runs;
/// callers retain protected field/object anchors if this budget is exhausted.
pub(super) fn changes(before: &str, after: &str) -> Option<Vec<Change>> {
    let (old, new) = super::atoms::diff(before, after);
    let a = before[old.clone()].chars().collect::<Vec<_>>();
    let b = after[new.clone()].chars().collect::<Vec<_>>();
    if a.is_empty() || b.is_empty() {
        return Some(if old.is_empty() && new.is_empty() {
            vec![]
        } else {
            vec![(old, new)]
        });
    }
    let limit = (a.len() + b.len()).min(128);
    let offset = limit as isize + 1;
    let mut v = vec![0_isize; 2 * limit + 3];
    let mut trace = Vec::new();
    let mut budget = 1_000_000_usize;
    let mut distance = None;
    'search: for d in 0..=limit {
        for k in (-(d as isize)..=d as isize).step_by(2) {
            let slot = (offset + k) as usize;
            let mut x = if k == -(d as isize) || (k != d as isize && v[slot - 1] < v[slot + 1]) {
                v[slot + 1]
            } else {
                v[slot - 1] + 1
            };
            let mut y = x - k;
            while x < a.len() as isize && y < b.len() as isize && a[x as usize] == b[y as usize] {
                budget = budget.checked_sub(1)?;
                x += 1;
                y += 1;
            }
            v[slot] = x;
            if x >= a.len() as isize && y >= b.len() as isize {
                trace.push(v.clone());
                distance = Some(d);
                break 'search;
            }
        }
        trace.push(v.clone());
    }
    let distance = distance?;
    let (mut x, mut y) = (a.len() as isize, b.len() as isize);
    let mut matches = Vec::new();
    for d in (1..=distance).rev() {
        let prev = &trace[d - 1];
        let k = x - y;
        let slot = (offset + k) as usize;
        let previous = if k == -(d as isize) || (k != d as isize && prev[slot - 1] < prev[slot + 1])
        {
            k + 1
        } else {
            k - 1
        };
        let px = prev[(offset + previous) as usize];
        let py = px - previous;
        while x > px && y > py {
            x -= 1;
            y -= 1;
            matches.push((x as usize, y as usize));
        }
        x = px;
        y = py;
    }
    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        matches.push((x as usize, y as usize));
    }
    matches.reverse();
    let offsets = |text: &str, start: usize| {
        text.char_indices()
            .map(|(i, _)| i + start)
            .chain(std::iter::once(text.len() + start))
            .collect::<Vec<_>>()
    };
    let aa = offsets(&before[old.clone()], old.start);
    let bb = offsets(&after[new.clone()], new.start);
    let (mut ai, mut bi) = (0, 0);
    let mut output = Vec::new();
    for (i, j) in matches {
        if i > ai || j > bi {
            output.push((aa[ai]..aa[i], bb[bi]..bb[j]));
        }
        ai = i + 1;
        bi = j + 1;
    }
    if ai < a.len() || bi < b.len() {
        output.push((aa[ai]..aa[a.len()], bb[bi]..bb[b.len()]));
    }
    Some(output)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_diff_reconstructs_multiple_edits_and_has_a_bounded_fallback() {
        for (a, b) in [
            ("", "日本"),
            ("é🦀前中後", "é新🦀前中末後!"),
            ("ABC", "AC"),
            ("AB", "BA"),
            ("Tiếng Việt", "Tiê\u{301}ng Việt"),
            ("same", "same"),
        ] {
            let mut value = a.to_owned();
            let changes = changes(a, b).unwrap();
            for (old, new) in changes.into_iter().rev() {
                value.replace_range(old, &b[new]);
            }
            assert_eq!(value, b);
        }
        let mut values = vec![String::new()];
        let mut level = vec![String::new()];
        for _ in 0..3 {
            level = level
                .iter()
                .flat_map(|s| ['A', 'é', '🦀'].map(|c| format!("{s}{c}")))
                .collect();
            values.extend(level.clone());
        }
        for a in &values {
            for b in &values {
                let mut result = a.clone();
                for (old, new) in changes(a, b).unwrap().into_iter().rev() {
                    result.replace_range(old, &b[new]);
                }
                assert_eq!(&result, b);
            }
        }
        assert!(changes(&"A".repeat(1000), &"B".repeat(1000)).is_none());
    }
}
