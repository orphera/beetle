//! Presentation-only polish for the menus and the way into a song: screen
//! transitions (a shutter wipe, or a plain fade under the reduced-motion
//! style), the reveal of the play lane the load finishes on, and one toast at
//! a time.
//! Nothing here reads or advances the audio clock or the judge (INV-1): these
//! timings only choose what is drawn over a frame that is already rendered.
//! The Gameplay reveal never delays gameplay time, READY, judgement or input.

use std::time::{Duration, Instant};

pub use beetle_render::ToastKind;
use beetle_render::{
    motion::{ease_out_cubic, ease_out_quad},
    ShutterPhase,
};

use crate::state::{AppScreen, AppState};

/// Length of the plain fade-in from the background after a screen change.
pub const FADE_SECONDS: f32 = 0.2;
/// Shutter: the panels cover the new screen from its first frame and open over
/// this long (reveal only, like the Gameplay reveal, so the destination never
/// shows uncovered).
pub const SHUTTER_SECONDS: f32 = 0.35;
/// Loading card -> lane: the panels uncover the play lane the load goes on on.
pub const GAMEPLAY_REVEAL_SECONDS: f32 = 0.25;
/// Toast: slide and fade in, stay, then fade out.
const TOAST_IN: f32 = 0.15;
const TOAST_STAY: f32 = 2.5;
const TOAST_STAY_LONG: f32 = 8.0;
const TOAST_OUT: f32 = 0.3;
/// Frame pacing while something animates (about 60 Hz).
pub const FRAME: Duration = Duration::from_millis(16);

/// How screen changes are presented. `Shutter` is the default; `Fade` is the
/// plain background fade that Reduce Motion selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransitionStyle {
    #[default]
    Shutter,
    Fade,
}

/// The transition style for the Reduce Motion setting: the plain fade when on.
pub fn style_for(reduce_motion: bool) -> TransitionStyle {
    if reduce_motion {
        TransitionStyle::Fade
    } else {
        TransitionStyle::Shutter
    }
}

/// The overlay a screen change plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    /// Plain fade-in from the background.
    Fade,
    /// Shutter wipe: the panels start covering the new screen and open.
    Shutter,
    /// Reveal only, over the first frames of Gameplay.
    GameplayReveal,
}

/// What is drawn over the current frame, if anything.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Overlay {
    /// Background alpha: 1 covers the frame, 0 is clear.
    Fade(f32),
    Shutter(ShutterPhase),
    GameplayReveal(ShutterPhase),
}

/// Screens the fade-in plays on. Boot is the first screen and has no fade;
/// Gameplay never fades in on its own (its reveal comes from Loading).
pub fn fades_in(screen: AppScreen) -> bool {
    matches!(
        screen,
        AppScreen::Title
            | AppScreen::SongSelect
            | AppScreen::KeyConfig
            | AppScreen::Settings
            | AppScreen::Loading
            | AppScreen::Result
    )
}

/// Screens that draw toasts. Gameplay, Loading and Boot never do.
pub fn shows_toasts(screen: AppScreen) -> bool {
    matches!(
        screen,
        AppScreen::SongSelect | AppScreen::KeyConfig | AppScreen::Settings | AppScreen::Result
    )
}

/// The overlay for a change from `from` to `to`, or `None` for a plain cut.
/// The shutter joins SongSelect with Settings, Key Config, Result and Loading
/// (both ways for the first three), and the title with SongSelect, Settings
/// and Key Config (both ways). Loading -> Gameplay is a cut: the lane is
/// already on screen (revealed by `ScreenEntry::reveal_lane`). Every other
/// change keeps the menu fade-in on its destination.
pub fn transition_for(
    from: AppScreen,
    to: AppScreen,
    style: TransitionStyle,
) -> Option<Transition> {
    if from == AppScreen::Loading && to == AppScreen::Gameplay {
        return None;
    }
    let shutter_pair = matches!(
        (from, to),
        (
            AppScreen::SongSelect,
            AppScreen::Settings | AppScreen::KeyConfig | AppScreen::Result | AppScreen::Loading,
        ) | (
            AppScreen::Title,
            AppScreen::SongSelect | AppScreen::Settings | AppScreen::KeyConfig,
        ) | (
            AppScreen::Settings | AppScreen::KeyConfig | AppScreen::Result,
            AppScreen::SongSelect,
        ) | (AppScreen::Settings | AppScreen::KeyConfig, AppScreen::Title,)
    );
    if shutter_pair && style == TransitionStyle::Shutter {
        return Some(Transition::Shutter);
    }
    fades_in(to).then_some(Transition::Fade)
}

