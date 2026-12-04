//! The bytes the player and a reader plugin pass each other (`plugin`): every
//! value little endian, a length (`u32`) before each string, byte run and
//! list, a byte (0 or 1) before each `Option`.

use crate::{
    Course, CourseTable, Difficulties, KeyMode, ListedChart, Mask, NativeChart, Note, Pcm, Rgba,
    SongNames, SourceError,
};

/// Writes values.
#[derive(Default)]
pub struct Writer(pub Vec<u8>);

/// Reads values back; a short or malformed message reads as `None`.
pub struct Reader<'a>(pub &'a [u8]);

/// A value that goes over the wire.
pub trait Wire: Sized {
    fn put(&self, w: &mut Writer);
    fn take(r: &mut Reader) -> Option<Self>;
}

impl Writer {
    pub fn put<T: Wire>(&mut self, v: &T) -> &mut Self {
        v.put(self);
        self
    }
    fn raw(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b);
    }
}

impl Reader<'_> {
    pub fn take<T: Wire>(&mut self) -> Option<T> {
        T::take(self)
    }
    fn raw(&mut self, n: usize) -> Option<&[u8]> {
        if self.0.len() < n {
            return None;
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(head)
    }
}

macro_rules! number {
    ($($t:ty),*) => {$(
        impl Wire for $t {
            fn put(&self, w: &mut Writer) {
                w.raw(&self.to_le_bytes());
            }
            fn take(r: &mut Reader) -> Option<Self> {
                Some(<$t>::from_le_bytes(r.raw(std::mem::size_of::<$t>())?.try_into().ok()?))
            }
        }
    )*};
}
number!(u8, u16, i16, u32, u64, f32, f64);

impl Wire for usize {
    fn put(&self, w: &mut Writer) {
        (*self as u64).put(w)
    }
    fn take(r: &mut Reader) -> Option<Self> {
        usize::try_from(u64::take(r)?).ok()
    }
}

