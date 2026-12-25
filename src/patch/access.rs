// original source: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

use std::collections::{BTreeSet, HashSet};

use super::PatchError;
use super::pe::{PeImage, Reference, Section, find_references};

const EXPERIMENTS: [&str; 9] = [
    "2026-11-phoenix-app-access",
    "2026-12-phoenix-app-access",
    "2026-12-phoenix-app-access-desktop",
    "2027-01-phoenix-app-access",
    "2027-01-phoenix-app-access-desktop",
    "2027-02-phoenix-app-access",
    "2027-02-phoenix-app-access-desktop",
    "2027-03-phoenix-app-access",
    "2027-03-phoenix-app-access-desktop",
];

const RETURN_TRUE: [u8; 3] = [0xb0, 0x01, 0xc3];
const INT3: Option<u8> = Some(0xcc);

pub fn patch_access(exe: &mut [u8]) -> Result<usize, PatchError> {
    let offsets = find_functions(exe)?;
    for &offset in &offsets {
        exe[offset..offset + RETURN_TRUE.len()].copy_from_slice(&RETURN_TRUE);
    }
    Ok(offsets.len())
}

fn find_functions(exe: &[u8]) -> Result<BTreeSet<usize>, PatchError> {
    let image = PeImage::parse(exe)?;
    let code = image.code()?;
    let constants = image.constants()?;
    let mut offsets = BTreeSet::new();
    for experiment in EXPERIMENTS {
        let slots = experiment_slots(&image, &constants, experiment);
        for reference in find_references(&code, &slots) {
            offsets.insert(code.file_offset + function_offset(&image, &code, reference)? as usize);
        }
    }
    if offsets.is_empty() {
        return Err(PatchError::Unsupported("This version of Discord has changed and the patch doesn't recognize it."));
    }
    Ok(offsets)
}

fn words<'a>(section: &'a Section) -> impl Iterator<Item = (i64, i64)> + 'a {
    let first = (8 - section.address % 8) % 8;
    (first..section.len()).step_by(8).map_while(|offset| Some((offset, section.u64(offset)? as i64)))
}

fn experiment_slots(image: &PeImage, constants: &Section, name: &str) -> HashSet<i64> {
    let strings = constants.find(name);
    if strings.is_empty() {
        return HashSet::new();
    }
    let segments: Vec<&Section> =
        image.sections.iter().filter(|section| !section.executable && !section.data.is_empty()).collect();
    let image_end = segments.iter().map(|section| section.end()).fold(constants.end(), i64::max);

    let mut definitions = HashSet::new();
    for segment in &segments {
        for (offset, pointer) in words(segment) {
            if !strings.contains(&pointer) || segment.u64(offset + 8) != Some(name.len() as u64) {
                continue;
            }
            definitions.insert(segment.address + offset);
            for previous in [offset - 16, offset - 32] {
                let (Some(pointer), Some(length)) = (segment.u64(previous), segment.u64(previous + 8)) else {
                    break;
                };
                if !(1..=256).contains(&length) || !(constants.address..image_end).contains(&(pointer as i64)) {
                    break;
                }
                definitions.insert(segment.address + previous);
            }
        }
    }

    let mut slots = definitions.clone();
    for segment in &segments {
        slots.extend(
            words(segment)
                .filter(|(_, pointer)| definitions.contains(pointer))
                .map(|(offset, _)| segment.address + offset),
        );
    }
    slots
}

fn function_offset(image: &PeImage, code: &Section, reference: Reference) -> Result<i64, PatchError> {
    let size = RETURN_TRUE.len() as i64;
    match image.function(code, reference.range, size) {
        Ok(range) => return Ok(range.start - code.address),
        Err(PatchError::NoFunction) => {}
        Err(error) => return Err(error),
    }

    let first = reference.range.start - code.address;
    let last = reference.range.end - code.address;
    let mut begin = first;
    while begin > 0 && first - begin < 64 && code.byte(begin - 1) != INT3 {
        begin -= 1;
    }
    let mut end = last;
    while end < code.len() && end - last < 64 && code.byte(end) != INT3 {
        end += 1;
    }
    let bounded = (begin == 0 || code.byte(begin - 1) == INT3) && code.byte(end) == INT3;
    if bounded && end - begin >= size { Ok(begin) } else { Err(PatchError::NoFunction) }
}
