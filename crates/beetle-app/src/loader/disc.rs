//! A chart on a game disc (`disc:<image or drive>::<chart key>`), read by the
//! reader plugin that claims the disc (`source_api`, `crate::sources`): gameplay uses the reader's
//! native chart where it has one (IIDX and pop'n, laid out from the disc's own
//! times), the BMS text otherwise (GuitarFreaks & DrumMania).

use std::collections::HashMap;

use beetle_audio::{PcmBuffer, SampleBank};
use beetle_core::bms::{TimingEvent, TimingEventKind};
use beetle_core::{BmpId, BmsChart, BmsHeader, Lane, NoteEvent, NoteType, PlayMode, WavId};
use beetle_render::{ColorRgba, ImageBuffer};
use source_api::{KeyMode, NativeChart, Pcm, SourceChart, SourceError};

use super::{progress, ChartLoadError, SongSource, StageArt, VideoSource};

pub(super) struct DiscSource {
    chart: Box<dyn SourceChart>,
}

impl From<SourceError> for ChartLoadError {
    fn from(e: SourceError) -> Self {
        match e {
            SourceError::NotFound | SourceError::NotSupported(_) => ChartLoadError::NotFound,
            SourceError::Unreadable => ChartLoadError::Unreadable,
            SourceError::NotAChart => ChartLoadError::NotAChart,
        }
    }
}

impl DiscSource {
    pub(super) fn open(image: &str, key: &str) -> Result<Self, ChartLoadError> {
        let reader = crate::sources::reader_for(image).ok_or(ChartLoadError::NotFound)?;
        Ok(Self {
            chart: reader.open_chart(image, key)?,
        })
    }

    /// Every sound the chart names, decoded at its bank volume, by the
    /// chart's sound ids.
    fn decode_sounds(&mut self, chart: &BmsChart) -> HashMap<WavId, Pcm> {
        let wanted: Vec<(u16, &str)> = chart
            .header
            .wav_table
            .iter()
            .map(|(id, name)| (id.0, name.as_str()))
            .collect();
        self.chart
            .sounds(&wanted, &mut progress::set_done)
            .into_iter()
            .map(|(id, pcm)| (WavId(id), pcm))
            .collect()
    }

    /// The chart's music stream, if it has one.
    fn bgm_id(&self, chart: &BmsChart) -> Option<WavId> {
        chart
            .header
            .wav_table
            .iter()
            .find(|(_, name)| self.chart.is_music(name))
            .map(|(&id, _)| id)
    }
}

/// A picture as the renderer's image.
fn image(picture: source_api::Rgba) -> StageArt {
    let mut image = ImageBuffer::new(picture.width, picture.height, ColorRgba::new(0, 0, 0, 255));
    for (out, [r, g, b, a]) in image.pixels.iter_mut().zip(picture.pixels) {
        *out = ColorRgba::new(r, g, b, a);
    }
    image
}

/// 16-bit mono or stereo PCM as the mixer's interleaved stereo floats, at `gain`.
pub(super) fn to_buffer(pcm: &Pcm, gain: f32) -> PcmBuffer {
    let left = &pcm.channels[0];
    let right = pcm.channels.get(1).unwrap_or(left);
    let frames = left.len().min(right.len());
    let scale = gain / 32768.0;
    let mut samples = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        samples.push(left[i] as f32 * scale);
        samples.push(right[i] as f32 * scale);
    }
    PcmBuffer::new(pcm.rate, samples)
}

impl SongSource for DiscSource {
    fn native_chart(&mut self) -> Result<Option<BmsChart>, ChartLoadError> {
        Ok(self.chart.native()?.map(bms_chart))
    }

    fn chart_bytes(&mut self) -> Result<Vec<u8>, ChartLoadError> {
        Ok(self.chart.bms()?.into_bytes())
    }

