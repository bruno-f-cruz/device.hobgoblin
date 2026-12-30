use crate::pulse::Outputs;
use embedded_hal::{digital::OutputPin, pwm::SetDutyCycle};
use harp_rp::hal::{
    self,
    gpio::{DynPinId, FunctionSioInput, FunctionSioOutput, Interrupt, Pin, PullDown, PullNone},
    pac,
};

type Input = Pin<DynPinId, FunctionSioInput, PullDown>;
type Output = Pin<DynPinId, FunctionSioOutput, PullNone>;
pub type TimeCodePin = Pin<hal::gpio::bank0::Gpio10, hal::gpio::FunctionNull, PullDown>;
pub type MarkerPin = Pin<hal::gpio::bank0::Gpio4, FunctionSioOutput, PullNone>;

pub struct Pins {
    outputs: [Output; 5],
    pwm1: hal::pwm::Slice<hal::pwm::Pwm1, hal::pwm::FreeRunning>,
    pwm2: hal::pwm::Slice<hal::pwm::Pwm2, hal::pwm::FreeRunning>,
    pwm3: hal::pwm::Slice<hal::pwm::Pwm3, hal::pwm::FreeRunning>,
    clock_hz: u32,
    waveforms: [Waveform; 3],
}

impl Pins {
    pub fn new(
        pins: hal::gpio::Pins,
        adc: pac::ADC,
        pwm: pac::PWM,
        resets: &mut pac::RESETS,
        clock_hz: u32,
    ) -> (
        Self,
        hal::gpio::Pin<hal::gpio::bank0::Gpio5, hal::gpio::FunctionNull, hal::gpio::PullDown>,
        Adc,
        Inputs,
        TimeCodePin,
        Option<MarkerPin>,
    ) {
        let inputs = [
            pins.gpio2.into_pull_down_input().into_dyn_pin(),
            pins.gpio3.into_pull_down_input().into_dyn_pin(),
            pins.gpio12.into_pull_down_input().into_dyn_pin(),
            pins.gpio13.into_pull_down_input().into_dyn_pin(),
            pins.gpio14.into_pull_down_input().into_dyn_pin(),
        ];
        for input in &inputs {
            input.set_interrupt_enabled(Interrupt::EdgeLow, true);
            input.set_interrupt_enabled(Interrupt::EdgeHigh, true);
        }
        let outputs = [
            pins.gpio15
                .into_push_pull_output()
                .into_pull_type()
                .into_dyn_pin(),
            pins.gpio16
                .into_push_pull_output()
                .into_pull_type()
                .into_dyn_pin(),
            pins.gpio17
                .into_push_pull_output()
                .into_pull_type()
                .into_dyn_pin(),
            pins.gpio19
                .into_push_pull_output()
                .into_pull_type()
                .into_dyn_pin(),
            pins.gpio21
                .into_push_pull_output()
                .into_pull_type()
                .into_dyn_pin(),
        ];
        let adc0 = hal::adc::AdcPin::new(pins.gpio26).unwrap();
        let adc1 = hal::adc::AdcPin::new(pins.gpio27).unwrap();
        let adc2 = hal::adc::AdcPin::new(pins.gpio28).unwrap();
        let adc = hal::Adc::new(adc, resets);
        let mut slices = hal::pwm::Slices::new(pwm, resets);
        slices.pwm1.channel_a.output_to(pins.gpio18);
        slices.pwm2.channel_a.output_to(pins.gpio20);
        slices.pwm3.channel_a.output_to(pins.gpio22);
        (
            Self {
                outputs,
                pwm1: slices.pwm1,
                pwm2: slices.pwm2,
                pwm3: slices.pwm3,
                clock_hz,
                waveforms: [Waveform::Level(false); 3],
            },
            pins.gpio5,
            Adc(adc, adc0, adc1, adc2),
            Inputs(inputs),
            pins.gpio10,
            cfg!(feature = "alignment-marker").then(|| {
                pins.gpio4
                    .into_push_pull_output_in_state(hal::gpio::PinState::Low)
                    .into_pull_type()
            }),
        )
    }

