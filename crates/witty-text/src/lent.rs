//! Letters that a book lends for as long as it is open. Every [`Text`](crate::Text) takes them in, so what is measured
//! and what is painted have the same ones. The bytes are anybody's: they are looked through before they are taken.

use std::io::Read as _;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use parley::FontContext;
use parley::fontique::{Blob, Collection, CollectionOptions};
use skrifa::outline::{DrawSettings, pen::NullPen};
use skrifa::raw::TableProvider as _;
use skrifa::{FontRef, GlyphId, MetadataProvider as _, instance::LocationRef, instance::Size};

use crate::{Face, register};

/// The most bytes of one font, also when it is unpacked.
const MOST: usize = 4 << 20;

static LENT: Mutex<Vec<(u32, Vec<Face>)>> = Mutex::new(Vec::new());
static NUMBER: AtomicU32 = AtomicU32::new(1);
/// Goes up with every change of what is lent.
static STATE: AtomicU64 = AtomicU64::new(0);

fn all() -> MutexGuard<'static, Vec<(u32, Vec<Face>)>> {
    LENT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A family of letters that is lent. Dropping it takes it back.
#[derive(Debug)]
pub struct Lent(u32);

impl Lent {
    /// The number for [`Family::Book`](witty_scene::Family::Book). No other family ever has it.
    pub fn id(&self) -> u32 {
        self.0
    }
}

impl Drop for Lent {
    fn drop(&mut self) {
        all().retain(|(id, _)| *id != self.0);
        STATE.fetch_add(1, Ordering::Release);
    }
}

/// Lends the faces of one family. Their own family names don't count: the family gets a private one, so the letters of
/// two books never mix. A face that isn't a font [`font_file`] takes is left out; `None` when none is left.
pub fn lend(faces: Vec<Face>) -> Option<Lent> {
    let mut trial = Collection::new(CollectionOptions { shared: false, system_fonts: false });
    let good: Vec<Face> = faces
        .into_iter()
        .filter_map(|face| {
            // One that is whole as it is isn't copied.
            let as_it_is = face.data.len() <= MOST && usable(&face.data);
            let data = if as_it_is { face.data.clone() } else { Arc::new(font_file(&face.data)?) };
            let taken = !trial.register_fonts(Blob::new(data.clone()), None).is_empty();
            taken.then_some(Face { data, ..face })
        })
        .collect();
    if good.is_empty() {
        return None;
    }
    let id = NUMBER.fetch_add(1, Ordering::Relaxed);
    all().push((id, good));
    STATE.fetch_add(1, Ordering::Release);
    Some(Lent(id))
}

pub(crate) fn state() -> u64 {
    STATE.load(Ordering::Acquire)
}

pub(crate) fn name(id: u32) -> String {
    format!("Witty Lent {id}")
}

/// Adds what is lent, and answers which state that was.
pub(crate) fn add(fonts: &mut FontContext) -> u64 {
    let state = state();
    for (id, faces) in all().iter() {
        let family = name(*id);
        for face in faces {
            register(fonts, &family, face);
        }
    }
    state
}

/// A book's font file as TrueType or OpenType: as it is, or unpacked from WOFF. `None` for anything else: another kind
/// (WOFF2, a collection), a file over 4 MB, one that is cut short or lacks a table it needs, one with a letter whose
/// shape can't be drawn, one with coloured or bitmap letters, which would have pictures to decode, and one with CFF2 shapes.
pub fn font_file(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() > MOST {
        return None;
    }
    let data = if bytes.starts_with(b"wOFF") { unwoff(bytes)? } else { bytes.to_vec() };
    usable(&data).then_some(data)
}

fn usable(data: &[u8]) -> bool {
    sound(data) && drawable(data)
}

/// Whether the shape of every letter can be drawn. The painter counts on it: one that can't be would stop the app.
fn drawable(data: &[u8]) -> bool {
    let Ok(font) = FontRef::from_index(data, 0) else { return false };
    let shapes = font.outline_glyphs();
    let count = font.maxp().map_or(0, |table| u32::from(table.num_glyphs()));
    (0..count).filter_map(|id| shapes.get(GlyphId::new(id))).all(|shape| {
        let settings = DrawSettings::unhinted(Size::new(16.0), LocationRef::default());
        shape.draw(settings, &mut NullPen).is_ok()
    })
}

