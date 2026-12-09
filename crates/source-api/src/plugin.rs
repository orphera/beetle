//! A source reader in its own DLL, behind a C ABI of three functions:
//!
//! - `beetle_source_abi() -> u32`: the ABI version (`ABI_VERSION`); the player
//!   uses a DLL only when it matches.
//! - `beetle_source_call(request, len, progress, context) -> Buffer`: one call
//!   (`Op` and its arguments, `wire`), answered with a status byte (0 done,
//!   1 failed) and the answer or the `SourceError`. `progress` (may be null)
//!   hears `context` and a count while sounds decode.
//! - `beetle_source_free(Buffer)`: gives an answer back to the DLL to drop.
//!
//! The DLL side is `serve` (the DLL's functions call it with its reader);
//! the player side is `Plugin`, a `SourceReader` that calls the DLL. A source
//! or chart the DLL opened is a handle; the player closes it when dropped.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::wire::{Bytes, Reader, Wire, Writer};
use crate::{
    CourseTable, ListedChart, NativeChart, Pcm, Rgba, SongNames, Source, SourceChart, SourceError,
    SourceReader,
};

/// Raised whenever the calls or their bytes change.
pub const ABI_VERSION: u32 = 4;

/// An answer the DLL made, until `beetle_source_free` drops it.
#[repr(C)]
pub struct Buffer {
    pub ptr: *mut u8,
    pub len: usize,
    pub cap: usize,
}

impl Buffer {
    pub fn from_vec(v: Vec<u8>) -> Self {
        let mut v = std::mem::ManuallyDrop::new(v);
        Buffer {
            ptr: v.as_mut_ptr(),
            len: v.len(),
            cap: v.capacity(),
        }
    }

    /// Drops an answer `from_vec` made.
    ///
    /// # Safety
    /// `self` must come from `from_vec` in this same module (the DLL's copy),
    /// and be dropped once.
    pub unsafe fn free(self) {
        drop(Vec::from_raw_parts(self.ptr, self.len, self.cap));
    }
}

/// Hears how many sounds have decoded.
pub type Progress = Option<unsafe extern "C" fn(context: *mut c_void, done: usize)>;

/// The calls.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Op {
    OpenSource = 1,
    OpenChart = 2,
    Close = 3,
    Claims = 4,
    ArrangedKey = 5,
    IsArranged = 6,
    ArrangeStamp = 7,
    Charts = 10,
    NamesSlug = 11,
    SongNames = 12,
    Courses = 13,
    Bms = 20,
    Native = 21,
    Sounds = 22,
    IsMusic = 23,
    Video = 24,
    StageKey = 25,
    StageImage = 26,
    SelectArtKey = 27,
    SelectArt = 28,
}

impl Op {
    fn from_u8(n: u8) -> Option<Op> {
        use Op::*;
        [
            OpenSource,
            OpenChart,
            Close,
            Claims,
            ArrangedKey,
            IsArranged,
            ArrangeStamp,
            Charts,
            NamesSlug,
            SongNames,
            Courses,
            Bms,
            Native,
            Sounds,
            IsMusic,
            Video,
            StageKey,
            StageImage,
            SelectArtKey,
            SelectArt,
        ]
        .into_iter()
        .find(|op| *op as u8 == n)
    }
}

// The DLL side.

enum Object {
    Source(Box<dyn Source>),
    Chart(Box<dyn SourceChart>),
}

/// What the DLL has open, by handle. A call takes its object out while it
/// runs, so calls on other objects (other threads) do not wait for it.
fn objects() -> &'static Mutex<HashMap<u64, Object>> {
    static OBJECTS: OnceLock<Mutex<HashMap<u64, Object>>> = OnceLock::new();
    OBJECTS.get_or_init(Default::default)
}

fn lock() -> std::sync::MutexGuard<'static, HashMap<u64, Object>> {
    objects().lock().unwrap_or_else(|e| e.into_inner())
}

static NEXT: AtomicU64 = AtomicU64::new(1);

fn keep(object: Object) -> u64 {
    let handle = NEXT.fetch_add(1, Ordering::Relaxed);
    lock().insert(handle, object);
    handle
}

fn ok(w: Writer) -> Vec<u8> {
    let mut out = vec![0];
    out.extend(w.0);
    out
}

fn failed(e: SourceError) -> Vec<u8> {
    let mut w = Writer(vec![1]);
    w.put(&e);
    w.0
}

