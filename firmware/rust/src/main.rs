#![no_std]
#![no_main]

use core::cell::RefCell;
use embassy_executor::Spawner;
use embassy_futures::join::join3;
use embassy_time::{Instant, Timer};
use harp_device::runtime::Device;
use hobgoblin::{Hobgoblin, pins::Pins, sync::Sync};
use panic_halt as _;

type Shared = RefCell<Device<Hobgoblin>>;

fn micros() -> u64 {
    Instant::now().as_micros()
}

async fn sample(device: &Shared, mut pins: Pins) {
    loop {
        {
            let mut link = device.borrow_mut();
            let state = link.state();
            state
                .app
                .service(&state.clock, micros(), pins.inputs(), || pins.sample());
            pins.drive(&state.app.outputs);
        }
        Timer::after_micros(10).await;
    }
}

async fn synchronize(device: &Shared, mut receiver: Sync) {
    loop {
        let second = receiver.next().await;
        device.borrow_mut().synchronize(micros(), second);
    }
}

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let (pins, usb, uart, rx) = Pins::new(embassy_rp::init(Default::default()));
    let device = RefCell::new(Device::new(micros()));
    join3(
        sample(&device, pins),
        synchronize(&device, Sync::new(uart, rx)),
        harp_pico::run(usb, &device),
    )
    .await;
}
