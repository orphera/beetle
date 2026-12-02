//! App-side owner of the Canvas UI (ADR-026): the `Ui` plus GPU textures for
//! images that come from songs (BGA bitmaps, video frames, stage art).
//!
//! Textures are uploaded premultiplied. Layer BGA (channel 07) uses black as
//! the transparent color key, so it is uploaded separately with black
//! cleared to transparent.

use crate::config::GpuBackendSetting;
use beetle_core::{BmpId, ChartId};
use beetle_render::backend::d3d11::com::D3D_DRIVER_TYPE_WARP;
use beetle_render::{BgaVideoPlayer, D3d11Backend, GpuBackend, ImageBuffer, SizedTexture, UiSet};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// Creates the Direct3D 11 renderer for `window`: hardware first, then WARP
/// (`Auto`), or WARP only.
pub fn create_backend(window: &Window, setting: GpuBackendSetting) -> Result<D3d11Backend, String> {
    let handle = window.window_handle().map_err(|e| e.to_string())?;
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return Err("not a Win32 window".into());
    };
    let hwnd = win32.hwnd.get() as *mut std::ffi::c_void;
    let size = window.inner_size();
    match setting {
        GpuBackendSetting::Auto => D3d11Backend::new(hwnd, size.width, size.height),
        GpuBackendSetting::Warp => {
            D3d11Backend::with_driver_types(hwnd, size.width, size.height, &[D3D_DRIVER_TYPE_WARP])
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageKey {
    /// A BGA bitmap; `true` = black color-keyed (layer channel).
    Bga(BmpId, bool),
    /// The selected song's stage / jacket image, by chart id.
    Stage(ChartId),
}

struct VideoTexture {
    tex: SizedTexture,
    serial: u64,
}

#[derive(Default)]
struct VideoUploadStats {
    started: Option<Instant>,
    frames: u64,
    convert: Duration,
    upload: Duration,
}

impl VideoUploadStats {
    fn record(&mut self, convert: Duration, upload: Duration) {
        let report_due =
            self.started.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(5);
        self.frames += 1;
        self.convert += convert;
        self.upload += upload;
        if report_due {
            println!(
                "[bga] uploads={} premultiply_avg_ms={:.3} texture_avg_ms={:.3}",
                self.frames,
                self.convert.as_secs_f64() * 1000.0 / self.frames as f64,
                self.upload.as_secs_f64() * 1000.0 / self.frames as f64
            );
            *self = Self::default();
        }
    }
}

pub struct GpuUi {
    pub ui: UiSet,
    images: HashMap<ImageKey, SizedTexture>,
    videos: HashMap<(BmpId, bool), VideoTexture>,
    video_pixels: Vec<u8>,
    video_stats: VideoUploadStats,
}

/// RGBA8 premultiplied copy of `img`, optionally with pure black keyed out.
fn premultiplied(img: &ImageBuffer, color_key_black: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(img.pixels.len() * 4);
    premultiplied_into(img, color_key_black, &mut out);
    out
}

fn premultiplied_into(img: &ImageBuffer, color_key_black: bool, out: &mut Vec<u8>) {
    out.clear();
    for p in &img.pixels {
        let a = if color_key_black && p.r == 0 && p.g == 0 && p.b == 0 {
            0
        } else {
            p.a
        };
        let pm = |c: u8| ((c as u16 * a as u16 + 127) / 255) as u8;
        out.extend_from_slice(&[pm(p.r), pm(p.g), pm(p.b), a]);
    }
}

/// An opaque frame's premultiplied pixels: the frame's own bytes, or with
/// `color_key_black` a copy in `scratch` whose black pixels are transparent.
fn opaque_pixels<'a>(
    img: &'a ImageBuffer,
    color_key_black: bool,
    scratch: &'a mut Vec<u8>,
) -> &'a [u8] {
    let bytes = img.as_rgba8();
    if !color_key_black {
        return bytes;
    }
    scratch.clear();
    scratch.extend_from_slice(bytes);
    for p in scratch.chunks_exact_mut(4) {
        if p[0] == 0 && p[1] == 0 && p[2] == 0 {
            p[3] = 0;
        }
    }
    scratch
}