fn answer<T: Wire>(v: T) -> Vec<u8> {
    let mut w = Writer::default();
    w.put(&v);
    ok(w)
}

/// Answers one call with `reader`: what the DLL's `beetle_source_call` does.
/// A panic in the reader answers as `Unreadable`.
pub fn serve(
    reader: &dyn SourceReader,
    request: &[u8],
    progress: Progress,
    context: *mut c_void,
) -> Vec<u8> {
    let run = std::panic::AssertUnwindSafe(|| {
        serve_call(reader, request, progress, context).unwrap_or_else(failed)
    });
    std::panic::catch_unwind(run).unwrap_or_else(|_| failed(SourceError::Unreadable))
}

fn serve_call(
    reader: &dyn SourceReader,
    request: &[u8],
    progress: Progress,
    context: *mut c_void,
) -> Result<Vec<u8>, SourceError> {
    let bad = || SourceError::Unreadable;
    let mut r = Reader(request);
    let op = Op::from_u8(r.take().ok_or_else(bad)?).ok_or_else(bad)?;
    match op {
        Op::OpenSource => {
            let source: String = r.take().ok_or_else(bad)?;
            let source = reader.open(&source)?;
            return Ok(answer(keep(Object::Source(source))));
        }
        Op::OpenChart => {
            let (source, key): (String, String) = r.take().ok_or_else(bad)?;
            let chart = reader.open_chart(&source, &key)?;
            return Ok(answer(keep(Object::Chart(chart))));
        }
        Op::Claims => {
            let target: String = r.take().ok_or_else(bad)?;
            return Ok(answer(reader.claims(&target)));
        }
        Op::ArrangedKey => {
            let (key, arrange): (String, String) = r.take().ok_or_else(bad)?;
            return Ok(answer(reader.arranged_key(&key, &arrange)));
        }
        Op::IsArranged => {
            let key: String = r.take().ok_or_else(bad)?;
            return Ok(answer(reader.is_arranged(&key)));
        }
        Op::ArrangeStamp => return Ok(answer(reader.arrange_stamp())),
        _ => {}
    }
    let handle: u64 = r.take().ok_or_else(bad)?;
    if op == Op::Close {
        lock().remove(&handle);
        return Ok(answer(true));
    }
    let mut object = lock().remove(&handle).ok_or(SourceError::NotFound)?;
    let result = match &mut object {
        Object::Source(source) => match op {
            Op::Charts => Ok(answer(source.charts())),
            Op::NamesSlug => Ok(answer(source.names_slug().to_string())),
            Op::SongNames => Ok(answer(source.song_names().into_iter().collect::<Vec<_>>())),
            Op::Courses => Ok(answer(source.courses())),
            _ => Err(bad()),
        },
        Object::Chart(chart) => match op {
            Op::Bms => chart.bms().map(answer),
            Op::Native => chart.native().map(answer),
            Op::Sounds => (|| {
                let wanted: Vec<(u16, String)> = r.take().ok_or_else(bad)?;
                let wanted: Vec<(u16, &str)> =
                    wanted.iter().map(|(id, n)| (*id, n.as_str())).collect();
                let mut done = |n: usize| {
                    if let Some(f) = progress {
                        // SAFETY: the player passes a callback and its context
                        // that live for the call.
                        unsafe { f(context, n) }
                    }
                };
                Ok(answer(chart.sounds(&wanted, &mut done)))
            })(),
            Op::IsMusic => {
                let name: String = r.take().ok_or_else(bad)?;
                Ok(answer(chart.is_music(&name)))
            }
            Op::Video => Ok(answer(chart.video().map(|(b, aspect)| (Bytes(b), aspect)))),
            Op::StageKey => Ok(answer(chart.stage_key())),
            Op::StageImage => Ok(answer(chart.stage_image())),
            Op::SelectArtKey => Ok(answer(chart.select_art_key())),
            Op::SelectArt => Ok(answer(chart.select_art())),
            _ => Err(bad()),
        },
    };
    lock().insert(handle, object);
    result
}

// The player side.

type AbiFn = unsafe extern "C" fn() -> u32;
type CallFn = unsafe extern "C" fn(
    request: *const u8,
    len: usize,
    progress: Progress,
    context: *mut c_void,
) -> Buffer;
type FreeFn = unsafe extern "C" fn(Buffer);

/// A reader DLL, loaded for the rest of the run (it is never unloaded).
pub struct Plugin {
    call: CallFn,
    free: FreeFn,
}

