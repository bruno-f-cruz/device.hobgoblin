use super::*;
use harp_device::runtime::Device;
use harp_protocol::{Frame, MessageKind, decode_prefix};

type Link = Device<Hobgoblin>;

fn exchange<'a>(device: &'a mut Link, request: &[u8]) -> Frame<'a> {
    let mut sum = 0u8;
    for &byte in request {
        sum = sum.wrapping_add(byte);
        assert!(device.receive(byte, 0).is_none());
    }
    decode_prefix(device.receive(sum, 0).unwrap()).unwrap().0
}

fn tick(device: &mut Link, now: u64, inputs: u8) {
    let state = device.state();
    state
        .app
        .service(&state.clock, now, inputs, || [1, 2, 4095]);
}

fn event(device: &mut Link, address: u8) -> Frame<'_> {
    let frame = decode_prefix(device.next_event().unwrap()).unwrap().0;
    assert_eq!(frame.message_type.kind, MessageKind::Event);
    assert_eq!(frame.address, address);
    frame
}

#[test]
fn reports_identity_and_obeys_declared_access() {
    let mut device = Link::new(0);
    let id = exchange(&mut device, &[1, 4, 0, 255, 2]);
    assert_eq!(id.payload.as_bytes(), &[123, 0]);
    for address in 32..=46 {
        let ty = match address {
            37 => 2,
            38..=45 => 4,
            _ => 1,
        };
        assert!(
            exchange(&mut device, &[1, 4, address, 255, ty])
                .message_type
                .error
        );
    }
    assert!(
        exchange(&mut device, &[2, 5, 32, 255, 1, 1])
            .message_type
            .error
    );
    for (addr, mask, expected) in [(36, 3, 3), (33, 4, 7), (34, 1, 6), (35, 2, 4)] {
        let reply = exchange(&mut device, &[2, 5, addr, 255, 1, mask]);
        assert_eq!(reply.payload.as_bytes(), &[mask]);
        assert_eq!(device.state().app.outputs.level(), expected);
    }
}

#[test]
fn captures_inputs_and_analog_then_clears_on_standby() {
    let mut device = Link::new(0);
    exchange(&mut device, &[2, 5, 10, 255, 1, 1]);
    tick(&mut device, 0, 0);
    tick(&mut device, 79_999, 17);
    assert_eq!(event(&mut device, 32).payload.as_bytes(), &[17]);
    assert!(device.next_event().is_none());
    tick(&mut device, 80_000, 17);
    assert_eq!(
        event(&mut device, 37).payload.as_bytes(),
        &[1, 0, 2, 0, 255, 15]
    );
    tick(&mut device, 84_000, 17);
    exchange(&mut device, &[2, 5, 36, 255, 1, 255]);
    exchange(&mut device, &[2, 5, 10, 255, 1, 0]);
    assert_eq!(device.state().app.outputs.level(), 0);
    exchange(&mut device, &[2, 5, 10, 255, 1, 1]);
    assert!(device.next_event().is_none());
}

#[test]
fn pulse_reports_rise_and_completion_and_direct_writes_cancel() {
    let mut device = Link::new(0);
    exchange(&mut device, &[2, 5, 10, 255, 1, 1]);
    let start = [2, 16, 45, 255, 4, 100, 0, 0, 0, 232, 3, 0, 0, 1, 0, 0, 0];
    assert_eq!(
        exchange(&mut device, &start).payload.as_bytes(),
        &start[5..]
    );
    tick(&mut device, 0, 0);
    assert_eq!(event(&mut device, 33).payload.as_bytes(), &[128]);
    tick(&mut device, 100, 0);
    assert_eq!(
        event(&mut device, 45).payload.as_bytes(),
        &[0, 0, 0, 0, 232, 3, 0, 0, 1, 0, 0, 0]
    );
    exchange(&mut device, &[2, 5, 46, 255, 1, 0]);
    exchange(&mut device, &start);
    tick(&mut device, 0, 0);
    assert!(device.next_event().is_none());
    exchange(&mut device, &[2, 5, 34, 255, 1, 128]);
    tick(&mut device, 1, 0);
    assert_eq!(event(&mut device, 45).payload.as_bytes()[0], 0);
    device.disconnect();
    assert_eq!(device.state().app.outputs.level(), 0);
}
