#![no_std]
#![no_main]
// RTIC 2.2 generates unsafe bodies inside unsafe functions from this macro.
#![allow(unsafe_op_in_unsafe_fn)]
use panic_halt as _;

#[cfg(feature = "rp2040")]
#[unsafe(link_section = ".boot2")]
#[used]
static BOOT2: [u8; 256] = rp2040_boot2::BOOT_LOADER_W25Q080;
#[cfg(feature = "rp2350")]
#[unsafe(link_section = ".start_block")]
#[used]
static IMAGE_DEF: harp_rp::hal::block::ImageDef = harp_rp::hal::block::ImageDef::secure_exe();

macro_rules! firmware {
    ($timer_irq:ident, $usb_timer_irq:ident, $marker_irq:ident, $code_irq:ident, $alarm0:ty, $alarm1:ty, $alarm2:ty, $alarm3:ty, $timer:ident, $timer_init:ident, $usb:ident, $dpram:ident) => {
        #[rtic::app(device = harp_rp::hal::pac)]
        mod app {
            use cortex_m::peripheral::NVIC;
            use embedded_hal::digital::StatefulOutputPin;
            use fugit::ExtU32;
            use harp_device::runtime::Device;
            use harp_rp::hal::{
                self,
                clocks::Clock,
                pio::PIOExt,
                timer::{Alarm, Instant},
            };
            use harp_rp::{DeviceAccess, SyncReceiver, TimeCodeOutput, UsbBus, UsbBusAllocator, UsbTransport};
            use hobgoblin::{
                Hobgoblin,
                marker::Marker,
                pins::{Adc, Inputs, MarkerPin, OutputLevels, Pins},
            };
            use rtic::Mutex;
            use static_cell::StaticCell;

            static USB_BUS: StaticCell<UsbBusAllocator<UsbBus>> = StaticCell::new();
            struct DeviceMutex<M>(M);
            impl<M: Mutex<T = Device<Hobgoblin>>> DeviceAccess<Hobgoblin> for DeviceMutex<M> {
                fn with<R>(&mut self, f: impl FnOnce(&mut Device<Hobgoblin>) -> R) -> R { self.0.lock(f) }
            }
            #[shared]
            struct Shared { device: Device<Hobgoblin> }
            #[local]
            struct Local { sync: SyncReceiver, usb: UsbTransport<'static>, alarm: $alarm0, usb_alarm: $alarm1, adc: Adc, pins: Pins, inputs: Inputs, marker: Marker, marker_pin: Option<MarkerPin>, marker_alarm: $alarm2, time_code: TimeCodeOutput<hal::pac::PIO0, hal::pio::SM0, $alarm3> }
            #[init]
            fn init(cx: init::Context) -> (Shared, Local) {
                // SAFETY: RTIC init runs once on core 0 with interrupts masked.
                unsafe { harp_rp::init_runtime() };
                let mut p = cx.device;
                let mut watchdog = hal::Watchdog::new(p.WATCHDOG);
                let clocks = hal::clocks::init_clocks_and_plls(12_000_000, p.XOSC, p.CLOCKS, p.PLL_SYS, p.PLL_USB, &mut p.RESETS, &mut watchdog).ok().unwrap();
                let mut timer = hal::Timer::$timer_init(p.$timer, &mut p.RESETS, &clocks);
                let sio = hal::Sio::new(p.SIO);
                let raw_pins = hal::gpio::Pins::new(p.IO_BANK0, p.PADS_BANK0, sio.gpio_bank0, &mut p.RESETS);
                let (pins, rx, adc, inputs, time_code_pin, marker_pin) = Pins::new(raw_pins, p.ADC, p.PWM, &mut p.RESETS, clocks.system_clock.freq().to_Hz());
                let sync = SyncReceiver::new(p.UART1, rx, clocks.peripheral_clock.freq(), &mut p.RESETS);
                let bus = USB_BUS.init(UsbBusAllocator::new(UsbBus::new(p.$usb, p.$dpram, clocks.usb_clock, true, &mut p.RESETS)));
                let usb = UsbTransport::new::<Hobgoblin>(bus);
                let mut alarm = timer.alarm_0().unwrap();
                alarm.schedule(10.micros()).unwrap();
                alarm.enable_interrupt();
                let mut usb_alarm = timer.alarm_1().unwrap();
                usb_alarm.schedule(200.micros()).unwrap();
                usb_alarm.enable_interrupt();
                let now = harp_rp::now_us();
                let mut device = Device::<Hobgoblin>::new(now);
                device.service(now, |app, events| app.capture_inputs(events, inputs.inputs()));
                let (mut pio, sm0, _, _, _) = p.PIO0.split(&mut p.RESETS);
                let time_code = TimeCodeOutput::new(&mut device, &mut pio, sm0, time_code_pin, timer.alarm_3().unwrap(), clocks.system_clock.freq());
                let first = device.next_second(now);
                let marker = Marker::new(first);
                let mut marker_alarm = timer.alarm_2().unwrap();
                if marker_pin.is_some() {
                    marker_alarm.schedule_at(Instant::from_ticks(first.1)).unwrap();
                    marker_alarm.enable_interrupt();
                }
                (Shared { device }, Local { sync, usb, alarm, usb_alarm, adc, pins, inputs, marker, marker_pin, marker_alarm, time_code })
            }
            #[task(binds = UART1_IRQ, priority = 4, local = [sync])]
            fn clock_interrupt(cx: clock_interrupt::Context) {
                let synced = cx.local.sync.on_interrupt();
                if synced && cfg!(feature = "alignment-marker") {
                    NVIC::pend(hal::pac::Interrupt::$marker_irq);
                }
            }
            #[task(binds = $marker_irq, priority = 3, shared = [device], local = [marker, marker_pin, marker_alarm])]
            fn second_marker(mut cx: second_marker::Context) {
                cx.local.marker_alarm.clear_interrupt();
                let Some(pin) = cx.local.marker_pin.as_mut() else {
                    return;
                };
                let (now, next) = cx.shared.device.lock(|device| {
                    let now = harp_rp::synchronize_now(device);
                    (now, device.next_second(now))
                });
                if cx.local.marker.update(now, next) {
                    let _ = pin.toggle();
                }
                cx.local.marker_alarm.schedule_at(Instant::from_ticks(next.1)).unwrap();
            }
            #[task(binds = $code_irq, priority = 3, local = [time_code])]
            fn time_code_interrupt(cx: time_code_interrupt::Context) {
                cx.local.time_code.on_interrupt();
            }
            #[task(binds = IO_IRQ_BANK0, priority = 3, shared = [device], local = [inputs])]
            fn input_interrupt(mut cx: input_interrupt::Context) {
                cx.local.inputs.clear_edges();
                let levels = cx.local.inputs.inputs();
                cx.shared.device.lock(|device| {
                    let now = harp_rp::synchronize_now(device);
                    device.service(now, |app, events| app.capture_inputs(events, levels));
                });
            }
            #[task(binds = $timer_irq, priority = 2, local = [alarm, adc, pins], shared = [device])]
            fn service_timer(mut cx: service_timer::Context) {
                cx.local.alarm.clear_interrupt();
                let (outputs, sample_due) = cx.shared.device.lock(|device| {
                    let now = harp_rp::synchronize_now(device);
                    device.service(now, |app, events| { let sample_due = app.service_io(events); (OutputLevels::from_outputs(&app.outputs), sample_due) })
                });
                cx.local.pins.drive(outputs);
                if sample_due {
                    let captured = cx.shared.device.lock(|device| {
                        let now = harp_rp::synchronize_now(device);
                        device.capture(now)
                    });
                    let samples = cx.local.adc.sample();
                    cx.shared.device.lock(|device| {
                        let now = harp_rp::synchronize_now(device);
                        device.service(now, |app, events| app.publish_analog(&mut events.at(captured), samples));
                    });
                }
                cx.local.alarm.schedule(10.micros()).unwrap();
            }
            #[task(binds = $usb_timer_irq, priority = 1, local = [usb, usb_alarm], shared = [device])]
            fn usb_timer(cx: usb_timer::Context) {
                cx.local.usb_alarm.clear_interrupt();
                if let Some(action) = cx.local.usb.poll(&mut DeviceMutex(cx.shared.device)) { harp_rp::reset(action); }
                cx.local.usb_alarm.schedule(200.micros()).unwrap();
            }
        }
    };
}
#[cfg(feature = "rp2040")]
firmware!(
    TIMER_IRQ_0,
    TIMER_IRQ_1,
    TIMER_IRQ_2,
    TIMER_IRQ_3,
    hal::timer::Alarm0,
    hal::timer::Alarm1,
    hal::timer::Alarm2,
    hal::timer::Alarm3,
    TIMER,
    new,
    USBCTRL_REGS,
    USBCTRL_DPRAM
);
#[cfg(feature = "rp2350")]
firmware!(
    TIMER0_IRQ_0,
    TIMER0_IRQ_1,
    TIMER0_IRQ_2,
    TIMER0_IRQ_3,
    hal::timer::Alarm0<hal::timer::CopyableTimer0>,
    hal::timer::Alarm1<hal::timer::CopyableTimer0>,
    hal::timer::Alarm2<hal::timer::CopyableTimer0>,
    hal::timer::Alarm3<hal::timer::CopyableTimer0>,
    TIMER0,
    new_timer0,
    USB,
    USB_DPRAM
);
