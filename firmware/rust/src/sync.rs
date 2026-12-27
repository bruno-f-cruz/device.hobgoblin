// The standard sender may leave almost a second between the final two bytes.
const MAX_BYTE_GAP_US: u64 = 1_100_000;

#[derive(Default)]
struct Decoder {
    received: usize,
    payload: [u8; 4],
    last_byte_us: u64,
}

impl Decoder {
    fn reset(&mut self) {
        self.received = 0;
    }

    fn push(&mut self, byte: u8, now_us: u64) -> Option<u32> {
        if now_us.saturating_sub(self.last_byte_us) > MAX_BYTE_GAP_US {
            self.reset();
        }
        self.last_byte_us = now_us;

        match (self.received, byte) {
            (0 | 1, 0xAA) => self.received = 1,
            (1, 0xAF) => self.received = 2,
            (0 | 1, _) => self.reset(),
            (received, _) => {
                self.payload[received - 2] = byte;
                self.received += 1;
                if self.received == 2 + self.payload.len() {
                    self.reset();
                    return Some(u32::from_le_bytes(self.payload));
                }
            }
        }
        None
    }
}

#[cfg(target_os = "none")]
pub use uart::Sync;

#[cfg(target_os = "none")]
mod uart {
    use super::Decoder;
    use embassy_rp::bind_interrupts;
    use embassy_rp::pac;
    use embassy_rp::peripherals::{PIN_5, UART1};
    use embassy_rp::uart::{BufferedInterruptHandler, BufferedUartRx, Config};
    use embassy_rp::Peri;
    use embassy_time::{Duration, Instant, block_for};
    use embedded_io_async::Read;
    use static_cell::StaticCell;

    const BAUD_RATE: u32 = 100_000;
    static RX_BUFFER: StaticCell<[u8; 16]> = StaticCell::new();

    bind_interrupts!(struct Irqs {
        UART1_IRQ => BufferedInterruptHandler<UART1>;
    });

    pub struct Sync {
        rx: BufferedUartRx,
        decoder: Decoder,
    }

    impl Sync {
        pub fn new(uart: Peri<'static, UART1>, rx: Peri<'static, PIN_5>) -> Self {
            let mut config = Config::default();
            config.baudrate = BAUD_RATE;
            let rx = BufferedUartRx::new(uart, Irqs, rx, RX_BUFFER.init([0; 16]), config);

            // The isolated final byte must trigger RX as soon as it arrives.
            // With the FIFO enabled it waits for the UART's idle timeout.
            let regs = pac::UART1;
            regs.uartcr().write(|_| {});
            // Allow any character already being received to finish before
            // changing the line control register.
            block_for(Duration::from_micros(15 * 1_000_000 / u64::from(BAUD_RATE)));
            regs.uartlcr_h().modify(|w| w.set_fen(false));
            regs.uartcr().write(|w| {
                w.set_uarten(true);
                w.set_rxe(true);
            });

            Self {
                rx,
                decoder: Decoder::default(),
            }
        }

        /// Wait for the final byte and return the second encoded in the packet.
        pub async fn next(&mut self) -> u32 {
            let mut byte = [0];
            loop {
                match self.rx.read(&mut byte).await {
                    Ok(1) => {
                        if let Some(second) = self.decoder.push(byte[0], Instant::now().as_micros())
                        {
                            return second;
                        }
                    }
                    Ok(_) => {}
                    Err(_) => self.decoder.reset(),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_little_endian_second_only_after_the_final_byte() {
        let mut decoder = Decoder::default();
        for (index, byte) in [0xAA, 0xAF, 0x78, 0x56, 0x34].into_iter().enumerate() {
            assert_eq!(decoder.push(byte, 200 * index as u64), None);
        }
        assert_eq!(decoder.push(0x12, 999_418), Some(0x1234_5678));
    }

    #[test]
    fn finds_header_after_noise_and_accepts_header_bytes_in_payload() {
        let mut decoder = Decoder::default();
        let bytes = [0xAF, 0xAA, 0, 0xAA, 0xAA, 0xAF, 0xAA, 0xAF, 0xBB, 0xCC];
        let messages: Vec<_> = bytes
            .into_iter()
            .filter_map(|byte| decoder.push(byte, 0))
            .collect();
        assert_eq!(messages, [0xCCBB_AFAA]);
    }

    #[test]
    fn discards_a_partial_packet_after_a_long_gap() {
        let mut decoder = Decoder::default();
        for byte in [0xAA, 0xAF, 0x11] {
            assert_eq!(decoder.push(byte, 500), None);
        }

        let after_gap = 500 + MAX_BYTE_GAP_US + 1;
        for byte in [0xAA, 0xAF, 1, 2, 3] {
            assert_eq!(decoder.push(byte, after_gap), None);
        }
        assert_eq!(decoder.push(4, after_gap), Some(0x0403_0201));
    }

    #[test]
    fn resets_framing_after_a_receive_error() {
        let mut decoder = Decoder::default();
        assert_eq!(decoder.push(0xAA, 0), None);
        assert_eq!(decoder.push(0xAF, 100), None);
        decoder.reset();
        for byte in [0xAA, 0xAF, 0xFF, 0xFF, 0xFF] {
            assert_eq!(decoder.push(byte, 400), None);
        }
        assert_eq!(decoder.push(0xFF, 500), Some(u32::MAX));
    }
}