    fn sounds(&mut self, chart: &BmsChart) -> (SampleBank, usize) {
        let mut bank = SampleBank::new();
        let decoded = self.decode_sounds(chart);
        let gain = song_gain(chart, &decoded);
        let loaded = decoded.len();
        for (wav_id, pcm) in decoded {
            bank.insert(wav_id, to_buffer(&pcm, gain));
        }
        (bank, loaded)
    }

    fn images(&mut self, _: &HashMap<BmpId, String>) -> HashMap<BmpId, ImageBuffer> {
        HashMap::new()
    }

    /// The song's background video. The chart has no BGA events, so it
    /// plays from the start of the chart.
    fn videos(&mut self, _: &BmsChart) -> HashMap<BmpId, VideoSource> {
        let Some((bytes, display_aspect)) = self.chart.video() else {
            return HashMap::new();
        };
        let source = VideoSource::Memory {
            bytes: bytes.into(),
            filename_hint: Some("bga.mpg".to_string()),
            display_aspect,
        };
        HashMap::from([(BmpId(1), source)])
    }

    fn stage_key(&mut self) -> Option<String> {
        self.chart.stage_key()
    }

    fn select_art_key(&mut self) -> Option<String> {
        self.chart.select_art_key()
    }

    fn select_art(&mut self) -> Option<StageArt> {
        self.chart.select_art().map(image)
    }

    fn stage_image(&mut self) -> Option<StageArt> {
        self.chart.stage_image().map(image)
    }
}

/// The level a disc song plays at. The discs master the BGM and the key
/// sounds each to full scale and leave the headroom to the console's mixer,
/// so summed they pass full scale in many songs (EMPRESS's HOLIC 21% of the
/// time, MEI 14%); the volumes the discs store level the BGM and each key
/// sound against each other, not their sum. The song's autoplay
/// mix is rendered once and brought down so that its loud stretches (the
/// 99th percentile of 10 ms peaks) sit at the mixer limiter's threshold; the
/// limiter takes the rest, and a song that never gets that loud plays as
/// mastered.
pub(super) fn song_gain(chart: &BmsChart, sounds: &HashMap<WavId, Pcm>) -> f32 {
    const BLOCK: usize = MIX_RATE / 100;
    /// The limiter's threshold.
    const TARGET: f32 = 0.9;
    let mix = autoplay_mix(chart, sounds);
    let mut peaks: Vec<f32> = mix
        .chunks(BLOCK)
        .map(|b| {
            b.iter()
                .map(|f| f[0].abs().max(f[1].abs()))
                .fold(0.0, f32::max)
                / 32768.0
        })
        .collect();
    if peaks.is_empty() {
        return 1.0;
    }
    let at = (peaks.len() * 99 / 100).min(peaks.len() - 1);
    let loud = *peaks.select_nth_unstable_by(at, f32::total_cmp).1;
    if loud > TARGET {
        TARGET / loud
    } else {
        1.0
    }
}

const MIX_RATE: usize = 44100;

/// Every sound of `sounds` summed where the chart plays it (notes and
/// background alike), at 44100 Hz in 16-bit sample units.
fn autoplay_mix(chart: &BmsChart, sounds: &HashMap<WavId, Pcm>) -> Vec<[f32; 2]> {
    const RATE: usize = MIX_RATE;
    let timing = beetle_core::TimingModel::from_chart(chart);
    let starts: Vec<(f64, WavId)> = chart
        .notes
        .iter()
        .filter(|n| n.note_type != NoteType::LongNoteEnd)
        .filter_map(|n| {
            Some((
                timing.beat_to_time_seconds(n.measure, n.fraction),
                n.wav_id?,
            ))
        })
        .chain(
            chart
                .bgm_notes
                .iter()
                .map(|&(m, f, id)| (timing.beat_to_time_seconds(m, f), id)),
        )
        .collect();
    let end = starts
        .iter()
        .filter_map(|&(at, id)| {
            let pcm = sounds.get(&id)?;
            Some(at + pcm.channels[0].len() as f64 / pcm.rate.max(1) as f64)
        })
        .fold(0.0, f64::max);
    let frames = (end * RATE as f64) as usize + 1;
    let mut mix = vec![[0f32; 2]; frames];
    for (at, id) in starts {
        let Some(pcm) = sounds.get(&id) else {
            continue;
        };
        let left = &pcm.channels[0];
        let right = pcm.channels.get(1).unwrap_or(left);
        let first = ((at.max(0.0) * RATE as f64) as usize).min(frames);
        let out = &mut mix[first..];
        if pcm.rate as usize == RATE {
            for ((frame, &l), &r) in out.iter_mut().zip(left).zip(right) {
                frame[0] += l as f32;
                frame[1] += r as f32;
            }
            continue;
        }
        // Nearest earlier sample, in 32.32 fixed point.
        let step = ((pcm.rate as u64) << 32) / RATE as u64;
        let len = left.len().min(right.len()) as u64;
        let count = (((len << 32) / step.max(1)) as usize).min(out.len());
        let mut pos = 0u64;
        for frame in &mut out[..count] {
            let k = (pos >> 32) as usize;
            frame[0] += left[k] as f32;
            frame[1] += right[k] as f32;
            pos += step;
        }
    }
    mix
}

