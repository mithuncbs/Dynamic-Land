//! The music card's wave: how loud the music is right now, smoothed so the
//! wave swells with each beat and settles after it, and the wave's shape.
//! The loudness itself is read from the speakers by `controls::audio::Meter`.

use windows::Foundation::Numerics::Vector2;

/// How fast the level rises to a louder sound and falls back (ms): quick up,
/// slower down, so a beat shows and then fades like a swell.
const ATTACK_MS: f32 = 55.0;
const RELEASE_MS: f32 = 240.0;
/// The loudest sound heard lately is what the wave scales itself to, so it
/// moves at any volume; this is how fast that memory fades (per ms) and the
/// least it is scaled to (so silence's hiss doesn't fill the wave).
const CEILING_FADE_PER_MS: f32 = 0.00015;
const CEILING_MIN: f32 = 0.06;
/// The longest gap that counts as one step (a stalled frame isn't a long beat).
const MAX_STEP_MS: u64 = 200;

/// Follows the music's loudness for the wave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    smooth: f32,
    ceiling: f32,
    at: Option<u64>,
}

impl Default for Level {
    fn default() -> Self {
        Level { smooth: 0.0, ceiling: CEILING_MIN, at: None }
    }
}

impl Level {
    /// Takes the speakers' peak (0 to 1) at `now_ms`; the loudness to show, 0 to 1.
    pub fn feed(&mut self, peak: f32, now_ms: u64) -> f32 {
        let peak = if peak.is_finite() { peak.clamp(0.0, 1.0) } else { 0.0 };
        let dt = self.at.map_or(0, |at| now_ms.saturating_sub(at).min(MAX_STEP_MS)) as f32;
        self.at = Some(now_ms);
        self.ceiling = (self.ceiling - CEILING_FADE_PER_MS * dt).max(peak).max(CEILING_MIN);
        let target = (peak / self.ceiling).clamp(0.0, 1.0);
        let tau = if target > self.smooth { ATTACK_MS } else { RELEASE_MS };
        self.smooth += (target - self.smooth) * (1.0 - (-dt / tau).exp());
        self.smooth.clamp(0.0, 1.0)
    }

    /// Forgets the loudness (the music stopped).
    pub fn reset(&mut self) {
        *self = Level::default();
    }
}

/// The closed outline of a wave filling the area from `x0` to `x1` down to
/// `bottom`: its surface is at `base` and rises and falls by `amp`, one
/// `wavelength` long, shifted by `phase` (radians) so it can travel.
pub fn wave_fill(x0: f32, x1: f32, bottom: f32, base: f32, amp: f32, wavelength: f32, phase: f32) -> Vec<Vector2> {
    const STEP: f32 = 4.0;
    if x1 <= x0 {
        return Vec::new();
    }
    let n = ((x1 - x0) / STEP).ceil() as usize;
    let k = std::f32::consts::TAU / wavelength.max(1.0);
    let mut pts: Vec<Vector2> = (0..=n)
        .map(|i| {
            let x = (x0 + i as f32 * STEP).min(x1);
            Vector2 { x, y: base - amp * ((x - x0) * k - phase).sin() }
        })
        .collect();
    pts.push(Vector2 { x: x1, y: bottom });
    pts.push(Vector2 { x: x0, y: bottom });
    pts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds `peak` every 16 ms for `ms`, from `from`; the last level.
    fn run(level: &mut Level, peak: f32, from: u64, ms: u64) -> f32 {
        let mut last = 0.0;
        let mut t = from;
        while t <= from + ms {
            last = level.feed(peak, t);
            t += 16;
        }
        last
    }

    #[test]
    fn a_loud_sound_lifts_the_wave_and_silence_lets_it_settle() {
        let mut l = Level::default();
        let up = run(&mut l, 0.8, 0, 600);
        assert!(up > 0.9, "a steady loud sound fills the wave: {up}");
        let down = run(&mut l, 0.0, 700, 2000);
        assert!(down < 0.05, "and silence empties it: {down}");
    }

    #[test]
    fn the_wave_moves_at_any_volume() {
        let mut quiet = Level::default();
        assert!(run(&mut quiet, 0.12, 0, 800) > 0.9, "quiet music still fills it");
        let mut hiss = Level::default();
        assert!(run(&mut hiss, 0.01, 0, 800) < 0.3, "but a hiss doesn't");
    }

    #[test]
    fn it_rises_faster_than_it_falls() {
        let mut a = Level::default();
        run(&mut a, 1.0, 0, 800);
        let rose = {
            let mut c = Level::default();
            run(&mut c, 1.0, 0, 100)
        };
        let fell = run(&mut a, 0.0, 900, 100);
        assert!(rose > 0.7, "up in 100 ms: {rose}");
        assert!(fell > 0.3, "still falling after 100 ms: {fell}");
    }

    #[test]
    fn odd_readings_stay_within_reach() {
        let mut l = Level::default();
        for p in [f32::NAN, -3.0, 9.0, f32::INFINITY] {
            let v = l.feed(p, 100);
            assert!((0.0..=1.0).contains(&v));
        }
        l.reset();
        assert_eq!(l, Level::default());
    }

    #[test]
    fn the_wave_is_a_closed_shape_down_to_the_bottom() {
        let pts = wave_fill(0.0, 100.0, 80.0, 40.0, 5.0, 50.0, 0.0);
        let n = pts.len();
        assert_eq!((pts[n - 2].x, pts[n - 2].y, pts[n - 1].x, pts[n - 1].y), (100.0, 80.0, 0.0, 80.0));
        assert!(pts[..n - 2].iter().all(|p| (35.0..=45.0).contains(&p.y)), "the surface stays within its swing");
        assert!(wave_fill(10.0, 10.0, 80.0, 40.0, 5.0, 50.0, 0.0).is_empty());
    }
}