    pub fn drive(&mut self, levels: OutputLevels) {
        for (output, bit) in self.outputs.iter_mut().zip([0, 1, 2, 4, 6]) {
            let _ = output.set_state(((levels.level >> bit) & 1 != 0).into());
        }
        for (index, waveform) in levels.waveforms.into_iter().enumerate() {
            if waveform == self.waveforms[index] {
                continue;
            }
            self.waveforms[index] = waveform;
            let (top, compare, div) = match waveform {
                Waveform::Level(high) => (1, u32::from(high) * 2, 16),
                Waveform::Train {
                    width_us,
                    period_us,
                    ..
                } => {
                    let cycles = u64::from(period_us) * u64::from(self.clock_hz) / 1_000_000;
                    let divider = cycles.div_ceil(65535).clamp(1, 255);
                    let top = (cycles / divider).clamp(1, 65535) as u32;
                    let compare =
                        (u64::from(width_us) * u64::from(self.clock_hz) / 1_000_000 / divider)
                            .min(u64::from(top)) as u32;
                    (top - 1, compare, (divider as u32) << 4)
                }
            };
            macro_rules! configure {
                ($slice:expr) => {{
                    let slice = &mut $slice;
                    slice.disable();
                    slice.set_div_int((div >> 4) as u8);
                    slice.set_div_frac(0);
                    slice.set_top(top as u16);
                    slice.set_counter(0);
                    let _ = slice.channel_a.set_duty_cycle(compare as u16);
                    slice.enable();
                }};
            }
            match index {
                0 => configure!(self.pwm1),
                1 => configure!(self.pwm2),
                _ => configure!(self.pwm3),
            }
        }
    }
}

pub struct OutputLevels {
    level: u8,
    waveforms: [Waveform; 3],
}
impl OutputLevels {
    pub fn from_outputs(outputs: &Outputs) -> Self {
        let level = outputs.level();
        Self {
            level,
            waveforms: [3, 5, 7].map(|bit| match outputs.hardware(bit) {
                Some([width_us, period_us, _]) => Waveform::Train {
                    width_us,
                    period_us,
                    generation: outputs.hardware_generation(bit),
                },
                None => Waveform::Level(level & (1 << bit) != 0),
            }),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Waveform {
    Level(bool),
    Train {
        width_us: u32,
        period_us: u32,
        generation: u32,
    },
}

/// Owns the ADC separately so conversion does not block GPIO interrupt access.
pub struct Adc(
    hal::Adc,
    hal::adc::AdcPin<Pin<hal::gpio::bank0::Gpio26, hal::gpio::FunctionNull, PullDown>>,
    hal::adc::AdcPin<Pin<hal::gpio::bank0::Gpio27, hal::gpio::FunctionNull, PullDown>>,
    hal::adc::AdcPin<Pin<hal::gpio::bank0::Gpio28, hal::gpio::FunctionNull, PullDown>>,
);
impl Adc {
    pub fn sample(&mut self) -> [u16; 3] {
        [
            self.0.read(&mut self.1).unwrap_or(0),
            self.0.read(&mut self.2).unwrap_or(0),
            self.0.read(&mut self.3).unwrap_or(0),
        ]
    }
}

/// Levels at every GPIO pin, including pins driven by PWM.
fn gpio_levels() -> u32 {
    // SAFETY: GPIO_IN is a read-only SIO register at offset 4 on both chips.
    unsafe { core::ptr::read_volatile((pac::SIO::ptr() as *const u8).add(4) as *const u32) }
}

/// Pin levels of GP15 through GP22.
pub fn output_levels() -> u8 {
    (gpio_levels() >> 15) as u8
}

/// Input pins retained separately from output and ADC ownership.
pub struct Inputs([Input; 5]);
impl Inputs {
    pub fn inputs(&self) -> u8 {
        let levels = gpio_levels();
        [2, 3, 12, 13, 14]
            .into_iter()
            .enumerate()
            .fold(0, |bits, (i, pin)| {
                bits | ((((levels >> pin) & 1) as u8) << i)
            })
    }

    pub fn clear_edges(&mut self) {
        for pin in &mut self.0 {
            pin.clear_interrupt(Interrupt::EdgeLow);
            pin.clear_interrupt(Interrupt::EdgeHigh);
        }
    }
}