impl GpuUi {
    pub fn new(scale: f32) -> Self {
        Self {
            ui: UiSet::new(scale),
            images: HashMap::new(),
            videos: HashMap::new(),
            video_pixels: Vec::new(),
            video_stats: VideoUploadStats::default(),
        }
    }

    /// Returns the texture for a static image, uploading it on first use.
    pub fn image(
        &mut self,
        backend: &mut dyn GpuBackend,
        key: ImageKey,
        img: &ImageBuffer,
    ) -> Option<SizedTexture> {
        if let Some(t) = self.images.get(&key) {
            return Some(*t);
        }
        let keyed = matches!(key, ImageKey::Bga(_, true));
        let id = backend.create_texture(img.width, img.height, &premultiplied(img, keyed))?;
        let tex = SizedTexture {
            id,
            width: img.width,
            height: img.height,
        };
        self.images.insert(key, tex);
        Some(tex)
    }

    /// Returns the texture for a video BGA, re-uploading only when the
    /// decoder produced a new frame (`serial` changed).
    /// The texture for a video frame. Video frames are opaque (both decoders
    /// write alpha 255), so they are premultiplied as they are: an unkeyed
    /// frame uploads its pixels without converting them (B37: converting
    /// every frame took 2-4 ms of the render thread), a keyed one only clears
    /// its black pixels.
    pub fn video(
        &mut self,
        backend: &mut dyn GpuBackend,
        id: BmpId,
        keyed: bool,
        frame: &ImageBuffer,
        serial: u64,
    ) -> Option<SizedTexture> {
        let existing = self
            .videos
            .get(&(id, keyed))
            .filter(|v| v.tex.width == frame.width && v.tex.height == frame.height)
            .map(|v| (v.tex, v.serial));
        if let Some((tex, shown)) = existing {
            if shown != serial {
                let started = Instant::now();
                let pixels = opaque_pixels(frame, keyed, &mut self.video_pixels);
                let convert = started.elapsed();
                let started = Instant::now();
                backend.update_texture(tex.id, frame.width, frame.height, pixels);
                self.video_stats.record(convert, started.elapsed());
                if let Some(v) = self.videos.get_mut(&(id, keyed)) {
                    v.serial = serial;
                }
            }
            return Some(tex);
        }
        if let Some(v) = self.videos.remove(&(id, keyed)) {
            backend.destroy_texture(v.tex.id);
        }
        let started = Instant::now();
        let pixels = opaque_pixels(frame, keyed, &mut self.video_pixels);
        let convert = started.elapsed();
        let started = Instant::now();
        let tex_id = backend.create_texture(frame.width, frame.height, pixels)?;
        self.video_stats.record(convert, started.elapsed());
        let tex = SizedTexture {
            id: tex_id,
            width: frame.width,
            height: frame.height,
        };
        self.videos
            .insert((id, keyed), VideoTexture { tex, serial });
        Some(tex)
    }

    /// Keeps stage-image textures bounded while browsing: past
    /// `MAX_STAGE_TEXTURES`, frees all of them except `keep` (they are
    /// re-uploaded from the CPU-side cache on demand).
    pub fn trim_stage_textures(&mut self, backend: &mut dyn GpuBackend, keep: ChartId) {
        const MAX_STAGE_TEXTURES: usize = 32;
        let count = self
            .images
            .keys()
            .filter(|k| matches!(k, ImageKey::Stage(_)))
            .count();
        if count <= MAX_STAGE_TEXTURES {
            return;
        }
        self.images.retain(|k, t| {
            let drop = matches!(k, ImageKey::Stage(h) if *h != keep);
            if drop {
                backend.destroy_texture(t.id);
            }
            !drop
        });
    }

    /// Frees every song-scoped texture (BGA bitmaps and videos). Call when a
    /// new song starts; stage images are kept for the song list.
    pub fn release_song_textures(&mut self, backend: &mut dyn GpuBackend) {
        self.images.retain(|k, t| {
            let keep = matches!(k, ImageKey::Stage(_));
            if !keep {
                backend.destroy_texture(t.id);
            }
            keep
        });
        for (_, v) in self.videos.drain() {
            backend.destroy_texture(v.tex.id);
        }
        self.video_stats = VideoUploadStats::default();
    }
}