/// Why a DLL could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// No such DLL, or it lacks the three functions.
    Missing,
    /// It speaks another ABI version.
    Version(u32),
}

impl Plugin {
    /// Loads the DLL at `path`.
    pub fn load(path: &std::path::Path) -> Result<Plugin, LoadError> {
        let library = sys::load(path).ok_or(LoadError::Missing)?;
        let symbol = |name: &str| sys::symbol(library, name).ok_or(LoadError::Missing);
        // SAFETY: the symbols are the DLL's exports with these signatures
        // (`disc-plugin`), checked by the version first.
        unsafe {
            let abi: AbiFn = std::mem::transmute(symbol("beetle_source_abi")?);
            let version = abi();
            if version != ABI_VERSION {
                return Err(LoadError::Version(version));
            }
            Ok(Plugin {
                call: std::mem::transmute::<*const c_void, CallFn>(symbol("beetle_source_call")?),
                free: std::mem::transmute::<*const c_void, FreeFn>(symbol("beetle_source_free")?),
            })
        }
    }

    /// Calls the DLL with `request`.
    fn call(
        &self,
        request: &Writer,
        done: Option<&mut dyn FnMut(usize)>,
    ) -> Result<Vec<u8>, SourceError> {
        unsafe extern "C" fn hear(context: *mut c_void, n: usize) {
            // SAFETY: `context` is the `&mut dyn FnMut` below, alive for the call.
            let done = unsafe { &mut *(context as *mut &mut dyn FnMut(usize)) };
            done(n);
        }
        let mut done = done;
        let (progress, context): (Progress, *mut c_void) = match done.as_mut() {
            Some(f) => (Some(hear), f as *mut &mut dyn FnMut(usize) as *mut c_void),
            None => (None, std::ptr::null_mut()),
        };
        // SAFETY: the request outlives the call; the answer is copied out
        // and handed back to the DLL to drop.
        let bytes = unsafe {
            let buffer = (self.call)(request.0.as_ptr(), request.0.len(), progress, context);
            let bytes = std::slice::from_raw_parts(buffer.ptr, buffer.len).to_vec();
            (self.free)(buffer);
            bytes
        };
        match bytes.split_first() {
            Some((0, rest)) => Ok(rest.to_vec()),
            Some((1, rest)) => Err(Reader(rest).take().unwrap_or(SourceError::Unreadable)),
            _ => Err(SourceError::Unreadable),
        }
    }

    fn ask<T: Wire>(&self, request: Writer) -> Result<T, SourceError> {
        let bytes = self.call(&request, None)?;
        Reader(&bytes).take().ok_or(SourceError::Unreadable)
    }
}

fn request(op: Op) -> Writer {
    let mut w = Writer::default();
    w.put(&(op as u8));
    w
}

fn on(op: Op, handle: u64) -> Writer {
    let mut w = request(op);
    w.put(&handle);
    w
}

/// A disc or chart the DLL has open.
struct Handle {
    plugin: &'static Plugin,
    handle: u64,
}

