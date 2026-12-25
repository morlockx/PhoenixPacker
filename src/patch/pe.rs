// original source: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

use std::collections::HashSet;

use super::PatchError;

#[derive(Clone, Copy)]
pub struct Section<'a> {
    name: &'a [u8],
    pub address: i64,
    pub file_offset: usize,
    pub data: &'a [u8],
    pub executable: bool,
}

impl<'a> Section<'a> {
    pub fn len(&self) -> i64 {
        self.data.len() as i64
    }

    pub fn end(&self) -> i64 {
        self.address + self.len()
    }

    fn slice(&self, offset: i64, len: usize) -> Option<&'a [u8]> {
        let start = usize::try_from(offset).ok()?;
        self.data.get(start..start.checked_add(len)?)
    }

    fn array<const N: usize>(&self, offset: i64) -> Option<[u8; N]> {
        self.slice(offset, N)?.try_into().ok()
    }

    pub fn byte(&self, offset: i64) -> Option<u8> {
        self.array::<1>(offset).map(|[byte]| byte)
    }

    pub fn i32(&self, offset: i64) -> Option<i32> {
        self.array(offset).map(i32::from_le_bytes)
    }

    pub fn u64(&self, offset: i64) -> Option<u64> {
        self.array(offset).map(u64::from_le_bytes)
    }

    fn u32(&self, offset: i64) -> Result<u32, PatchError> {
        self.array(offset).map(u32::from_le_bytes).ok_or(PatchError::Invalid("Read outside the executable."))
    }

    pub fn matches(&self, offset: i64, expected: &[u8]) -> bool {
        self.slice(offset, expected.len()) == Some(expected)
    }

    pub fn find(&self, text: &str) -> HashSet<i64> {
        self.data
            .windows(text.len())
            .enumerate()
            .filter(|(_, window)| *window == text.as_bytes())
            .map(|(offset, _)| self.address + offset as i64)
            .collect()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Range {
    pub start: i64,
    pub end: i64,
}

#[derive(Clone, Copy, Debug)]
pub struct Reference {
    pub range: Range,
    pub target: i64,
}

pub struct PeImage<'a> {
    pub sections: Vec<Section<'a>>,
    base: i64,
    exception_rva: u32,
    exception_size: u32,
}

impl<'a> PeImage<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, PatchError> {
        let file = Section { name: b"", address: 0, file_offset: 0, data: bytes, executable: false };
        if !file.matches(0, b"MZ") {
            return Err(PatchError::Invalid("Not a Windows executable."));
        }
        let header = i64::from(file.u32(0x3c)?);
        let optional = header + 24;
        if !file.matches(header, b"PE\0\0\x64\x86") || !file.matches(optional, &[0x0b, 0x02]) {
            return Err(PatchError::Invalid("Not an x64 executable."));
        }
        let base = file
            .u64(optional + 24)
            .and_then(|base| i64::try_from(base).ok())
            .filter(|base| *base < 1 << 47)
            .ok_or(PatchError::Invalid("Invalid image base."))?;

        let count = file.u32(header + 4)? >> 16;
        let table = optional + i64::from(file.u32(header + 20)? & 0xffff);
        let sections = (0..i64::from(count))
            .map(|index| {
                let entry = table + index * 40;
                let name = file.slice(entry, 8).ok_or(PatchError::Invalid("Invalid section table."))?;
                let len = file.u32(entry + 8)?.min(file.u32(entry + 16)?) as usize;
                let offset = file.u32(entry + 20)?;
                Ok(Section {
                    name: name.split(|byte| *byte == 0).next().unwrap_or_default(),
                    address: base + i64::from(file.u32(entry + 12)?),
                    file_offset: offset as usize,
                    data: file
                        .slice(i64::from(offset), len)
                        .ok_or(PatchError::Invalid("Section outside the executable."))?,
                    executable: file.u32(entry + 36)? & 0x2000_0000 != 0,
                })
            })
            .collect::<Result<_, PatchError>>()?;

        Ok(Self {
            sections,
            base,
            exception_rva: file.u32(optional + 112 + 3 * 8)?,
            exception_size: file.u32(optional + 112 + 3 * 8 + 4)?,
        })
    }

    fn section(&self, name: &str) -> Option<Section<'a>> {
        let section = self.sections.iter().find(|section| section.name == name.as_bytes())?;
        (!section.data.is_empty()).then_some(*section)
    }

    pub fn code(&self) -> Result<Section<'a>, PatchError> {
        self.section(".text").filter(|section| section.executable).ok_or(PatchError::Invalid("Missing .text section."))
    }

    pub fn constants(&self) -> Result<Section<'a>, PatchError> {
        self.section(".rdata").ok_or(PatchError::Invalid("Missing .rdata section."))
    }

    fn mapped(&self, rva: i64, len: usize) -> Result<Section<'a>, PatchError> {
        let address = self.base + rva;
        self.sections
            .iter()
            .find_map(|section| {
                let data = section.slice(address - section.address, len)?;
                Some(Section { address, data, ..*section })
            })
            .ok_or(PatchError::Invalid("Data outside its section."))
    }

    pub fn function(&self, code: &Section, reference: Range, patch_size: i64) -> Result<Range, PatchError> {
        let table = self.mapped(i64::from(self.exception_rva), self.exception_size as usize)?;
        let rva = reference.start - self.base;
        let (mut low, mut high) = (0, i64::from(self.exception_size / 12));
        while low < high {
            let middle = (low + high) / 2;
            if i64::from(table.u32(middle * 12)?) <= rva {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        if low == 0 {
            return Err(PatchError::NoFunction);
        }

        let entry = (low - 1) * 12;
        let mut begin = i64::from(table.u32(entry)?);
        let mut end = i64::from(table.u32(entry + 4)?);
        if reference.end - self.base > end {
            return Err(PatchError::NoFunction);
        }

        let mut unwind = table.u32(entry + 8)?;
        let mut visited = HashSet::new();
        loop {
            if !visited.insert(unwind) {
                return Err(PatchError::Invalid("Cyclic unwind chain."));
            }
            let info = self.mapped(i64::from(unwind), 4)?;
            if info.data[0] >> 3 != 4 {
                break;
            }
            let codes = (i64::from(info.data[2]) + 1) & !1;
            let chained = self.mapped(i64::from(unwind) + 4 + codes * 2, 12)?;
            begin = i64::from(chained.u32(0)?);
            end = i64::from(chained.u32(4)?);
            unwind = chained.u32(8)?;
        }

        let range = Range { start: self.base + begin, end: self.base + end };
        if range.start < code.address || range.end > code.end() || begin + patch_size > end {
            return Err(PatchError::Invalid("Reference outside a patchable function."));
        }
        Ok(range)
    }
}

pub fn find_references(code: &Section, targets: &HashSet<i64>) -> Vec<Reference> {
    code.data
        .windows(7)
        .enumerate()
        .filter(|(_, bytes)| matches!(bytes[0], 0x48 | 0x4c) && matches!(bytes[1], 0x8b | 0x8d) && bytes[2] & 0xc7 == 5)
        .filter_map(|(offset, bytes)| {
            let start = code.address + offset as i64;
            let displacement = i32::from_le_bytes([bytes[3], bytes[4], bytes[5], bytes[6]]);
            let target = start + 7 + i64::from(displacement);
            targets.contains(&target).then_some(Reference { range: Range { start, end: start + 7 }, target })
        })
        .collect()
}
