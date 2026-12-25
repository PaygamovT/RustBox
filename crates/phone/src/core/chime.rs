//! Short sounds of the panel itself: a timer that ran out, an alarm, a reminder. They are computed
//! instead of played from files, and [`crate::core::voice::Voice::speaker_block`] mixes them into
//! what the phone's speaker plays.

use std::f32::consts::TAU;

use rustbox_protocol::voice::VOICE_RATE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tune {
    /// Two soft notes: a reminder.
    Bell,
    /// Three quick rising notes, twice: a timer or an alarm.
    Alarm,
    /// The pet.
    Bloop,
}

/// A note: start in seconds, frequency in Hz, how fast it dies away.
type Note = (f32, f32, f32);

impl Tune {
    fn notes(self) -> &'static [Note] {
        match self {
            Tune::Bell => &[(0.0, 784.0, 3.0), (0.3, 1046.5, 2.6)],
            Tune::Alarm => &[
                (0.0, 880.0, 9.0),
                (0.15, 1108.7, 9.0),
                (0.3, 1318.5, 6.0),
                (0.85, 880.0, 9.0),
                (1.0, 1108.7, 9.0),
                (1.15, 1318.5, 4.5),
            ],
            Tune::Bloop => &[(0.0, 420.0, 22.0), (0.06, 640.0, 18.0)],
        }
    }

    /// Length in seconds, the fading end included.
    pub fn seconds(self) -> f32 {
        match self {
            Tune::Bell | Tune::Alarm => 2.4,
            Tune::Bloop => 0.4,
        }
    }

    /// The sound `t` seconds after its start, within -1..1.
    fn at(self, t: f32) -> f32 {
        let mut sum = 0.0;
        for (start, hz, decay) in self.notes() {
            let x = t - start;
            if x < 0.0 {
                continue;
            }
            // a few milliseconds of rise and fall, else it clicks
            let edge = (x / 0.004).min(1.0) * ((self.seconds() - t) / 0.05).clamp(0.0, 1.0);
            let p = TAU * hz * x;
            let fade = (-decay * x).exp();
            sum +=
                edge * fade * (p.sin() + 0.35 * fade * (2.0 * p).sin() + 0.12 * (3.01 * p).sin());
        }
        (sum * 0.5).clamp(-1.0, 1.0)
    }
}

/// At most one sound at a time; a new one replaces it.
#[derive(Debug, Default)]
pub struct Player {
    /// Tune, volume (0..1) and samples already played.
    now: Option<(Tune, f32, usize)>,
}

impl Player {
    pub fn start(&mut self, tune: Tune, volume: f32) {
        self.now = Some((tune, volume.clamp(0.0, 1.0), 0));
    }

    /// Add the next samples to `out`.
    pub fn mix(&mut self, out: &mut [i16]) {
        let Some((tune, volume, played)) = &mut self.now else {
            return;
        };
        for s in out {
            let v = tune.at(*played as f32 / VOICE_RATE as f32) * *volume * f32::from(i16::MAX);
            *s = (f32::from(*s) + v).clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
            *played += 1;
        }
        if *played as f32 >= tune.seconds() * VOICE_RATE as f32 {
            self.now = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(tune: Tune, volume: f32) -> Vec<i16> {
        let mut p = Player::default();
        p.start(tune, volume);
        let mut all = Vec::new();
        while p.now.is_some() {
            let mut block = [0i16; 480];
            p.mix(&mut block);
            all.extend(block);
        }
        all
    }

    #[test]
    fn tunes_are_heard_and_end_quietly() {
        for tune in [Tune::Bell, Tune::Alarm, Tune::Bloop] {
            let s = play(tune, 1.0);
            let secs = s.len() as f32 / VOICE_RATE as f32;
            assert!((secs - tune.seconds()).abs() < 0.02, "{tune:?}: {secs}");
            let loud = |part: &[i16]| part.iter().map(|v| i32::from(v.abs())).max().unwrap_or(0);
            assert!(loud(&s) > 12_000, "{tune:?}: {}", loud(&s));
            assert!(
                loud(&s[s.len() - 480..]) < 900,
                "{tune:?} ends with a click"
            );
            // no jumps: neighbouring samples of the start are close
            assert!(s[..48]
                .windows(2)
                .all(|w| (i32::from(w[0]) - i32::from(w[1])).abs() < 4_000));
        }
        assert!(play(Tune::Bell, 0.0).iter().all(|v| *v == 0));
    }

    #[test]
    fn a_sound_is_added_to_what_plays() {
        let mut p = Player::default();
        let mut block = [100i16; 480];
        p.mix(&mut block);
        assert_eq!(block, [100i16; 480], "silence adds nothing");
        p.start(Tune::Alarm, 1.0);
        let mut block = [i16::MAX; 480];
        p.mix(&mut block);
        assert!(
            block.iter().any(|v| *v < i16::MAX) && block.iter().all(|v| *v > 0),
            "no wrap-around"
        );
    }
}
