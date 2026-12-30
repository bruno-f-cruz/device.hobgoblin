const OUTPUTS: usize = 8;
const HARDWARE_MASK: u8 = 0xA8; // GP18, GP20 and GP22 have independent PWM slices.
const MIN_SOFTWARE_PERIOD: u32 = 500;
const MIN_HARDWARE_PERIOD: u32 = 10;
const MAX_EVENT_RATE: u32 = 4_000;

#[derive(Clone, Copy)]
struct Train {
    params: [u32; 3],
    generation: u32,
    remaining: u32,
    edge_at: u64,
    falling: bool,
    stopped_at: Option<u64>,
}

impl Train {
    const IDLE: Self = Self {
        params: [0; 3],
        generation: 0,
        remaining: 0,
        edge_at: 0,
        falling: false,
        stopped_at: None,
    };

    fn running(&self) -> bool {
        self.params[0] != 0
    }
}

pub struct Outputs {
    level: u8,
    event_mask: u8,
    pending_stops: u8,
    trains: [Train; OUTPUTS],
}

impl Default for Outputs {
    fn default() -> Self {
        Self::new()
    }
}

impl Outputs {
    pub const fn new() -> Self {
        Self {
            level: 0,
            event_mask: u8::MAX,
            pending_stops: 0,
            trains: [Train::IDLE; OUTPUTS],
        }
    }

    /// Levels driven through GPIO. PWM pin levels are read from the hardware.
    pub fn level(&self) -> u8 {
        self.level
    }

    pub fn set(&mut self, mask: u8) {
        self.stop(mask);
        self.level |= mask;
    }

    pub fn clear(&mut self, mask: u8) {
        self.stop(mask);
        self.level &= !mask;
    }

    pub fn toggle(&mut self, mask: u8) {
        self.stop(mask);
        self.level ^= mask;
    }

    pub fn state(&mut self, mask: u8) {
        self.stop(u8::MAX);
        self.level = mask;
    }

    fn stop(&mut self, mask: u8) {
        for (index, train) in self.trains.iter_mut().enumerate() {
            let output = 1 << index;
            if mask & output != 0 && train.running() {
                train.params[0] = 0;
                train.stopped_at = None;
                self.pending_stops |= output;
            }
        }
    }

    pub fn train(&mut self, index: usize, params: [u32; 3], now: u64) -> bool {
        if index >= OUTPUTS {
            return false;
        }

        let output = 1 << index;
        let [width, period, count] = params;
        let hardware_allowed =
            HARDWARE_MASK & output != 0 && self.event_mask & output == 0 && count == 0;
        let min_period = if hardware_allowed {
            MIN_HARDWARE_PERIOD
        } else {
            MIN_SOFTWARE_PERIOD
        };

        if width != 0
            && (width > period
                || period < min_period
                || self.event_rate(self.event_mask, Some((index, period))) > MAX_EVENT_RATE)
        {
            return false;
        }

        self.pending_stops &= !output;
        self.level &= !output;
        self.trains[index] = Train {
            params,
            generation: self.trains[index].generation.wrapping_add(1),
            remaining: count,
            edge_at: now,
            ..Train::IDLE
        };
        true
    }

    pub fn enable(&mut self, mask: u8) -> bool {
        for (index, train) in self.trains.iter().enumerate() {
            if mask & (1 << index) != 0 && train.running() && train.params[1] < MIN_SOFTWARE_PERIOD
            {
                return false;
            }
        }
        if self.event_rate(mask, None) > MAX_EVENT_RATE {
            return false;
        }

        self.event_mask = mask;
        true
    }

    fn event_rate(&self, mask: u8, replacement: Option<(usize, u32)>) -> u32 {
        let mut rate = 0;
        for (index, train) in self.trains.iter().enumerate() {
            if mask & (1 << index) == 0 {
                continue;
            }
            if let Some((replaced, period)) = replacement
                && index == replaced
            {
                rate += 1_000_000 / period;
                continue;
            }
            if train.running() {
                rate += 1_000_000 / train.params[1];
            }
        }
        rate
    }

    /// The last accepted parameters, with a zero width once the train stops.
    pub fn params(&self, index: usize) -> [u32; 3] {
        self.trains[index].params
    }

    pub fn event_mask(&self) -> u8 {
        self.event_mask
    }

