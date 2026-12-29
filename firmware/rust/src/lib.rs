#![cfg_attr(not(test), no_std)]

//! Handwritten hardware behavior for Hobgoblin.

use core::num::NonZeroU64;
use harp_device::messages::Interval;
use harp_device::runtime::Events;

pub mod generated;
#[cfg(any(test, target_os = "none"))]
pub mod marker;
#[cfg(target_os = "none")]
pub mod pins;
pub mod pulse;

use generated::{DeviceHandlers, Notification, Output, Publish, PulseTrain};

#[derive(Default)]
pub struct Hobgoblin {
    pub outputs: pulse::Outputs,
    inputs: Option<u8>,
    sampling: Option<Interval>,
    last_set: u8,
    last_clear: u8,
    last_toggle: u8,
    analog: [u16; 3],
}

impl DeviceHandlers for Hobgoblin {
    fn read_digital_input_state(&self) -> u8 {
        self.inputs.unwrap_or_default()
    }

    fn read_digital_output_set(&self) -> u8 {
        self.last_set
    }

    fn read_digital_output_clear(&self) -> u8 {
        self.last_clear
    }

    fn read_digital_output_toggle(&self) -> u8 {
        self.last_toggle
    }

    /// Lines running a hardware PWM train report the level at the pin.
    fn read_digital_output_state(&self) -> u8 {
        #[cfg(target_os = "none")]
        let pins = pins::output_levels();
        #[cfg(not(target_os = "none"))]
        let pins = 0;
        self.outputs.level() | (pins & self.outputs.hardware_mask())
    }

    fn read_analog_data(&self) -> [u16; 3] {
        self.analog
    }

    fn read_pulse_train(&self, line: Output) -> PulseTrain {
        self.outputs.params(line as usize).into()
    }

    fn read_pulse_event_enable(&self) -> u8 {
        self.outputs.event_mask()
    }

    fn digital_output_set(&mut self, mask: u8) {
        self.last_set = mask;
        self.outputs.set(mask);
    }

    fn digital_output_clear(&mut self, mask: u8) {
        self.last_clear = mask;
        self.outputs.clear(mask);
    }

    fn digital_output_toggle(&mut self, mask: u8) {
        self.last_toggle = mask;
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
    /// The baseline is tracked in Standby so the first Active edge is reported.
    pub fn capture_inputs<const N: usize>(
        &mut self,
        events: &mut Events<'_, Notification, N>,
        inputs: u8,
    ) {
        let changed = self
            .inputs
            .replace(inputs)
            .is_some_and(|last| last != inputs);
        if self.sampling.is_some() && changed {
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
        self.capture_inputs(events, inputs);
        if self.service_io(events) {
            self.publish_analog(events, adc());
        }
    }

    /// Publish ADC samples and keep them for reads of the register.
    pub fn publish_analog<const N: usize>(
        &mut self,
        events: &mut Events<'_, Notification, N>,
        samples: [u16; 3],
    ) {
        self.analog = samples;
        let _ = events.analog_data(samples);
    }

    /// Service outputs. Returns true when ADC
    /// acquisition is due, so the caller can sample outside the device lock.
    pub fn service_io<const N: usize>(&mut self, events: &mut Events<'_, Notification, N>) -> bool {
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
        sampling.poll(now)
    }
}

#[cfg(test)]
mod tests;