/// Overlay alpha `elapsed` seconds after a fade-in started: 1 (the background
/// covers the screen) easing to 0, `None` once it is over.
pub fn fade_alpha_at(elapsed: f32) -> Option<f32> {
    if elapsed >= FADE_SECONDS {
        return None;
    }
    let t = (elapsed / FADE_SECONDS).max(0.0);
    Some(1.0 - ease_out_cubic(t))
}

/// The shutter's phase `elapsed` seconds after the screen was entered: fully
/// covered at the start, then opening; `None` once it is over. There is no
/// cover-out pass, because the overlay is drawn after the new screen is already
/// rendered.
pub fn shutter_phase_at(elapsed: f32) -> Option<ShutterPhase> {
    let elapsed = elapsed.max(0.0);
    (elapsed < SHUTTER_SECONDS).then(|| ShutterPhase::Reveal(elapsed / SHUTTER_SECONDS))
}

/// The Gameplay reveal's phase `elapsed` seconds after Gameplay was entered:
/// starts fully covered and uncovers; `None` once it is over.
pub fn gameplay_reveal_phase_at(elapsed: f32) -> Option<ShutterPhase> {
    let elapsed = elapsed.max(0.0);
    (elapsed < GAMEPLAY_REVEAL_SECONDS)
        .then(|| ShutterPhase::Reveal(elapsed / GAMEPLAY_REVEAL_SECONDS))
}

/// Where a toast is in its life.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToastPose {
    pub alpha: f32,
    /// 0 raised a little, 1 in place.
    pub slide: f32,
}

/// The pose of a `Normal` toast `elapsed` seconds after it was shown; `None` once gone.
#[cfg(test)]
pub fn toast_pose(elapsed: f32) -> Option<ToastPose> {
    toast_pose_with(elapsed, ToastLife::Normal)
}

/// How long a toast stays in place before it fades.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ToastLife {
    /// About two and a half seconds.
    Normal,
    /// Long enough to read and click (an install summary with songs skipped).
    Long,
    /// Until it is replaced (install progress).
    Held,
}

/// The pose of a toast with `life`, `elapsed` seconds after it was shown.
pub fn toast_pose_with(elapsed: f32, life: ToastLife) -> Option<ToastPose> {
    let elapsed = elapsed.max(0.0);
    let stay = match life {
        ToastLife::Normal => TOAST_STAY,
        ToastLife::Long => TOAST_STAY_LONG,
        ToastLife::Held => f32::INFINITY,
    };
    let stay_end = TOAST_IN + stay;
    if elapsed < TOAST_IN {
        let t = elapsed / TOAST_IN;
        Some(ToastPose {
            alpha: ease_out_quad(t),
            slide: ease_out_cubic(t),
        })
    } else if elapsed < stay_end {
        Some(ToastPose {
            alpha: 1.0,
            slide: 1.0,
        })
    } else if elapsed < stay_end + TOAST_OUT {
        // Quadratic falloff so the last frame drawn before the end is already invisible.
        let t = (elapsed - stay_end) / TOAST_OUT;
        Some(ToastPose {
            alpha: (1.0 - t) * (1.0 - t),
            slide: 1.0,
        })
    } else {
        None
    }
}

/// The screen the app is on, when it was entered, and the transition that
/// entry plays. The only place entry times are recorded: `sync` notices a
/// changed screen.
#[derive(Debug, Clone, Copy)]
pub struct ScreenEntry {
    screen: AppScreen,
    entered_at: Instant,
    transition: Option<Transition>,
    style: TransitionStyle,
}

impl ScreenEntry {
    pub fn new(screen: AppScreen, now: Instant) -> Self {
        Self {
            screen,
            entered_at: now,
            transition: None,
            style: TransitionStyle::default(),
        }
    }