impl Wire for bool {
    fn put(&self, w: &mut Writer) {
        (*self as u8).put(w)
    }
    fn take(r: &mut Reader) -> Option<Self> {
        match u8::take(r)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}

fn put_len(w: &mut Writer, n: usize) {
    (n as u32).put(w)
}

fn take_len(r: &mut Reader) -> Option<usize> {
    Some(u32::take(r)? as usize)
}

impl Wire for String {
    fn put(&self, w: &mut Writer) {
        put_len(w, self.len());
        w.raw(self.as_bytes());
    }
    fn take(r: &mut Reader) -> Option<Self> {
        let n = take_len(r)?;
        String::from_utf8(r.raw(n)?.to_vec()).ok()
    }
}

/// Bytes as one run (not a list of `u8`s, which would be the same bytes but
/// read one at a time).
pub struct Bytes(pub Vec<u8>);

impl Wire for Bytes {
    fn put(&self, w: &mut Writer) {
        put_len(w, self.0.len());
        w.raw(&self.0);
    }
    fn take(r: &mut Reader) -> Option<Self> {
        let n = take_len(r)?;
        Some(Bytes(r.raw(n)?.to_vec()))
    }
}

impl<T: Wire> Wire for Vec<T> {
    fn put(&self, w: &mut Writer) {
        put_len(w, self.len());
        for v in self {
            v.put(w);
        }
    }
    fn take(r: &mut Reader) -> Option<Self> {
        let n = take_len(r)?;
        // Each value takes at least a byte: a bad length cannot reserve much.
        let mut out = Vec::with_capacity(n.min(r.0.len()));
        for _ in 0..n {
            out.push(T::take(r)?);
        }
        Some(out)
    }
}

impl<T: Wire> Wire for Option<T> {
    fn put(&self, w: &mut Writer) {
        match self {
            None => false.put(w),
            Some(v) => {
                true.put(w);
                v.put(w);
            }
        }
    }
    fn take(r: &mut Reader) -> Option<Self> {
        Some(if bool::take(r)? {
            Some(T::take(r)?)
        } else {
            None
        })
    }
}

impl<A: Wire, B: Wire> Wire for (A, B) {
    fn put(&self, w: &mut Writer) {
        self.0.put(w);
        self.1.put(w);
    }
    fn take(r: &mut Reader) -> Option<Self> {
        Some((A::take(r)?, B::take(r)?))
    }
}

impl<A: Wire, B: Wire, C: Wire> Wire for (A, B, C) {
    fn put(&self, w: &mut Writer) {
        self.0.put(w);
        self.1.put(w);
        self.2.put(w);
    }
    fn take(r: &mut Reader) -> Option<Self> {
        Some((A::take(r)?, B::take(r)?, C::take(r)?))
    }
}

/// A struct's fields in order.
macro_rules! fields {
    ($t:ident { $($f:ident),* }) => {
        impl Wire for $t {
            fn put(&self, w: &mut Writer) {
                $(self.$f.put(w);)*
            }
            fn take(r: &mut Reader) -> Option<Self> {
                Some($t { $($f: r.take()?),* })
            }
        }
    };
}

fields!(ListedChart {
    key,
    song_id,
    bms,
    difficulties
});
fields!(SongNames {
    title,
    small_title,
    artist,
    genre,
    banner,
    row_title
});
fields!(CourseTable {
    order,
    game,
    courses
});
fields!(Course {
    name,
    dan,
    variant,
    charts
});
fields!(Note {
    bar,
    fraction,
    lane,
    sound,
    end
});
fields!(NativeChart {
    title,
    level,
    difficulty,
    mode,
    bar_beats,
    initial_bpm,
    tempo_changes,
    notes,
    autos,
    sounds
});

impl Wire for Mask {
    fn put(&self, w: &mut Writer) {
        w.put(&self.width).put(&self.height);
        Bytes(self.coverage.clone()).put(w);
    }
    fn take(r: &mut Reader) -> Option<Self> {
        Some(Mask {
            width: r.take()?,
            height: r.take()?,
            coverage: Bytes::take(r)?.0,
        })
    }
}

impl Wire for Pcm {
    fn put(&self, w: &mut Writer) {
        self.rate.put(w);
        put_len(w, self.channels.len());
        for channel in &self.channels {
            put_len(w, channel.len());
            for s in channel {
                w.raw(&s.to_le_bytes());
            }
        }
    }
    fn take(r: &mut Reader) -> Option<Self> {
        let rate = r.take()?;
        let count = take_len(r)?;
        let mut channels = Vec::with_capacity(count.min(8));
        for _ in 0..count {
            let n = take_len(r)?;
            let bytes = r.raw(n.checked_mul(2)?)?;
            channels.push(
                bytes
                    .chunks_exact(2)
                    .map(|b| i16::from_le_bytes([b[0], b[1]]))
                    .collect(),
            );
        }
        Some(Pcm { rate, channels })
    }
}

impl Wire for Rgba {
    fn put(&self, w: &mut Writer) {
        w.put(&self.width).put(&self.height);
        put_len(w, self.pixels.len());
        for p in &self.pixels {
            w.raw(p);
        }
    }
    fn take(r: &mut Reader) -> Option<Self> {
        let width = r.take()?;
        let height = r.take()?;
        let n = take_len(r)?;
        let bytes = r.raw(n.checked_mul(4)?)?;
        Some(Rgba {
            width,
            height,
            pixels: bytes
                .chunks_exact(4)
                .map(|p| [p[0], p[1], p[2], p[3]])
                .collect(),
        })
    }
}

impl Wire for KeyMode {
    fn put(&self, w: &mut Writer) {
        let n: u8 = match self {
            KeyMode::Keys7 => 0,
            KeyMode::Keys9 => 1,
            KeyMode::Keys14 => 2,
        };
        n.put(w)
    }
    fn take(r: &mut Reader) -> Option<Self> {
        Some(match u8::take(r)? {
            0 => KeyMode::Keys7,
            1 => KeyMode::Keys9,
            2 => KeyMode::Keys14,
            _ => return None,
        })
    }
}

impl Wire for Difficulties {
    fn put(&self, w: &mut Writer) {
        let n: u8 = match self {
            Difficulties::Iidx => 0,
            Difficulties::Popn => 1,
            Difficulties::Gfdm => 2,
        };
        n.put(w)
    }
    fn take(r: &mut Reader) -> Option<Self> {
        Some(match u8::take(r)? {
            0 => Difficulties::Iidx,
            1 => Difficulties::Popn,
            2 => Difficulties::Gfdm,
            _ => return None,
        })
    }
}

impl Wire for SourceError {
    fn put(&self, w: &mut Writer) {
        match self {
            SourceError::NotFound => 0u8.put(w),
            SourceError::Unreadable => 1u8.put(w),
            SourceError::NotSupported(named) => {
                2u8.put(w);
                named.put(w);
            }
            SourceError::NotAChart => 3u8.put(w),
        }
    }
    fn take(r: &mut Reader) -> Option<Self> {
        Some(match u8::take(r)? {
            0 => SourceError::NotFound,
            1 => SourceError::Unreadable,
            2 => SourceError::NotSupported(r.take()?),
            3 => SourceError::NotAChart,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round<T: Wire>(v: &T) -> T {
        let mut w = Writer::default();
        w.put(v);
        let mut r = Reader(&w.0);
        let back = r.take().unwrap();
        assert!(r.0.is_empty());
        back
    }

    #[test]
    fn values_come_back_as_they_went() {
        let chart = NativeChart {
            title: "THEL".into(),
            level: 12,
            difficulty: 4,
            mode: Some(KeyMode::Keys14),
            bar_beats: vec![4.0, 3.0],
            initial_bpm: 264.0,
            tempo_changes: vec![(1, 0.25, 200.0)],
            notes: vec![Note {
                bar: 1,
                fraction: 0.5,
                lane: 15,
                sound: Some(7),
                end: Some((2, 0.0)),
            }],
            autos: vec![(0, 0.0, 1)],
            sounds: vec![1, 7],
        };
        let back = round(&chart);
        assert_eq!(back.title, "THEL");
        assert_eq!(back.notes, chart.notes);
        assert_eq!(back.tempo_changes, chart.tempo_changes);
        assert_eq!(back.mode, Some(KeyMode::Keys14));
        let pcm = Pcm {
            rate: 44100,
            channels: vec![vec![1, -2, 3], vec![-4, 5, -6]],
        };
        assert_eq!(round(&pcm), pcm);
        let names = SongNames {
            title: Some(Mask {
                width: 2,
                height: 1,
                coverage: vec![0, 255],
            }),
            small_title: None,
            artist: None,
            genre: None,
            banner: true,
            row_title: true,
        };
        assert_eq!(round(&names), names);
        let e = SourceError::NotSupported(Some(("DDR".into(), "SLPM".into())));
        assert_eq!(round(&e), e);
    }

    #[test]
    fn a_short_message_reads_as_nothing() {
        let mut w = Writer::default();
        w.put(&"long text".to_string());
        assert!(Reader(&w.0[..5]).take::<String>().is_none());
    }
}