fn short(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn long(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// Whether the tables are all inside the file and the ones letters need are there.
fn sound(data: &[u8]) -> bool {
    let kind = data.get(..4);
    if !matches!(kind, Some([0, 1, 0, 0] | b"OTTO" | b"true")) {
        return false;
    }
    let Some(count) = short(data, 4).filter(|n| (1..=64).contains(n)) else { return false };
    let mut tables: Vec<(&[u8], usize, usize)> = Vec::new();
    for i in 0..usize::from(count) {
        let at = 12 + i * 16;
        let (Some(tag), Some(from), Some(length)) = (data.get(at..at + 4), long(data, at + 8), long(data, at + 12))
        else {
            return false;
        };
        let (from, length) = (from as usize, length as usize);
        if from.checked_add(length).is_none_or(|end| end > data.len()) {
            return false;
        }
        tables.push((tag, from, length));
    }
    let has = |tag: &[u8; 4]| tables.iter().any(|table| table.0 == tag);
    // Coloured and bitmap letters, and shapes that change with the weight in a way that can't be tried beforehand.
    let refused = [b"COLR", b"CBDT", b"CBLC", b"sbix", b"SVG ", b"EBDT", b"EBLC", b"bdat", b"CFF2"];
    let needed = [b"head", b"hhea", b"hmtx", b"maxp", b"cmap"];
    let drawn = has(b"glyf") && has(b"loca") || has(b"CFF ");
    let units = tables
        .iter()
        .find(|table| table.0 == b"head")
        .filter(|table| table.2 >= 54)
        .and_then(|table| short(data, table.1 + 18));
    needed.iter().all(|tag| has(tag))
        && drawn
        && !refused.iter().any(|tag| has(tag))
        && units.is_some_and(|units| (16..=16_384).contains(&units))
}

/// The font inside a WOFF file: each table of it is as it was, or deflated.
fn unwoff(woff: &[u8]) -> Option<Vec<u8>> {
    let count = usize::from(short(woff, 12).filter(|n| (1..=64).contains(n))?);
    let mut tables = Vec::with_capacity(count);
    let mut whole = 12 + count * 16;
    for i in 0..count {
        let at = 44 + i * 20;
        let tag = woff.get(at..at + 4)?;
        let (from, packed, size) =
            (long(woff, at + 4)? as usize, long(woff, at + 8)? as usize, long(woff, at + 12)? as usize);
        whole = whole.checked_add(size.checked_next_multiple_of(4)?)?;
        if whole > MOST || packed > size {
            return None;
        }
        tables.push((tag, woff.get(from..from.checked_add(packed)?)?, size));
    }
    tables.sort_by_key(|table| table.0);
    let mut out = Vec::with_capacity(whole);
    out.extend_from_slice(woff.get(4..8)?);
    out.extend_from_slice(&u16::try_from(count).ok()?.to_be_bytes());
    // The search hints of the header aren't read by what reads these fonts.
    out.extend_from_slice(&[0; 6]);
    out.resize(12 + count * 16, 0);
    for (i, (tag, packed, size)) in tables.into_iter().enumerate() {
        let from = out.len();
        if packed.len() == size {
            out.extend_from_slice(packed);
        } else {
            flate2::read::ZlibDecoder::new(packed).take(size as u64 + 1).read_to_end(&mut out).ok()?;
            if out.len() - from != size {
                return None;
            }
        }
        let record = 12 + i * 16;
        out[record..record + 4].copy_from_slice(tag);
        out[record + 8..record + 12].copy_from_slice(&u32::try_from(from).ok()?.to_be_bytes());
        out[record + 12..record + 16].copy_from_slice(&u32::try_from(size).ok()?.to_be_bytes());
        out.resize(out.len().next_multiple_of(4), 0);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use witty_scene::{Family, Rgba, TextMeasure, TextStyle};

    use super::*;
    use crate::Text;

    const MONO: &[u8] = witty_screens_assets::MONO;

    fn face(data: &[u8]) -> Face {
        Face { family: "As the book says".into(), weight: None, italic: false, data: Arc::new(data.to_vec()) }
    }

    fn woff(sfnt: &[u8]) -> Vec<u8> {
        let count = usize::from(short(sfnt, 4).unwrap());
        let mut head = [b"wOFF".as_slice(), &sfnt[..4], &[0; 4], &sfnt[4..6]].concat();
        head.resize(44, 0);
        let (mut records, mut body) = (Vec::new(), Vec::new());
        for i in 0..count {
            let at = 12 + i * 16;
            let (from, size) = (long(sfnt, at + 8).unwrap() as usize, long(sfnt, at + 12).unwrap() as usize);
            let mut deflater = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            deflater.write_all(&sfnt[from..from + size]).unwrap();
            let mut packed = deflater.finish().unwrap();
            if packed.len() >= size {
                packed = sfnt[from..from + size].to_vec();
            }
            records.extend_from_slice(&sfnt[at..at + 4]);
            for n in [44 + count * 20 + body.len(), packed.len(), size, 0] {
                records.extend_from_slice(&(n as u32).to_be_bytes());
            }
            body.extend(packed);
        }
        [head, records, body].concat()
    }

    #[test]
    fn a_lent_family_is_set_in_its_letters_until_it_is_given_back() {
        let mut text = Text::default();
        let style = |family| TextStyle { family, ..TextStyle::new(16.0, Rgba([255; 4])) };
        let wide = |text: &mut Text, words: &str, family| text.measure(words, &style(family), 1000.0).width;
        let serif = wide(&mut text, "Illuminating", Family::Serif);
        let mono = wide(&mut text, "Illuminating", Family::Mono);
        let lent = lend(vec![face(MONO), face(b"no font")]).unwrap();
        let other = lend(vec![face(witty_screens_assets::INTER)]).unwrap();
        let its = Family::Book(lent.id());
        assert_eq!(wide(&mut text, "Illuminating", its), mono);
        assert_ne!(wide(&mut text, "Illuminating", Family::Book(other.id())), mono, "each has its own");
        // A letter it lacks comes from the app's own.
        let arrows = "\u{2654}\u{2655}";
        assert!(wide(&mut text, arrows, its) > 0.0);
        drop(lent);
        assert_eq!(wide(&mut text, "Illuminating", its), serif);
        assert!(lend(vec![face(b"no font")]).is_none());
    }

    #[test]
    fn woff_is_unpacked_and_what_is_no_font_is_not_taken() {
        let packed = woff(MONO);
        let plain = font_file(&packed).expect("a WOFF file");
        assert!(lend(vec![face(&packed)]).is_some() && plain.len() >= MONO.len() / 2);
        assert!(font_file(b"wOF2 and the rest").is_none());
        assert!(font_file(b"ttcf\0\x01\0\0").is_none());
        assert!(font_file(&vec![0; MOST + 1]).is_none());
        for length in [0, 3, 11, 12, 100, MONO.len() / 2, MONO.len() - 100] {
            assert!(font_file(&MONO[..length]).is_none(), "cut at {length}");
            assert!(font_file(&packed[..length.min(packed.len() / 2)]).is_none(), "packed, cut at {length}");
        }
    }

    #[test]
    fn made_up_bytes_never_stop_it() {
        let mut seed = 0x9e37_79b9_u64;
        let mut next = move |most: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % most as u64) as usize
        };
        let mut text = Text::default();
        let packed = woff(MONO);
        let tables = 12 + usize::from(short(MONO, 4).unwrap()) * 16;
        let mut taken = 0;
        for round in 0..400 {
            let mut bytes = match round % 4 {
                0 => (0..next(4000)).map(|_| next(256) as u8).collect(),
                1 => packed.clone(),
                _ => MONO.to_vec(),
            };
            if round % 4 == 0 && round % 8 == 0 && bytes.len() > 4 {
                bytes[..4].copy_from_slice(&[0, 1, 0, 0]);
            }
            for _ in 0..1 + next(if round % 4 == 3 { 2000 } else { 20 }) {
                if bytes.len() > tables {
                    let at = tables + next(bytes.len() - tables);
                    bytes[at] = next(256) as u8;
                }
            }
            let Some(lent) = lend(vec![face(&bytes)]) else { continue };
            taken += 1;
            let style = TextStyle { family: Family::Book(lent.id()), ..TextStyle::new(16.0, Rgba([255; 4])) };
            text.measure("Office affinity 123 שלום مرحبا e\u{301}", &style, 120.0);
        }
        assert!(taken > 20, "{taken}: some with damage are taken, and shaped");
    }
}