impl Handle {
    fn ask<T: Wire>(&self, op: Op) -> Result<T, SourceError> {
        self.plugin.ask(on(op, self.handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = self.plugin.ask::<bool>(on(Op::Close, self.handle));
    }
}

impl SourceReader for &'static Plugin {
    fn claims(&self, target: &str) -> bool {
        let mut w = request(Op::Claims);
        w.put(&target.to_string());
        self.ask(w).unwrap_or(false)
    }

    fn arranged_key(&self, key: &str, arrange: &str) -> Option<String> {
        let mut w = request(Op::ArrangedKey);
        w.put(&(key.to_string(), arrange.to_string()));
        self.ask(w).ok().flatten()
    }

    fn is_arranged(&self, key: &str) -> bool {
        let mut w = request(Op::IsArranged);
        w.put(&key.to_string());
        self.ask(w).unwrap_or(false)
    }

    fn arrange_stamp(&self) -> Option<u64> {
        self.ask(request(Op::ArrangeStamp)).ok().flatten()
    }

    fn open(&self, source: &str) -> Result<Box<dyn Source>, SourceError> {
        let mut w = request(Op::OpenSource);
        w.put(&source.to_string());
        let handle = Handle {
            plugin: self,
            handle: self.ask(w)?,
        };
        let slug = handle.ask(Op::NamesSlug)?;
        Ok(Box::new(PluginSource { handle, slug }))
    }

    fn open_chart(&self, source: &str, key: &str) -> Result<Box<dyn SourceChart>, SourceError> {
        let mut w = request(Op::OpenChart);
        w.put(&(source.to_string(), key.to_string()));
        Ok(Box::new(Handle {
            plugin: self,
            handle: self.ask(w)?,
        }))
    }
}

struct PluginSource {
    handle: Handle,
    slug: String,
}

impl Source for PluginSource {
    fn charts(&mut self) -> Vec<ListedChart> {
        self.handle.ask(Op::Charts).unwrap_or_default()
    }
    fn names_slug(&self) -> &str {
        &self.slug
    }
    fn song_names(&mut self) -> HashMap<u32, SongNames> {
        let names: Vec<(u32, SongNames)> = self.handle.ask(Op::SongNames).unwrap_or_default();
        names.into_iter().collect()
    }
    fn courses(&mut self) -> Option<CourseTable> {
        self.handle.ask(Op::Courses).ok().flatten()
    }
}

impl SourceChart for Handle {
    fn bms(&mut self) -> Result<String, SourceError> {
        self.ask(Op::Bms)
    }
    fn native(&mut self) -> Result<Option<NativeChart>, SourceError> {
        self.ask(Op::Native)
    }
    fn sounds(&mut self, wanted: &[(u16, &str)], done: &mut dyn FnMut(usize)) -> Vec<(u16, Pcm)> {
        let mut w = on(Op::Sounds, self.handle);
        let wanted: Vec<(u16, String)> =
            wanted.iter().map(|&(id, n)| (id, n.to_string())).collect();
        w.put(&wanted);
        let Ok(bytes) = self.plugin.call(&w, Some(done)) else {
            return Vec::new();
        };
        Reader(&bytes).take().unwrap_or_default()
    }
    fn is_music(&self, name: &str) -> bool {
        let mut w = on(Op::IsMusic, self.handle);
        w.put(&name.to_string());
        self.plugin.ask(w).unwrap_or(false)
    }
    fn video(&mut self) -> Option<(Vec<u8>, Option<f32>)> {
        let video: Option<(Bytes, Option<f32>)> = self.ask(Op::Video).ok()?;
        video.map(|(b, aspect)| (b.0, aspect))
    }
    fn stage_key(&mut self) -> Option<String> {
        self.ask(Op::StageKey).ok()?
    }
    fn stage_image(&mut self) -> Option<Rgba> {
        self.ask(Op::StageImage).ok()?
    }
    fn select_art_key(&mut self) -> Option<String> {
        self.ask(Op::SelectArtKey).ok()?
    }
    fn select_art(&mut self) -> Option<Rgba> {
        self.ask(Op::SelectArt).ok()?
    }
}

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *const c_void;
    }

    #[derive(Clone, Copy)]
    pub struct Library(*mut c_void);

    pub fn load(path: &std::path::Path) -> Option<Library> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `wide` is a NUL-terminated UTF-16 path that outlives the call.
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        (!module.is_null()).then_some(Library(module))
    }

    pub fn symbol(library: Library, name: &str) -> Option<*const c_void> {
        let name: Vec<u8> = name.bytes().chain([0]).collect();
        // SAFETY: the module is loaded and `name` is NUL-terminated.
        let f = unsafe { GetProcAddress(library.0, name.as_ptr()) };
        (!f.is_null()).then_some(f)
    }
}

#[cfg(not(windows))]
mod sys {
    use std::ffi::c_void;

    #[derive(Clone, Copy)]
    pub struct Library;

    pub fn load(_: &std::path::Path) -> Option<Library> {
        None
    }

    pub fn symbol(_: Library, _: &str) -> Option<*const c_void> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reader with one disc and one chart, to answer calls in-process.
    struct Fake;
    struct FakeSource;
    struct FakeChart;

    impl SourceReader for Fake {
        fn claims(&self, target: &str) -> bool {
            target.ends_with(".iso")
        }
        fn arranged_key(&self, key: &str, arrange: &str) -> Option<String> {
            Some(format!("{key}@{arrange}"))
        }
        fn arrange_stamp(&self) -> Option<u64> {
            Some(42)
        }
        fn open(&self, source: &str) -> Result<Box<dyn Source>, SourceError> {
            match source {
                "a.iso" => Ok(Box::new(FakeSource)),
                _ => Err(SourceError::NotSupported(Some(("X".into(), "Y".into())))),
            }
        }
        fn open_chart(&self, _: &str, key: &str) -> Result<Box<dyn SourceChart>, SourceError> {
            match key {
                "k" => Ok(Box::new(FakeChart)),
                _ => Err(SourceError::NotFound),
            }
        }
    }

