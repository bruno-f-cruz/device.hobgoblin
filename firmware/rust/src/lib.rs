#![cfg_attr(not(test), no_std)]

//! Handwritten hardware behavior for Hobgoblin.

use core::num::NonZeroU64;
use harp_device::messages::Interval;
use harp_device::runtime::Events;

pub mod generated;
#[cfg(target_os = "none")]
pub mod pins;
pub mod pulse;

use generated::{DeviceHandlers, Notification, Output, Publish, PulseTrain};

#[derive(Default)]
pub struct Hobgoblin {
    pub outputs: pulse::Outputs,
    inputs: Option<u8>,
    sampling: Option<Interval>,
}

impl DeviceHandlers for Hobgoblin {
    fn digital_output_set(&mut self, mask: u8) {
        self.outputs.set(mask);
    }

    fn digital_output_clear(&mut self, mask: u8) {
        self.outputs.clear(mask);
    }

    fn digital_output_toggle(&mut self, mask: u8) {
        self.outputs.toggle(mask);
    }

    fn digital_output_state(&mut self, mask: u8) {
        self.outputs.state(mask);
    }

    fn pulse_train(&mut self, line: Output, value: PulseTrain, now_us: u64) -> bool {
        self.outputs.train(line as usize, value.into(), now_us)
    }

    fn pulse_event_enable(&mut self, mask: u8) -> bool {
        self.outputs.enable(mask)
    }

    fn mode_changed(&mut self, active: bool, now_us: u64) {
        self.inputs = None;
        self.sampling =
            active.then(|| Interval::new(now_us, 80_000, NonZeroU64::new(4_000).unwrap()));
        if !active {
            self.outputs = pulse::Outputs::new();
        }
    }

    fn is_current(&self, message: &Notification, tag: u32) -> bool {
        match message {
            Notification::PulseTrain(line, _) => {
                self.outputs.hardware_generation(*line as usize) == tag
            }
            _ => true,
        }
    }
}

impl Hobgoblin {
    /// Record an input bank snapshot at the interrupt capture timestamp.
    /// The first snapshot after entering Active establishes a baseline.
    pub fn capture_inputs<const N: usize>(
        &mut self,
        events: &mut Events<'_, Notification, N>,
        inputs: u8,
    ) {
        if self.sampling.is_some()
            && self.inputs.replace(inputs).is_some_and(|last| last != inputs)
        {
            let _ = events.digital_input_state(inputs);
        }
    }

    /// Continue output timing in Standby. The core counts dropped events.
    pub fn service<const N: usize>(
        &mut self,
        events: &mut Events<'_, Notification, N>,
        inputs: u8,
        adc: impl FnOnce() -> [u16; 3],
    ) {
        if self.service_io(events, inputs) {
            let _ = events.analog_data(adc());
        }
    }

    /// Service outputs and the sampled input levels. Returns true when ADC
    /// acquisition is due, so the caller can sample outside the device lock.
    pub fn service_io<const N: usize>(
        &mut self,
        events: &mut Events<'_, Notification, N>,
        inputs: u8,
    ) -> bool {
        let now = events.now_us();
        self.outputs.update(now, |index, _| {
            let _ = events.digital_output_set(Output::ALL[index].mask());
        });
        while let Some((index, value)) = self.outputs.take_stop() {
            let generation = self.outputs.hardware_generation(index);
            let _ = events
                .tagged(generation)
                .pulse_train(Output::ALL[index], value.into());
        }
        let Some(sampling) = &mut self.sampling else {
            return false;
        };
        let changed = self.inputs.replace(inputs).is_some_and(|last| last != inputs);
        if changed {
            let _ = events.digital_input_state(inputs);
        }
        sampling.poll(now)
    }
}

#[cfg(test)]
mod tests;
