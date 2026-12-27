use embedded_hal::digital::OutputPin;
use harp_rp::hal::{self, gpio::{DynPinId, FunctionSioInput, FunctionSioOutput, Pin, PullDown, PullNone, Interrupt}, pac};
use crate::pulse::Outputs;

type Input = Pin<DynPinId, FunctionSioInput, PullDown>;
type Output = Pin<DynPinId, FunctionSioOutput, PullNone>;

pub struct Pins {
    outputs: [Output; 5],
    clock_hz: u32,
    waveforms: [Waveform; 3],
}

impl Pins {
    pub fn new(pins: hal::gpio::Pins, adc: pac::ADC, pwm: pac::PWM, resets: &mut pac::RESETS, clock_hz: u32) -> (Self, hal::gpio::Pin<hal::gpio::bank0::Gpio5, hal::gpio::FunctionNull, hal::gpio::PullDown>, Adc, Inputs) {
        let inputs = [pins.gpio2.into_pull_down_input().into_dyn_pin(), pins.gpio3.into_pull_down_input().into_dyn_pin(), pins.gpio12.into_pull_down_input().into_dyn_pin(), pins.gpio13.into_pull_down_input().into_dyn_pin(), pins.gpio14.into_pull_down_input().into_dyn_pin()];
        for input in &inputs {
            input.set_interrupt_enabled(Interrupt::EdgeLow, true);
            input.set_interrupt_enabled(Interrupt::EdgeHigh, true);
        }
        let outputs = [pins.gpio15.into_push_pull_output().into_pull_type().into_dyn_pin(), pins.gpio16.into_push_pull_output().into_pull_type().into_dyn_pin(), pins.gpio17.into_push_pull_output().into_pull_type().into_dyn_pin(), pins.gpio19.into_push_pull_output().into_pull_type().into_dyn_pin(), pins.gpio21.into_push_pull_output().into_pull_type().into_dyn_pin()];
        let _ = pins.gpio18.into_function::<hal::gpio::FunctionPwm>();
        let _ = pins.gpio20.into_function::<hal::gpio::FunctionPwm>();
        let _ = pins.gpio22.into_function::<hal::gpio::FunctionPwm>();
        let _ = hal::adc::AdcPin::new(pins.gpio26).unwrap();
        let _ = hal::adc::AdcPin::new(pins.gpio27).unwrap();
        let _ = hal::adc::AdcPin::new(pins.gpio28).unwrap();
        let adc = hal::Adc::new(adc, resets);
        let _ = hal::pwm::Slices::new(pwm, resets);
        (Self { outputs, clock_hz, waveforms: [Waveform::Level(false); 3] }, pins.gpio5, Adc(adc), Inputs(inputs))
    }

    pub fn drive(&mut self, levels: OutputLevels) {
        for (output, bit) in self.outputs.iter_mut().zip([0, 1, 2, 4, 6]) {
            let _ = output.set_state(((levels.level >> bit) & 1 != 0).into());
        }
        for (index, waveform) in levels.waveforms.into_iter().enumerate() {
            if waveform == self.waveforms[index] { continue; }
            self.waveforms[index] = waveform;
            let (top, compare, div) = match waveform {
                Waveform::Level(high) => (1, u32::from(high) * 2, 16),
                Waveform::Train { width_us, period_us, .. } => {
                    let cycles = u64::from(period_us) * u64::from(self.clock_hz) / 1_000_000;
                    let divider = cycles.div_ceil(65535).clamp(1, 255);
                    let top = (cycles / divider).clamp(1, 65535) as u32;
                    let compare = (u64::from(width_us) * u64::from(self.clock_hz) / 1_000_000 / divider).min(u64::from(top)) as u32;
                    (top - 1, compare, (divider as u32) << 4)
                }
            };
            unsafe {
                // Each PWM slice has CSR, DIV, CTR, CC and TOP registers.
                let base = (pac::PWM::ptr() as *mut u32).add((index + 1) * 5);
                core::ptr::write_volatile(base, 0);
                core::ptr::write_volatile(base.add(1), div);
                core::ptr::write_volatile(base.add(2), 0);
                core::ptr::write_volatile(base.add(3), compare);
                core::ptr::write_volatile(base.add(4), top);
                core::ptr::write_volatile(base, 1);
            }
        }
    }
}

pub struct OutputLevels { level: u8, waveforms: [Waveform; 3] }
impl OutputLevels {
    pub fn from_outputs(outputs: &Outputs) -> Self {
        let level = outputs.level();
        Self { level, waveforms: [3, 5, 7].map(|bit| match outputs.hardware(bit) {
            Some([width_us, period_us, _]) => Waveform::Train { width_us, period_us, generation: outputs.hardware_generation(bit) },
            None => Waveform::Level(level & (1 << bit) != 0),
        }) }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Waveform { Level(bool), Train { width_us: u32, period_us: u32, generation: u32 } }

/// Owns the ADC separately so conversion does not block GPIO interrupt access.
pub struct Adc(hal::Adc);
impl Adc {
    pub fn sample(&mut self) -> [u16; 3] {
        let base = pac::ADC::ptr() as *mut u32;
        core::array::from_fn(|channel| unsafe {
            // ADC CS: select channel and start a conversion; READY marks completion.
            let cs = core::ptr::read_volatile(base);
            core::ptr::write_volatile(base, (cs & !(7 << 12)) | ((channel as u32) << 12) | (1 << 2));
            while core::ptr::read_volatile(base) & (1 << 8) == 0 {}
            core::ptr::read_volatile(base.add(1)) as u16 & 0x0fff
        })
    }

}

/// Input pins retained separately from output and ADC ownership.
pub struct Inputs([Input; 5]);
impl Inputs {
    pub fn inputs(&self) -> u8 {
        let levels = unsafe { core::ptr::read_volatile((pac::SIO::ptr() as *const u8).add(4) as *const u32) };
        [2, 3, 12, 13, 14].into_iter().enumerate().fold(0, |bits, (i, pin)| bits | ((((levels >> pin) & 1) as u8) << i))
    }

    pub fn clear_edges(&self) {
        for pin in &self.0 {
            pin.clear_interrupt(Interrupt::EdgeLow);
            pin.clear_interrupt(Interrupt::EdgeHigh);
        }
    }

}