    /// The style the next screen change plays with.
    pub fn set_style(&mut self, style: TransitionStyle) {
        self.style = style;
    }

    /// Records `screen` as the current one. Returns `true` when it changed.
    pub fn sync(&mut self, screen: AppScreen, now: Instant) -> bool {
        if screen == self.screen {
            return false;
        }
        self.transition = transition_for(self.screen, screen, self.style);
        self.screen = screen;
        self.entered_at = now;
        true
    }

    /// The loading card gives way to the play lane on the same screen: the
    /// reveal plays over the lane from `now` (a plain fade under `Fade`).
    pub fn reveal_lane(&mut self, now: Instant) {
        self.transition = Some(match self.style {
            TransitionStyle::Shutter => Transition::GameplayReveal,
            TransitionStyle::Fade => Transition::Fade,
        });
        self.entered_at = now;
    }

    /// The overlay to draw on the current frame, if its entry transition is still running.
    pub fn overlay(&self, now: Instant) -> Option<Overlay> {
        let elapsed = now.saturating_duration_since(self.entered_at).as_secs_f32();
        match self.transition? {
            Transition::Fade => fade_alpha_at(elapsed).map(Overlay::Fade),
            Transition::Shutter => shutter_phase_at(elapsed).map(Overlay::Shutter),
            Transition::GameplayReveal => {
                gameplay_reveal_phase_at(elapsed).map(Overlay::GameplayReveal)
            }
        }
    }
}

/// The one toast on screen, if any.
#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub shown_at: Instant,
    pub life: ToastLife,
    /// A click on it goes to `install::toast_clicked`.
    pub clickable: bool,
}

/// Puts `text` in the toast slot; a toast already there is replaced.
pub fn set_toast(slot: &mut Option<Toast>, kind: ToastKind, text: String, now: Instant) {
    *slot = Some(Toast {
        text,
        kind,
        shown_at: now,
        life: ToastLife::Normal,
        clickable: false,
    });
}

/// Shows a toast over the menus (replacing one that is showing) and asks for a frame.
pub fn show_toast(state: &mut AppState, kind: ToastKind, text: impl Into<String>) {
    set_toast(&mut state.toast, kind, text.into(), Instant::now());
    state.window.request_redraw();
}

/// Shows a toast that stays for `life` and can be clicked. A held toast
/// showing already only has its text changed, so it does not slide in again.
pub fn show_lasting_toast(state: &mut AppState, kind: ToastKind, text: String, life: ToastLife) {
    let now = Instant::now();
    let shown_at = match &state.toast {
        Some(t) if t.life == ToastLife::Held && life == ToastLife::Held => t.shown_at,
        _ => now,
    };
    state.toast = Some(Toast {
        text,
        kind,
        shown_at,
        life,
        clickable: true,
    });
    state.window.request_redraw();
}

impl AppState {
    /// Records a change of screen. Called before drawing and every loop turn.
    pub fn sync_screen_entry(&mut self) {
        self.screen_entry.set_style(style_for(self.reduce_motion));
        if self.screen_entry.sync(self.screen, Instant::now()) {
            crate::menu_audio::sync_with_screen(self);
            if self.screen == AppScreen::SongSelect {
                if let Some(text) = self.pending_uninstalled_toast.take() {
                    show_toast(self, ToastKind::Info, text);
                }
            }
        }
        // Plugins load when first wanted (often by the library scan), so
        // this is looked at every turn, and kept until a menu can show it.
        if shows_toasts(self.screen) {
            if let Some(file) = crate::sources::take_stale_plugin() {
                let text = beetle_render::strings::fill(
                    beetle_render::strings::TOAST_STALE_PLUGIN(),
                    &[&file],
                );
                show_toast(self, ToastKind::Error, text);
            }
        }
    }

    /// The toast's pose now, if a toast is showing on the current screen.
    pub fn toast_pose_now(&self, now: Instant) -> Option<ToastPose> {
        if !shows_toasts(self.screen) {
            return None;
        }
        let toast = self.toast.as_ref()?;
        toast_pose_with(
            now.saturating_duration_since(toast.shown_at).as_secs_f32(),
            toast.life,
        )
    }

