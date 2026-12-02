//! Read portable page settings from the public portion of a Windows DEVMODE.

pub(super) const PUBLIC_PREFIX_LEN: usize = 98;

pub(super) fn extend_public(data: &mut Vec<u8>, offset: usize, old_len: usize, new_len: usize) {
    // dmSize marks the start of the opaque driver data.
    data.splice(old_len..old_len, std::iter::repeat_n(0, new_len - old_len));
    data[offset + 4..offset + 6].copy_from_slice(&(new_len as u16).to_le_bytes());
}

pub(super) fn duplex_code(value: crate::model::PrintDuplex) -> i16 {
    use crate::model::PrintDuplex;
    match value {
        PrintDuplex::SingleSided => 1,
        PrintDuplex::LongEdge => 2,
        PrintDuplex::ShortEdge => 3,
    }
}

pub(super) struct DeviceMode<'a> {
    public: &'a [u8],
    offset: usize,
    fields: u32,
}

impl<'a> DeviceMode<'a> {
    pub(super) fn read(data: &'a [u8], total_size: usize) -> Option<Self> {
        // DEVMODEW and DEVMODEA differ in the width of their device-name field.
        [64, 32].into_iter().find_map(|offset| {
            let read = |at| {
                let bytes = data.get(offset + at..offset + at + 2)?;
                Some(u16::from_le_bytes(bytes.try_into().ok()?))
            };
            let version = read(0)?;
            let public_size = usize::from(read(4)?);
            let driver_size = usize::from(read(6)?);
            if !(0x0300..=0x04ff).contains(&version)
                || public_size < offset + 12
                || public_size + driver_size != total_size
            {
                return None;
            }
            Some(Self {
                public: &data[..data.len().min(public_size)],
                offset,
                fields: u32::from_le_bytes(data.get(offset + 8..offset + 12)?.try_into().ok()?),
            })
        })
    }

    fn word(&self, relative: usize) -> Option<u16> {
        let at = self.offset + relative;
        Some(u16::from_le_bytes(
            self.public.get(at..at + 2)?.try_into().ok()?,
        ))
    }

    pub(super) fn landscape(&self) -> Option<bool> {
        if self.fields & 0x0001 == 0 {
            return None;
        }
        match self.word(12)? {
            1 => Some(false),
            2 => Some(true),
            _ => None,
        }
    }

    pub(super) fn paper_code(&self) -> Option<u16> {
        if self.fields & 0x0002 == 0 {
            return None;
        }
        // dmPaperSize is a signed short. Preserve zero for custom dimensions.
        self.word(14).filter(|&code| code <= i16::MAX as u16)
    }

    pub(super) fn resolution(&self) -> [Option<u32>; 2] {
        // DM_PRINTQUALITY and DM_YRESOLUTION. Negative quality presets
        // describe a driver mode rather than a numeric resolution.
        [(0x0000_0400, 26), (0x0000_2000, 32)].map(|(flag, offset)| {
            if self.fields & flag == 0 {
                return None;
            }
            let value = self.word(offset)? as i16;
            (value > 0).then_some(value as u32)
        })
    }

    pub(super) fn default_resolution(&self, data: &[u8], clear: [bool; 2]) -> Vec<u8> {
        let mut result = data.to_vec();
        let mut fields = self.fields;
        for (clear, flag) in clear.into_iter().zip([0x0000_0400, 0x0000_2000]) {
            if clear {
                fields &= !flag;
            }
        }
        result[self.offset + 8..self.offset + 12].copy_from_slice(&fields.to_le_bytes());
        result
    }

    pub(super) fn duplex(&self) -> Option<crate::model::PrintDuplex> {
        use crate::model::PrintDuplex;
        if self.fields & 0x1000 == 0 {
            return None;
        }
        match self.word(30)? {
            1 => Some(PrintDuplex::SingleSided),
            2 => Some(PrintDuplex::LongEdge),
            3 => Some(PrintDuplex::ShortEdge),
            _ => None,
        }
    }

    pub(super) fn paper_source(&self) -> Option<i16> {
        // DM_DEFAULTSOURCE and signed dmDefaultSource.
        if self.fields & 0x0200 == 0 {
            return None;
        }
        let source = self.word(24)? as i16;
        (source > 0).then_some(source)
    }

    pub(super) fn with_feed_settings<'b>(
        &self,
        data: &'b [u8],
        source: Option<i16>,
        duplex: Option<crate::model::PrintDuplex>,
    ) -> Option<std::borrow::Cow<'b, [u8]>> {
        let changes = [
            (self.paper_source() != source, 0x0200, 24, source),
            (self.duplex() != duplex, 0x1000, 30, duplex.map(duplex_code)),
        ];
        if changes.iter().all(|(changed, ..)| !changed) {
            return Some(data.into());
        }
        let mut result = data.to_vec();
        let mut fields = self.fields;
        let mut public_len = self.public.len();
        for (_, flag, offset, value) in changes.into_iter().filter(|(changed, ..)| *changed) {
            if let Some(value) = value {
                let at = self.offset + offset;
                if value <= 0 {
                    return None;
                }
                if at + 2 > public_len {
                    extend_public(&mut result, self.offset, public_len, at + 2);
                    public_len = at + 2;
                }
                result[at..at + 2].copy_from_slice(&value.to_le_bytes());
                fields |= flag;
            } else {
                fields &= !flag;
            }
        }
        result[self.offset + 8..self.offset + 12].copy_from_slice(&fields.to_le_bytes());
        Some(result.into())
    }

    pub(super) fn copies(&self) -> Option<u16> {
        // DM_COPIES and signed dmCopies.
        if self.fields & 0x0000_0100 == 0 {
            return None;
        }
        let copies = self.word(22)?;
        (1..=i16::MAX as u16).contains(&copies).then_some(copies)
    }

    pub(super) fn dimensions(&self) -> Option<[f32; 2]> {
        let overrides = self.fields & 0x000c;
        if overrides == 0 {
            return None;
        }
        let stock = (overrides != 0x000c)
            .then(|| crate::paper::dimensions_for_code(u32::from(self.paper_code()?)))
            .flatten();
        let dimension = |flag, offset, axis| {
            if overrides & flag != 0 {
                Some(f32::from(self.word(offset)? as i16) * 72. / 254.)
            } else {
                stock.map(|size| size[axis])
            }
        };
        let dimensions = [dimension(0x0008, 18, 0)?, dimension(0x0004, 16, 1)?];
        crate::paper::valid(dimensions).then_some(dimensions)
    }
    pub(super) fn paper_fields(&self) -> Option<(usize, [f32; 2])> {
        Some((self.offset + 16, self.dimensions()?))
    }

    pub(super) fn public_layout(&self) -> (usize, usize, u32) {
        (self.offset, self.public.len(), self.fields)
    }
}
