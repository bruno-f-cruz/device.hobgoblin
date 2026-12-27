//! Bench marker scheduling for the Harp second boundary.

/// Tracks the armed boundary and avoids repeating an edge after a late sync.
pub struct Marker {
    armed: (u32, u64),
    last_edge: Option<u32>,
}

impl Marker {
    pub const fn new(first: (u32, u64)) -> Self {
        Self {
            armed: first,
            last_edge: None,
        }
    }

    /// Return true when the armed boundary was reached in the current mapping.
    /// Re-evaluate the deadline even on an interrupt pended only to apply sync.
    pub fn update(&mut self, now: u64, next: (u32, u64)) -> bool {
        let (armed_second, armed_time) = self.armed;
        self.armed = next;
        let due = now.wrapping_sub(armed_time) < (1 << 63);
        let crossed = next.0 == armed_second.wrapping_add(1)
            && next.1 == armed_time.wrapping_add(1_000_000);
        if due && crossed && self.last_edge != Some(armed_second) {
            self.last_edge = Some(armed_second);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Marker;

    #[test]
    fn late_sync_rearms_without_repeating_the_same_second() {
        let mut marker = Marker::new((10, 1_000_000));
        assert!(!marker.update(999_990, (10, 1_000_032)));
        assert!(!marker.update(1_000_000, (10, 1_000_032)));
        assert!(marker.update(1_000_032, (11, 2_000_032)));
        assert!(!marker.update(1_000_040, (10, 1_000_048)));
        assert!(!marker.update(1_000_048, (11, 2_000_048)));
        assert!(marker.update(2_000_048, (12, 3_000_048)));
    }

    #[test]
    fn setting_seconds_does_not_toggle_at_an_old_deadline() {
        let mut marker = Marker::new((10, 1_000_000));
        assert!(!marker.update(1_000_000, (11, 1_500_000)));
        assert!(marker.update(1_500_000, (12, 2_500_000)));
    }

    #[test]
    fn rollover_is_an_ordinary_boundary() {
        let mut marker = Marker::new((u32::MAX, u64::MAX));
        assert!(marker.update(u64::MAX, (0, 999_999)));
        assert!(marker.update(999_999, (1, 1_999_999)));
    }
}