    /// Whether a transition or a toast is on screen now (frames keep coming).
    pub fn presentation_animating(&self, now: Instant) -> bool {
        self.screen_entry.overlay(now).is_some() || self.toast_pose_now(now).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(from: f32, to: f32, step: f32, f: impl Fn(f32) -> Option<f32>) -> Vec<f32> {
        let mut out = Vec::new();
        let mut t = from;
        while t <= to + 1e-6 {
            out.push(f(t).unwrap_or(-1.0));
            t += step;
        }
        out
    }

    #[test]
    fn fade_starts_covered_eases_out_and_ends() {
        assert_eq!(fade_alpha_at(0.0), Some(1.0));
        assert_eq!(fade_alpha_at(FADE_SECONDS), None);
        assert_eq!(fade_alpha_at(FADE_SECONDS + 1.0), None);
        // Ease-out: well past half the alpha is gone at the midpoint.
        let mid = fade_alpha_at(FADE_SECONDS / 2.0).unwrap();
        assert!(mid < 0.5 && mid > 0.0, "mid = {mid}");
        // Monotone falling until the end.
        let alphas = sample(0.0, FADE_SECONDS, 0.005, fade_alpha_at);
        let visible: Vec<f32> = alphas.iter().copied().filter(|a| *a >= 0.0).collect();
        assert!(visible.windows(2).all(|w| w[1] <= w[0]), "{visible:?}");
        // The last drawn frame is essentially transparent.
        assert!(*visible.last().unwrap() < 0.01);
    }

    #[test]
    fn shutter_is_reveal_only_and_starts_covered() {
        assert!((SHUTTER_SECONDS - 0.35).abs() < 1e-6);
        // Entry is fully covered: the destination never shows before the panels open.
        assert_eq!(shutter_phase_at(0.0), Some(ShutterPhase::Reveal(0.0)));
        assert_eq!(shutter_phase_at(SHUTTER_SECONDS), None);
        assert_eq!(shutter_phase_at(SHUTTER_SECONDS + 1.0), None);
        // Opens monotonically from covered to clear and never cover again.
        let reveal: Vec<f32> = (0..=40)
            .map(|i| {
                let t = SHUTTER_SECONDS * i as f32 / 40.0;
                match shutter_phase_at(t.min(SHUTTER_SECONDS - 1e-4)) {
                    Some(ShutterPhase::Reveal(v)) => v,
                    other => panic!("not revealing: {other:?}"),
                }
            })
            .collect();
        assert!(reveal.windows(2).all(|w| w[1] >= w[0]), "{reveal:?}");
    }

    #[test]
    fn gameplay_reveal_starts_covered_and_lasts_250_ms() {
        assert_eq!(
            gameplay_reveal_phase_at(0.0),
            Some(ShutterPhase::Reveal(0.0))
        );
        assert!(gameplay_reveal_phase_at(GAMEPLAY_REVEAL_SECONDS / 2.0).is_some());
        assert_eq!(gameplay_reveal_phase_at(GAMEPLAY_REVEAL_SECONDS), None);
        assert!((GAMEPLAY_REVEAL_SECONDS - 0.25).abs() < 1e-6);
    }

    #[test]
    fn style_selection_per_screen_pair() {
        use AppScreen::*;
        let shutter = TransitionStyle::Shutter;
        for (from, to) in [
            (SongSelect, Settings),
            (SongSelect, KeyConfig),
            (SongSelect, Result),
            (SongSelect, Loading),
            (Settings, SongSelect),
            (KeyConfig, SongSelect),
            (Result, SongSelect),
            (Title, SongSelect),
            (Title, Settings),
            (Title, KeyConfig),
            (Settings, Title),
            (KeyConfig, Title),
        ] {
            assert_eq!(
                transition_for(from, to, shutter),
                Some(Transition::Shutter),
                "{from:?} -> {to:?}"
            );
        }
        // Boot -> Title fades in like the other menus; Title -> Gameplay is not a pair.
        assert_eq!(transition_for(Boot, Title, shutter), Some(Transition::Fade));
        assert_eq!(
            transition_for(Title, Result, shutter),
            Some(Transition::Fade)
        );
        assert!(fades_in(Title));
        // The lane is already up when the play starts: a cut.
        assert_eq!(transition_for(Loading, Gameplay, shutter), None);
        // Boot -> SongSelect stays a plain fade; so do the other changes.
        assert_eq!(
            transition_for(Boot, SongSelect, shutter),
            Some(Transition::Fade)
        );
        assert_eq!(
            transition_for(Gameplay, Result, shutter),
            Some(Transition::Fade)
        );
        assert_eq!(
            transition_for(Result, Loading, shutter),
            Some(Transition::Fade)
        );
        assert_eq!(
            transition_for(Gameplay, Settings, shutter),
            Some(Transition::Fade)
        );
        // Reduced-motion style: plain fades everywhere a shutter or reveal would play.
        let fade = TransitionStyle::Fade;
        assert_eq!(
            transition_for(SongSelect, Loading, fade),
            Some(Transition::Fade)
        );
        assert_eq!(transition_for(Loading, Gameplay, fade), None);
        // A cut where nothing fades in (into Gameplay from a menu).
        assert_eq!(transition_for(SongSelect, Gameplay, shutter), None);
    }

    #[test]
    fn reduce_motion_swaps_the_shutter_for_the_plain_fade() {
        use AppScreen::*;
        assert_eq!(style_for(false), TransitionStyle::Shutter);
        assert_eq!(style_for(true), TransitionStyle::Fade);
        // The shutter pairs that the setting turns into a fade.
        for (from, to) in [
            (SongSelect, Settings),
            (Title, SongSelect),
            (Settings, Title),
        ] {
            assert_eq!(
                transition_for(from, to, style_for(false)),
                Some(Transition::Shutter),
                "{from:?} -> {to:?} shutters by default"
            );
            assert_eq!(
                transition_for(from, to, style_for(true)),
                Some(Transition::Fade),
                "{from:?} -> {to:?} fades under Reduce Motion"
            );
        }
    }

    #[test]
    fn overlays_follow_the_entry_transition() {
        let t0 = Instant::now();
        let mut entry = ScreenEntry::new(AppScreen::SongSelect, t0);
        assert!(entry.sync(AppScreen::Settings, t0));
        assert_eq!(
            entry.overlay(t0),
            Some(Overlay::Shutter(ShutterPhase::Reveal(0.0)))
        );
        let end = t0 + Duration::from_secs_f32(SHUTTER_SECONDS + 0.01);
        assert_eq!(entry.overlay(end), None);

        assert!(entry.sync(AppScreen::Loading, end));
        assert_eq!(entry.overlay(end), Some(Overlay::Fade(1.0)));

        // The card gives way to the lane: the reveal plays over it.
        let t1 = end + Duration::from_secs(1);
        entry.reveal_lane(t1);
        assert_eq!(
            entry.overlay(t1),
            Some(Overlay::GameplayReveal(ShutterPhase::Reveal(0.0)))
        );
        assert_eq!(entry.overlay(t1 + Duration::from_millis(300)), None);
        // The play starts on the lane already shown: a cut.
        let t2 = t1 + Duration::from_secs(1);
        assert!(entry.sync(AppScreen::Gameplay, t2));
        assert_eq!(entry.overlay(t2), None);
    }

    #[test]
    fn boot_fades_and_gameplay_never_fades_in_on_its_own() {
        let t0 = Instant::now();
        let mut entry = ScreenEntry::new(AppScreen::Boot, t0);
        assert_eq!(entry.overlay(t0), None, "Boot does not fade");
        assert!(entry.sync(AppScreen::SongSelect, t0));
        assert_eq!(entry.overlay(t0), Some(Overlay::Fade(1.0)));
        assert!(entry.sync(AppScreen::Gameplay, t0));
        assert_eq!(entry.overlay(t0), None);
    }

    #[test]
    fn screen_entry_resets_only_when_the_screen_changes() {
        let t0 = Instant::now();
        let later = t0 + Duration::from_millis(300);
        let mut entry = ScreenEntry::new(AppScreen::Boot, t0);
        assert!(
            !entry.sync(AppScreen::Boot, later),
            "same screen: no change"
        );
        assert_eq!(entry.overlay(later), None, "Boot does not fade");
        assert!(entry.sync(AppScreen::SongSelect, later));
        assert_eq!(entry.overlay(later), Some(Overlay::Fade(1.0)));
        let mid = later + Duration::from_millis(100);
        assert!(!entry.sync(AppScreen::SongSelect, mid));
        assert!(
            matches!(entry.overlay(mid), Some(Overlay::Fade(a)) if a < 1.0),
            "entry time kept"
        );
    }

    #[test]
    fn toast_rises_holds_then_fades_out() {
        assert_eq!(toast_pose(0.0).unwrap().alpha, 0.0);
        assert_eq!(toast_pose(0.0).unwrap().slide, 0.0);
        let full = toast_pose(TOAST_IN).unwrap();
        assert_eq!((full.alpha, full.slide), (1.0, 1.0));

        // Rising phase: alpha and slide grow.
        let rise = sample(0.0, TOAST_IN, 0.01, |t| toast_pose(t).map(|p| p.alpha));
        assert!(rise.windows(2).all(|w| w[1] >= w[0]), "{rise:?}");
        let slide = sample(0.0, TOAST_IN, 0.01, |t| toast_pose(t).map(|p| p.slide));
        assert!(slide.windows(2).all(|w| w[1] >= w[0]), "{slide:?}");

        // Hold: fully visible and in place for about 2.5 s.
        for t in [TOAST_IN, 1.0, TOAST_IN + TOAST_STAY - 0.01] {
            let p = toast_pose(t).unwrap();
            assert_eq!((p.alpha, p.slide), (1.0, 1.0), "at {t}");
        }

        // Fade-out: falling until gone.
        let end = TOAST_IN + TOAST_STAY + TOAST_OUT;
        let fall = sample(TOAST_IN + TOAST_STAY, end, 0.01, |t| {
            toast_pose(t).map(|p| p.alpha)
        });
        let visible: Vec<f32> = fall.iter().copied().filter(|a| *a >= 0.0).collect();
        assert!(visible.windows(2).all(|w| w[1] <= w[0]), "{visible:?}");
        assert!(*visible.last().unwrap() < 0.01, "last frame invisible");
        assert_eq!(toast_pose(end), None);
        assert_eq!(toast_pose(end + 1.0), None);
    }

    #[test]
    fn a_held_toast_stays_and_a_long_one_outlasts_the_normal() {
        assert_eq!(
            toast_pose_with(3600.0, ToastLife::Held),
            Some(ToastPose {
                alpha: 1.0,
                slide: 1.0
            })
        );
        let after_normal = TOAST_IN + TOAST_STAY + TOAST_OUT + 0.1;
        assert_eq!(toast_pose_with(after_normal, ToastLife::Normal), None);
        assert!(toast_pose_with(after_normal, ToastLife::Long).is_some());
        assert_eq!(
            toast_pose_with(TOAST_IN + TOAST_STAY_LONG + TOAST_OUT, ToastLife::Long),
            None
        );
    }

    #[test]
    fn a_new_toast_replaces_the_one_showing() {
        let t0 = Instant::now();
        let mut slot = None;
        set_toast(&mut slot, ToastKind::Info, "first".into(), t0);
        let t1 = t0 + Duration::from_millis(500);
        set_toast(&mut slot, ToastKind::Error, "second".into(), t1);
        let toast = slot.as_ref().unwrap();
        assert_eq!(toast.text, "second");
        assert_eq!(toast.kind, ToastKind::Error);
        assert_eq!(toast.shown_at, t1, "its own timer restarts");
    }

    #[test]
    fn toasts_show_only_on_menus() {
        assert!(shows_toasts(AppScreen::SongSelect));
        assert!(shows_toasts(AppScreen::KeyConfig));
        assert!(shows_toasts(AppScreen::Settings));
        assert!(shows_toasts(AppScreen::Result));
        assert!(!shows_toasts(AppScreen::Gameplay));
        assert!(!shows_toasts(AppScreen::Loading));
        assert!(!shows_toasts(AppScreen::Boot));
    }
}
