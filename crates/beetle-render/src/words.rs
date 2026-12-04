//! Song word pictures of game discs (pop'n and IIDX): the big title, the small
//! title and the artist, drawn in the select list and the detail panel in
//! place of the text.
//!
//! A fixed grid of slots lives on a dedicated atlas page. Each slot holds one
//! song chart's three words as alpha coverage, so a word is one more tinted
//! quad, the same as a glyph. Slots are handed out least-recently-used
//! (`SlotLru`); the app fills them (`beetle-app/src/words.rs`) and this module
//! only does the slot bookkeeping.

use std::collections::HashMap;

use crate::canvas::{AtlasRegion, UiAtlas};
use crate::jacket::SlotLru;
use beetle_core::ChartId;

/// The largest word picture of each kind, in texels: a word is at most this
/// wide and this high (the box of its place in a slot).
pub const TITLE_BOX: (u32, u32) = (264, 44);
pub const SMALL_TITLE_BOX: (u32, u32) = (264, 24);
pub const ARTIST_BOX: (u32, u32) = (264, 32);
pub const GENRE_BOX: (u32, u32) = (264, 24);

/// Texels between the boxes within a slot.
const GAP: u32 = 2;
const SLOT_W: u32 = TITLE_BOX.0;
const SLOT_H: u32 = TITLE_BOX.1 + GAP + SMALL_TITLE_BOX.1 + GAP + ARTIST_BOX.1 + GAP + GENRE_BOX.1;
/// Gutter between slots, so bilinear sampling never reads the next word.
const PITCH_X: u32 = SLOT_W + 2;
const PITCH_Y: u32 = SLOT_H + 2;
const COLS: u32 = 6;
const ROWS: u32 = 15;
const SLOTS: usize = (COLS * ROWS) as usize;

/// Where one chart's words are in the atlas. `None` for a word the disc does
/// not have (or a size that does not fit).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WordRegions {
    pub title: Option<AtlasRegion>,
    pub small_title: Option<AtlasRegion>,
    pub artist: Option<AtlasRegion>,
    pub genre: Option<AtlasRegion>,
    /// `title` is a banner bar (pop'n music), drawn above the detail
    /// panel's text (`source_api::SongNames::banner`).
    pub banner: bool,
    /// The list rows draw `title` when there is no `small_title`.
    pub row_title: bool,
}

/// Slot bookkeeping for the word pictures.
pub struct WordAtlas {
    base: Option<AtlasRegion>,
    lru: SlotLru<ChartId>,
    /// Each resident chart's slot and what it holds.
    slots: HashMap<ChartId, (usize, WordRegions)>,
}

impl WordAtlas {
    /// Reserves the slot grid in `atlas`. Call once the skin is generated, like
    /// `JacketAtlas::new`; after an atlas rebuild, make a new one.
    pub fn new(atlas: &mut UiAtlas) -> Self {
        Self {
            base: atlas.alloc_dedicated(COLS * PITCH_X, ROWS * PITCH_Y),
            lru: SlotLru::new(SLOTS),
            slots: HashMap::new(),
        }
    }

    /// Whether `id`'s words are resident.
    pub fn contains(&self, id: ChartId) -> bool {
        self.slots.contains_key(&id)
    }

    /// The resident words of `id`.
    pub fn get(&self, id: ChartId) -> Option<WordRegions> {
        self.slots.get(&id).map(|&(_, regions)| regions)
    }

    /// Writes `id`'s words into its slot (taking the least recently used slot
    /// when it has none). A word is its width, its height and its coverage
    /// bytes (one a texel), at most its box's size; a word that does not fit is
    /// left out. Returns `false` when the grid is not reserved.
    pub fn insert(
        &mut self,
        atlas: &mut UiAtlas,
        id: ChartId,
        title: Option<Word>,
        small_title: Option<Word>,
        artist: Option<Word>,
        genre: Option<Word>,
        banner: bool,
        row_title: bool,
    ) -> bool {
        let Some(base) = self.base else {
            return false;
        };
        let slot = match self.lru.get(&id) {
            Some(slot) => slot,
            None => {
                let (slot, evicted) = self.lru.insert(id);
                if let Some(old) = evicted {
                    self.slots.remove(&old);
                }
                slot
            }
        };
        let (x, y) = (
            base.x as u32 + (slot as u32 % COLS) * PITCH_X,
            base.y as u32 + (slot as u32 / COLS) * PITCH_Y,
        );
        let small_y = y + TITLE_BOX.1 + GAP;
        let artist_y = small_y + SMALL_TITLE_BOX.1 + GAP;
        let title_region = title
            .filter(|w| fits(*w, TITLE_BOX))
            .map(|w| region(atlas, base, x, y, w, TITLE_BOX));
        let small_region = small_title
            .filter(|w| fits(*w, SMALL_TITLE_BOX))
            .map(|w| region(atlas, base, x, small_y, w, SMALL_TITLE_BOX));
        let artist_region = artist
            .filter(|w| fits(*w, ARTIST_BOX))
            .map(|w| region(atlas, base, x, artist_y, w, ARTIST_BOX));
        let genre_region = genre
            .filter(|w| fits(*w, GENRE_BOX))
            .map(|w| region(atlas, base, x, artist_y + ARTIST_BOX.1 + GAP, w, GENRE_BOX));
        self.slots.insert(
            id,
            (
                slot,
                WordRegions {
                    title: title_region,
                    small_title: small_region,
                    artist: artist_region,
                    genre: genre_region,
                    banner,
                    row_title,
                },
            ),
        );
        true
    }