/// Texture for BGA `id`: the video's current frame if it is a video,
/// otherwise the decoded bitmap.
pub fn bga_texture(
    gpu: &mut GpuUi,
    backend: &mut dyn GpuBackend,
    bank: &HashMap<BmpId, ImageBuffer>,
    videos: &HashMap<BmpId, BgaVideoPlayer>,
    id: BmpId,
    keyed: bool,
) -> Option<SizedTexture> {
    if let Some(vp) = videos.get(&id) {
        if let Some(frame) = vp.current_frame() {
            // Drawing fits a texture by its size, so a video shown at
            // another aspect reports the size it shows at.
            return gpu
                .video(backend, id, keyed, frame, vp.frame_serial())
                .map(|tex| match vp.display_aspect() {
                    Some(aspect) => SizedTexture {
                        width: (tex.height as f32 * aspect).round() as u32,
                        ..tex
                    },
                    None => tex,
                });
        }
    }
    let img = bank.get(&id)?;
    gpu.image(backend, ImageKey::Bga(id, keyed), img)
}

/// Base BGA texture: POOR image while it is showing, then the current BGA,
/// then the song's stage image as a static fallback (`state::resolve_bga_id`).
#[allow(clippy::too_many_arguments)]
pub fn gameplay_bga_texture(
    gpu: &mut GpuUi,
    backend: &mut dyn GpuBackend,
    bank: &HashMap<BmpId, ImageBuffer>,
    videos: &HashMap<BmpId, BgaVideoPlayer>,
    poor_until_time: f64,
    poor_bmp: Option<BmpId>,
    current_bmp: Option<BmpId>,
    stage_image: Option<&ImageBuffer>,
    song_id: ChartId,
    audio_time: f64,
) -> Option<SizedTexture> {
    let available =
        |id| bank.contains_key(&id) || videos.get(&id).is_some_and(|v| v.current_frame().is_some());
    match crate::state::resolve_bga_id(
        poor_until_time,
        poor_bmp,
        current_bmp,
        available,
        audio_time,
    ) {
        Some(id) => bga_texture(gpu, backend, bank, videos, id, false),
        None => gpu.image(backend, ImageKey::Stage(song_id), stage_image?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beetle_render::ColorRgba;

    #[test]
    fn premultiply_and_color_key() {
        let mut img = ImageBuffer::new(3, 1, ColorRgba::new(0, 0, 0, 255));
        img.pixels[1] = ColorRgba::new(200, 100, 50, 128);
        img.pixels[2] = ColorRgba::new(10, 0, 0, 255);
        let plain = premultiplied(&img, false);
        assert_eq!(
            &plain[0..4],
            &[0, 0, 0, 255],
            "black stays opaque without key"
        );
        assert_eq!(&plain[4..8], &[100, 50, 25, 128]);
        let keyed = premultiplied(&img, true);
        assert_eq!(&keyed[0..4], &[0, 0, 0, 0], "pure black keyed out");
        assert_eq!(&keyed[8..12], &[10, 0, 0, 255], "near-black kept");
    }

    #[test]
    fn an_opaque_video_frame_uploads_as_premultiplied_without_a_copy() {
        let mut img = ImageBuffer::new(4, 2, ColorRgba::new(200, 100, 50, 255));
        img.pixels[0] = ColorRgba::new(0, 0, 0, 255);
        img.pixels[1] = ColorRgba::new(1, 0, 0, 255);
        let mut scratch = Vec::new();
        for keyed in [false, true] {
            let got = opaque_pixels(&img, keyed, &mut scratch).to_vec();
            assert_eq!(got, premultiplied(&img, keyed), "keyed={keyed}");
        }
        // Unkeyed, the frame's own pixels; keyed, the scratch buffer reused.
        let plain = opaque_pixels(&img, false, &mut scratch);
        assert_eq!(plain.as_ptr(), img.pixels.as_ptr().cast::<u8>());
        let capacity = scratch.capacity();
        opaque_pixels(&img, true, &mut scratch);
        assert_eq!(scratch.capacity(), capacity);
        assert_eq!(&scratch[..8], &[0, 0, 0, 0, 1, 0, 0, 255]);
    }
}
