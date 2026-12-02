use crate::Result;

const BUILTIN_FORMAT_RECORD_IDS: [u16; 8] = [5, 6, 7, 8, 41, 42, 43, 44];
const FIRST_CUSTOM_ID: u16 = 164;
const MAX_FORMAT_RECORDS: usize = 218;
pub(super) fn read(b: &[u8]) -> Result<(u16, String)> {
    if b.len() < 5 {
        return Err("xls FORMATレコードが短すぎます".into());
    }
    let id = u16::from_le_bytes([b[0], b[1]]);
    let count = u16::from_le_bytes([b[2], b[3]]) as usize;
    if !(1..=255).contains(&count) || b[4] & !1 != 0 {
        return Err("xls 表示形式の文字数/フラグが不正です".into());
    }
    let wide = b[4] & 1 != 0;
    let text = b
        .get(5..5 + count * if wide { 2 } else { 1 })
        .ok_or("xls 表示形式文字列が切れています")?;
    let text = if wide {
        String::from_utf16_lossy(
            &text
                .chunks_exact(2)
                .map(|u| u16::from_le_bytes([u[0], u[1]]))
                .collect::<Vec<_>>(),
        )
    } else {
        text.iter().map(|b| char::from(*b)).collect()
    };
    Ok((id, text))
}
#[derive(Default)]
pub(super) struct Writer {
    values: Vec<String>,
    indices: std::collections::BTreeMap<String, u16>,
}
impl Writer {
    pub(super) fn intern(&mut self, format: &str) -> Result<u16> {
        if format.eq_ignore_ascii_case("General") {
            return Ok(0);
        }
        // Reuse only stable numeric/text codes and the built-ins we write explicitly.
        if let Some(id) = (1..=13)
            .chain(BUILTIN_FORMAT_RECORD_IDS[4..].iter().copied())
            .chain([48, 49])
            .find(|&id| crate::number_format::builtin(u32::from(id)) == format)
        {
            return Ok(id);
        }
        if let Some(id) = self.indices.get(format) {
            return Ok(*id);
        }
        let len = format.encode_utf16().count();
        if !(1..=255).contains(&len) {
            return Err("xls 表示形式はUTF-16で1〜255文字です".into());
        }
        crate::number_format::validate(format)?;
        if self.values.len() >= MAX_FORMAT_RECORDS - BUILTIN_FORMAT_RECORD_IDS.len() {
            return Err("xls 独自表示形式が多すぎます".into());
        }
        let id = FIRST_CUSTOM_ID + self.values.len() as u16;
        self.values.push(format.into());
        self.indices.insert(format.into(), id);
        Ok(id)
    }
    pub(super) fn write(&self, out: &mut Vec<u8>) {
        let builtin = BUILTIN_FORMAT_RECORD_IDS
            .into_iter()
            .map(|id| (id, crate::number_format::builtin(u32::from(id))));
        let custom = self
            .values
            .iter()
            .enumerate()
            .map(|(index, format)| (FIRST_CUSTOM_ID + index as u16, format.as_str()));
        for (id, format) in builtin.chain(custom) {
            let units: Vec<_> = format.encode_utf16().collect();
            let payload_size = 5 + units.len() * 2;
            out.extend(0x41eu16.to_le_bytes());
            out.extend((payload_size as u16).to_le_bytes());
            out.extend(id.to_le_bytes());
            out.extend((units.len() as u16).to_le_bytes());
            out.push(1);
            for unit in units {
                out.extend(unit.to_le_bytes());
            }
        }
    }
}

pub(super) fn color_indices(format: &str) -> Vec<usize> {
    let mut chars = format.chars();
    let mut quoted = false;
    let mut indices = vec![];
    while let Some(c) = chars.next() {
        match c {
            '\\' | '_' | '*' => {
                chars.next();
            }
            '"' => quoted = !quoted,
            '[' if !quoted => {
                let token: String = chars.by_ref().take_while(|c| *c != ']').collect();
                if let Some(n) = token
                    .to_ascii_lowercase()
                    .strip_prefix("color")
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|n| (1..=56).contains(n))
                {
                    indices.push(n - 1);
                }
            }
            _ => {}
        }
    }
    indices.sort_unstable();
    indices.dedup();
    indices
}

#[test]
fn writes_currency_and_accounting_formats_before_workbook_specific_formats() {
    let mut writer = Writer::default();
    for id in BUILTIN_FORMAT_RECORD_IDS {
        assert_eq!(
            writer
                .intern(crate::number_format::builtin(u32::from(id)))
                .unwrap(),
            id
        );
    }
    let custom = r##""¥"#,##0.00"##;
    assert_eq!(writer.intern(custom).unwrap(), FIRST_CUSTOM_ID);
    assert_eq!(writer.intern(custom).unwrap(), FIRST_CUSTOM_ID);

    let mut bytes = Vec::new();
    writer.write(&mut bytes);
    let mut remaining = bytes.as_slice();
    for id in BUILTIN_FORMAT_RECORD_IDS
        .into_iter()
        .chain([FIRST_CUSTOM_ID])
    {
        assert_eq!(&remaining[..2], &0x41eu16.to_le_bytes());
        let length = u16::from_le_bytes([remaining[2], remaining[3]]) as usize;
        let (encoded_id, code) = read(&remaining[4..4 + length]).unwrap();
        assert_eq!(encoded_id, id);
        assert_eq!(
            code,
            if id == FIRST_CUSTOM_ID {
                custom
            } else {
                crate::number_format::builtin(u32::from(id))
            }
        );
        remaining = &remaining[4 + length..];
    }
    assert!(remaining.is_empty());
}

#[test]
fn implicit_number_formats_do_not_consume_custom_format_records() {
    let mut writer = Writer::default();
    for id in [1, 2, 3, 4, 9, 10, 11, 12, 13, 48, 49] {
        let format = crate::number_format::builtin(u32::from(id));
        assert_eq!(writer.intern(format).unwrap(), id);
    }
    let fixed_date = crate::number_format::builtin(14);
    assert_eq!(writer.intern(fixed_date).unwrap(), FIRST_CUSTOM_ID);
    for n in 1..MAX_FORMAT_RECORDS - BUILTIN_FORMAT_RECORD_IDS.len() {
        assert_eq!(
            writer.intern(&format!(r#"0" item {n}""#)).unwrap(),
            FIRST_CUSTOM_ID + n as u16
        );
    }
    assert_eq!(writer.intern("0.00%").unwrap(), 10);
    assert_eq!(writer.intern(fixed_date).unwrap(), FIRST_CUSTOM_ID);
    assert!(writer.intern(r#"0" new item""#).is_err());
}