    /// Forgets every resident chart (the pixels stay in the atlas until their
    /// slots are reused).
    pub fn clear(&mut self) {
        self.lru.clear();
        self.slots.clear();
    }
}

/// A word picture: its size and its coverage, one byte a texel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Word<'a> {
    pub width: u32,
    pub height: u32,
    pub coverage: &'a [u8],
}

/// Whether `word` has a size and coverage bytes that fit a `(max_w, max_h)` box.
fn fits(word: Word, (max_w, max_h): (u32, u32)) -> bool {
    word.height > 0
        && word.height <= max_h
        && word.width > 0
        && word.width <= max_w
        && word.coverage.len() == (word.width * word.height) as usize
}

/// Writes `word` at `(x, y)` of the page `base` lies on, in a box of
/// `bounds`, and returns where it is.
fn region(
    atlas: &mut UiAtlas,
    base: AtlasRegion,
    x: u32,
    y: u32,
    word: Word,
    bounds: (u32, u32),
) -> AtlasRegion {
    let (w, h, coverage) = with_clear_edge(word, bounds);
    atlas.write_alpha(
        AtlasRegion {
            page: base.page,
            x: x as u16,
            y: y as u16,
            w: w as u16,
            h: h as u16,
        },
        &coverage,
    );
    AtlasRegion {
        page: base.page,
        x: x as u16,
        y: y as u16,
        w: word.width as u16,
        h: word.height as u16,
    }
}

/// `word` with a clear column on its right and a clear row below it, inside
/// its box (past the box's edge the atlas is never written, so it stays
/// clear). A slot keeps the words it held before, and bilinear sampling at a
/// word's edge reads the texel beyond: without this, a bigger word that was
/// there showed as a bar or an underline (B51).
fn with_clear_edge(word: Word, (box_w, box_h): (u32, u32)) -> (u32, u32, Vec<u8>) {
    let w = (word.width + 1).min(box_w);
    let h = (word.height + 1).min(box_h);
    let mut out = vec![0u8; (w * h) as usize];
    for (row, src) in word.coverage.chunks_exact(word.width as usize).enumerate() {
        let at = row * w as usize;
        out[at..at + word.width as usize].copy_from_slice(src);
    }
    (w, h, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_fit_their_grid_and_do_not_overlap() {
        assert!(SLOT_W < PITCH_X && SLOT_H < PITCH_Y);
        assert_eq!(SLOTS, 90);
    }

    #[test]
    fn a_word_is_written_with_a_clear_edge_inside_its_box() {
        let ink = [9u8; 6];
        let word = Word {
            width: 3,
            height: 2,
            coverage: &ink,
        };
        let (w, h, out) = with_clear_edge(word, (10, 10));
        assert_eq!((w, h), (4, 3));
        assert_eq!(out, [9, 9, 9, 0, 9, 9, 9, 0, 0, 0, 0, 0]);
        // A word as big as its box writes no more than the box.
        let (w, h, out) = with_clear_edge(word, (3, 2));
        assert_eq!((w, h), (3, 2));
        assert_eq!(out, ink);
    }

    #[test]
    fn a_word_larger_than_its_box_is_left_out() {
        let ink = [0u8; 265 * 45];
        let word = |width: u32, height: u32| Word {
            width,
            height,
            coverage: &ink[..(width * height) as usize],
        };
        assert!(fits(word(264, 44), TITLE_BOX));
        assert!(fits(word(180, 18), SMALL_TITLE_BOX));
        assert!(!fits(word(265, 44), TITLE_BOX));
        assert!(!fits(word(264, 45), TITLE_BOX));
        assert!(!fits(word(0, 18), SMALL_TITLE_BOX));
    }
}

/// The drawn size of a word picture `h` high, shrunk to at most `max_w` wide.
pub fn drawn_size(region: AtlasRegion, h: f32, max_w: f32) -> (f32, f32) {
    let w = h * region.w as f32 / region.h.max(1) as f32;
    if w <= max_w {
        (w, h)
    } else {
        (max_w, h * max_w / w)
    }
}