    impl Source for FakeSource {
        fn charts(&mut self) -> Vec<ListedChart> {
            vec![ListedChart {
                key: "k".into(),
                song_id: 3,
                bms: "#TITLE x".into(),
                difficulties: crate::Difficulties::Gfdm,
            }]
        }
        fn names_slug(&self) -> &str {
            "fake"
        }
        fn song_names(&mut self) -> HashMap<u32, SongNames> {
            HashMap::new()
        }
        fn courses(&mut self) -> Option<CourseTable> {
            None
        }
    }

    impl SourceChart for FakeChart {
        fn bms(&mut self) -> Result<String, SourceError> {
            Err(SourceError::NotAChart)
        }
        fn native(&mut self) -> Result<Option<NativeChart>, SourceError> {
            Ok(None)
        }
        fn sounds(
            &mut self,
            wanted: &[(u16, &str)],
            done: &mut dyn FnMut(usize),
        ) -> Vec<(u16, Pcm)> {
            let out: Vec<_> = wanted
                .iter()
                .map(|&(id, _)| {
                    (
                        id,
                        Pcm {
                            rate: 1,
                            channels: vec![vec![id as i16]],
                        },
                    )
                })
                .collect();
            done(out.len());
            out
        }
        fn is_music(&self, name: &str) -> bool {
            name == "m"
        }
        fn video(&mut self) -> Option<(Vec<u8>, Option<f32>)> {
            None
        }
        fn stage_key(&mut self) -> Option<String> {
            Some("s".into())
        }
        fn stage_image(&mut self) -> Option<Rgba> {
            None
        }
    }

    /// The calls a player makes, answered by `serve`, read back as the
    /// player reads them.
    #[test]
    fn calls_answered_by_serve_read_back() {
        let reader = Fake;
        let ask = |w: Writer| -> Result<Vec<u8>, SourceError> {
            let bytes = serve(&reader, &w.0, None, std::ptr::null_mut());
            match bytes.split_first() {
                Some((0, rest)) => Ok(rest.to_vec()),
                Some((1, rest)) => Err(Reader(rest).take().unwrap()),
                _ => panic!(),
            }
        };
        let mut w = request(Op::OpenSource);
        w.put(&"b.iso".to_string());
        assert_eq!(
            ask(w),
            Err(SourceError::NotSupported(Some(("X".into(), "Y".into()))))
        );
        let mut w = request(Op::OpenSource);
        w.put(&"a.iso".to_string());
        let disc: u64 = Reader(&ask(w).unwrap()).take().unwrap();
        let charts: Vec<ListedChart> = Reader(&ask(on(Op::Charts, disc)).unwrap()).take().unwrap();
        assert_eq!(charts[0].song_id, 3);
        let mut w = request(Op::OpenChart);
        w.put(&("a.iso".to_string(), "k".to_string()));
        let chart: u64 = Reader(&ask(w).unwrap()).take().unwrap();
        assert_eq!(ask(on(Op::Bms, chart)), Err(SourceError::NotAChart));
        let mut w = on(Op::Sounds, chart);
        w.put(&vec![(5u16, "x".to_string())]);
        let sounds: Vec<(u16, Pcm)> = Reader(&ask(w).unwrap()).take().unwrap();
        assert_eq!(sounds[0].1.channels, vec![vec![5]]);
        let mut w = request(Op::Claims);
        w.put(&"a.iso".to_string());
        assert!(Reader(&ask(w).unwrap()).take::<bool>().unwrap());
        let mut w = request(Op::ArrangedKey);
        w.put(&("k".to_string(), "4k".to_string()));
        let key: Option<String> = Reader(&ask(w).unwrap()).take().unwrap();
        assert_eq!(key.as_deref(), Some("k@4k"));
        let stamp: Option<u64> = Reader(&ask(request(Op::ArrangeStamp)).unwrap())
            .take()
            .unwrap();
        assert_eq!(stamp, Some(42));
        // A closed handle is gone.
        ask(on(Op::Close, chart)).unwrap();
        assert_eq!(ask(on(Op::Bms, chart)), Err(SourceError::NotFound));
    }
}