/// `BEETLE_DEV_MIX`: writes a disc chart's autoplay mix as the loader hears
/// it, at the song's gain and before the limiter, as `<name>_mix.wav`,
/// `<name>_bgm.wav` (the BGM stream alone) and `<name>_keys.wav`, and prints
/// how much of it passes full scale. For listening to what a disc plays.
pub(crate) fn write_mix(image: &str, key: &str, out: &std::path::Path) -> Result<(), String> {
    let mut source = DiscSource::open(image, key).map_err(|e| format!("{e:?}"))?;
    let chart = source
        .native_chart()
        .map_err(|e| format!("{e:?}"))?
        .ok_or("no chart")?;
    let sounds = source.decode_sounds(&chart);
    let gain = song_gain(&chart, &sounds);
    let bgm = source.bgm_id(&chart);
    let name = key.replace('/', "_");
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let parts: [(&str, Box<dyn Fn(&WavId) -> bool>); 3] = [
        ("mix", Box::new(|_| true)),
        ("bgm", Box::new(|id| Some(*id) == bgm)),
        ("keys", Box::new(|id| Some(*id) != bgm)),
    ];
    for (part, keep) in parts {
        let picked: HashMap<WavId, Pcm> = sounds
            .iter()
            .filter(|(id, _)| keep(id))
            .map(|(&id, pcm)| (id, pcm.clone()))
            .collect();
        let mix = autoplay_mix(&chart, &picked);
        let over = mix
            .iter()
            .filter(|f| f[0].abs().max(f[1].abs()) * gain > 32767.0)
            .count();
        println!(
            "{name} {part}: {} sounds, {:.1} s, gain {gain:.2}, over full scale {:.2}%",
            picked.len(),
            mix.len() as f64 / MIX_RATE as f64,
            over as f64 * 100.0 / mix.len().max(1) as f64
        );
        let mut wav = Vec::with_capacity(44 + mix.len() * 4);
        let bytes = (mix.len() * 4) as u32;
        wav.extend(b"RIFF");
        wav.extend((36 + bytes).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        for w in [
            16u32,
            0x0002_0001,
            MIX_RATE as u32,
            MIX_RATE as u32 * 4,
            0x0010_0004,
        ] {
            wav.extend(w.to_le_bytes());
        }
        wav.extend(b"data");
        wav.extend(bytes.to_le_bytes());
        for f in &mix {
            for c in f {
                wav.extend(((c * gain).clamp(-32768.0, 32767.0) as i16).to_le_bytes());
            }
        }
        std::fs::write(out.join(format!("{name}_{part}.wav")), wav).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// A native disc chart as the player's chart. Its sounds are named as the
/// reader names them (`NativeChart::sound_name`).
fn bms_chart(native: NativeChart) -> BmsChart {
    let mode = match native.mode {
        Some(KeyMode::Keys9) => PlayMode::Keys9,
        Some(KeyMode::Keys14) => PlayMode::Keys14,
        _ => PlayMode::Keys7,
    };
    let double = mode == PlayMode::Keys14;
    let mut chart = BmsChart {
        header: BmsHeader {
            title: native.title,
            play_level: native.level as u32,
            difficulty: Some(native.difficulty as u32),
            player: if double { 3 } else { 1 },
            declared_mode: Some(mode),
            bpm: native.initial_bpm,
            ..Default::default()
        },
        ..Default::default()
    };
    for (bar, &beats) in native.bar_beats.iter().enumerate() {
        if beats != 4.0 {
            chart.measure_lengths.insert(bar as u32, beats / 4.0);
        }
    }
    for &(bar, fraction, bpm) in &native.tempo_changes {
        chart.timing_events.push(TimingEvent {
            measure: bar as u32,
            fraction,
            kind: TimingEventKind::BpmChange(bpm),
        });
    }
    for &sound in &native.sounds {
        chart
            .header
            .wav_table
            .insert(WavId(sound), NativeChart::sound_name(sound));
    }
    const KEYS: [Lane; 9] = [
        Lane::Key1,
        Lane::Key2,
        Lane::Key3,
        Lane::Key4,
        Lane::Key5,
        Lane::Key6,
        Lane::Key7,
        Lane::Key8,
        Lane::Key9,
    ];
    const P2_KEYS: [Lane; 7] = [
        Lane::P2Key1,
        Lane::P2Key2,
        Lane::P2Key3,
        Lane::P2Key4,
        Lane::P2Key5,
        Lane::P2Key6,
        Lane::P2Key7,
    ];
    for note in &native.notes {
        let lane = match note.lane {
            n if mode == PlayMode::Keys9 => match KEYS.get(n as usize) {
                Some(&lane) => lane,
                None => continue,
            },
            n @ 0..=6 => KEYS[n as usize],
            7 => Lane::Scratch,
            n @ 8..=14 => P2_KEYS[n as usize - 8],
            15 => Lane::P2Scratch,
            _ => continue,
        };
        let wav_id = note.sound.map(WavId);
        chart.notes.push(NoteEvent {
            measure: note.bar,
            fraction: note.fraction,
            lane,
            wav_id,
            note_type: if note.end.is_some() {
                NoteType::LongNoteStart
            } else {
                NoteType::Tap
            },
        });
        if let Some((measure, fraction)) = note.end {
            chart.notes.push(NoteEvent {
                measure,
                fraction,
                lane,
                wav_id,
                note_type: NoteType::LongNoteEnd,
            });
        }
    }
    chart.bgm_notes = native
        .autos
        .iter()
        .map(|&(bar, fraction, sound)| (bar, fraction, WavId(sound)))
        .collect();
    chart.total_notes_count = chart.notes.len();
    chart.max_measure = native.bar_beats.len().saturating_sub(1) as u32;
    chart
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(level: i16) -> Pcm {
        Pcm {
            rate: 44100,
            channels: vec![vec![level; 44100]],
        }
    }

    fn chart_playing(ids: &[u16]) -> BmsChart {
        let mut chart = BmsChart::default();
        chart.header.bpm = 120.0;
        chart.bgm_notes = ids.iter().map(|&id| (0, 0.0, WavId(id))).collect();
        chart
    }

    #[test]
    fn a_song_whose_sounds_sum_past_full_scale_is_brought_to_the_limiter_threshold() {
        let sounds = HashMap::from([(WavId(1), tone(30000)), (WavId(2), tone(30000))]);
        let gain = song_gain(&chart_playing(&[1, 2]), &sounds);
        assert!((gain - 0.9 * 32768.0 / 60000.0).abs() < 1e-4, "{gain}");
    }

    #[test]
    fn a_song_that_never_gets_loud_plays_as_mastered() {
        let sounds = HashMap::from([(WavId(1), tone(10000)), (WavId(2), tone(10000))]);
        assert_eq!(song_gain(&chart_playing(&[1, 2]), &sounds), 1.0);
    }
}