    /// Lines currently driven by a hardware PWM train.
    pub fn hardware_mask(&self) -> u8 {
        (0..OUTPUTS)
            .filter(|&index| self.hardware(index).is_some())
            .fold(0, |mask, index| mask | (1 << index))
    }

    pub fn hardware(&self, index: usize) -> Option<[u32; 3]> {
        let train = self.trains.get(index)?;
        (train.running() && train.params[1] < MIN_SOFTWARE_PERIOD).then_some(train.params)
    }

    /// Identifies successive writes even when their waveform parameters match.
    pub fn hardware_generation(&self, index: usize) -> u32 {
        self.trains[index].generation
    }

    pub fn update(&mut self, now: u64, mut emit: impl FnMut(usize, u64)) {
        for (index, train) in self.trains.iter_mut().enumerate() {
            let [width, period, count] = train.params;
            if width == 0 || period < MIN_SOFTWARE_PERIOD || now < train.edge_at {
                continue;
            }

            // Make at most one transition per pass. Late service extends the
            // current interval and preserves the full width of the next pulse.
            let output = 1 << index;
            if train.falling {
                self.level &= !output;
                train.falling = false;
                if count != 0 && train.remaining == 0 {
                    train.params[0] = 0;
                    train.stopped_at = Some(now);
                    self.pending_stops |= output;
                } else {
                    train.edge_at = now.saturating_add(u64::from(period - width));
                }
                continue;
            }

            self.level |= output;
            if self.event_mask & output != 0 {
                emit(index, now);
            }
            if train.remaining != 0 {
                train.remaining -= 1;
            }
            train.falling = width < period || (count != 0 && train.remaining == 0);
            train.edge_at = now.saturating_add(u64::from(width));
        }
    }

    pub fn take_stop(&mut self) -> Option<(usize, [u32; 3])> {
        self.take_timed_stop()
            .map(|(index, params, _)| (index, params))
    }

    /// The timestamp is present for a naturally completed train.
    pub fn take_timed_stop(&mut self) -> Option<(usize, [u32; 3], Option<u64>)> {
        if self.pending_stops == 0 {
            return None;
        }
        let index = self.pending_stops.trailing_zeros() as usize;
        self.pending_stops &= !(1 << index);
        let train = &self.trains[index];
        Some((index, train.params, train.stopped_at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finite_train_reports_rises_and_falls_after_its_final_width() {
        let mut outputs = Outputs::new();
        let mut rises = Vec::new();
        assert!(outputs.train(0, [200, 500, 2], 10));

        outputs.update(10, |index, now| rises.push((index, now)));
        assert_eq!(outputs.level(), 1);
        outputs.update(209, |_, _| panic!("unexpected rise"));
        assert_eq!(outputs.level(), 1);
        outputs.update(210, |_, _| panic!("unexpected rise"));
        assert_eq!(outputs.level(), 0);
        outputs.update(510, |index, now| rises.push((index, now)));
        assert_eq!(outputs.level(), 1);
        assert_eq!(outputs.take_stop(), None);
        outputs.update(710, |_, _| panic!("unexpected rise"));
        assert_eq!(outputs.level(), 0);
        assert_eq!(outputs.take_timed_stop(), Some((0, [0, 500, 2], Some(710))));
        assert_eq!(outputs.take_stop(), None);
        assert_eq!(rises, [(0, 10), (0, 510)]);
    }

    #[test]
    fn full_duty_stays_high_between_logical_rises() {
        let mut outputs = Outputs::new();
        assert!(outputs.train(1, [500, 500, 2], 0));
        for now in [0, 500] {
            let mut rises = 0;
            outputs.update(now, |index, timestamp| {
                assert_eq!((index, timestamp), (1, now));
                rises += 1;
            });
            assert_eq!(rises, 1);
            assert_eq!(outputs.level(), 0b10);
        }
        outputs.update(1000, |_, _| panic!("unexpected rise"));
        assert_eq!(outputs.level(), 0);
        assert_eq!(outputs.take_stop(), Some((1, [0, 500, 2])));
    }

    #[test]
    fn delayed_polls_preserve_count_without_catch_up() {
        let mut outputs = Outputs::new();
        assert!(outputs.train(0, [200, 500, 2], 0));
        outputs.update(50_000, |_, now| assert_eq!(now, 50_000));
        assert_eq!(outputs.level(), 1);
        outputs.update(60_000, |_, _| panic!("unexpected rise"));
        assert_eq!(outputs.level(), 0);
        assert_eq!(outputs.take_stop(), None);
        outputs.update(60_300, |_, now| assert_eq!(now, 60_300));
        outputs.update(60_500, |_, _| panic!("unexpected rise"));
        assert_eq!(outputs.take_stop(), Some((0, [0, 500, 2])));
    }

    #[test]
    fn event_rate_uses_running_reported_trains_and_replaces_candidate() {
        let mut outputs = Outputs::new();
        assert!(outputs.train(0, [100, 500, 0], 0));
        assert!(outputs.train(1, [100, 500, 0], 0));
        assert!(outputs.train(0, [200, 500, 0], 0));
        assert!(!outputs.train(2, [100, 1_000, 0], 0));
        assert!(outputs.enable(0b11));
        assert!(outputs.train(2, [100, 1_000, 0], 0));
        assert!(!outputs.enable(0b111));
        let mut rises = Vec::new();
        outputs.update(0, |index, _| rises.push(index));
        assert_eq!(rises, [0, 1]);
        assert_eq!(outputs.level(), 0b111);
    }

    #[test]
    fn hardware_only_runs_fast_continuous_unreported_trains_on_supported_pins() {
        let mut outputs = Outputs::new();
        assert!(!outputs.train(3, [10, 300, 0], 0));
        assert!(outputs.enable(0));
        for index in 0..OUTPUTS {
            let supported = [3, 5, 7].contains(&index);
            assert_eq!(outputs.train(index, [5, 10, 0], 0), supported);
            assert_eq!(outputs.hardware(index), supported.then_some([5, 10, 0]));
        }
        assert_eq!(outputs.hardware_mask(), HARDWARE_MASK);
        assert!(!outputs.train(3, [5, 9, 0], 0));
        assert!(!outputs.train(3, [5, 10, 1], 0));
        assert!(!outputs.train(3, [11, 10, 0], 0));
        assert_eq!(outputs.hardware(3), Some([5, 10, 0]));
        assert!(!outputs.enable(0x08));
        outputs.update(100, |_, _| panic!("unexpected rise"));
        assert_eq!(outputs.level(), 0);

        let generation = outputs.hardware_generation(3);
        assert!(outputs.train(3, [5, 10, 0], 110));
        assert_ne!(outputs.hardware_generation(3), generation);
    }

    #[test]
    fn overrides_stop_selected_trains_and_preserve_period_and_count() {
        let mut outputs = Outputs::new();
        assert!(outputs.enable(0b11));
        assert!(outputs.train(0, [100, 500, 3], 0));
        assert!(outputs.train(1, [100, 500, 2], 0));
        assert!(outputs.train(2, [100, 500, 0], 0));
        outputs.update(0, |_, _| {});
        outputs.clear(1);
        outputs.toggle(2);
        assert_eq!(outputs.level(), 4);
        outputs.set(8);
        assert_eq!(outputs.level(), 12);
        outputs.state(16);
        assert_eq!(outputs.level(), 16);
        assert_eq!(outputs.take_timed_stop(), Some((0, [0, 500, 3], None)));
        assert_eq!(outputs.take_stop(), Some((1, [0, 500, 2])));
        assert_eq!(outputs.take_stop(), Some((2, [0, 500, 0])));
        assert_eq!(outputs.take_stop(), None);
    }

    #[test]
    fn a_new_train_supersedes_queued_completion_and_zero_width_stops_silently() {
        let mut outputs = Outputs::new();
        assert!(outputs.train(0, [1, 500, 1], 0));
        outputs.update(0, |_, _| {});
        outputs.update(1, |_, _| {});
        assert!(!outputs.train(0, [1, 1, 1], 2));
        assert!(outputs.train(0, [100, 500, 0], 2));
        assert_eq!(outputs.take_stop(), None);
        outputs.update(2, |_, _| {});
        assert_eq!(outputs.level(), 1);
        assert!(outputs.train(0, [0, 1, 2], 3));
        assert_eq!(outputs.level(), 0);
        assert_eq!(outputs.take_stop(), None);
    }
}
