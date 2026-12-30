use sha1::{Digest, Sha1};
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=../../device.yml");
    let spec = fs::read_to_string("../../device.yml").unwrap();
    let normalized = spec.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("interface.bin"), Sha1::digest(normalized)).unwrap();
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "none" {
        return;
    }
    let memory = if cfg!(feature = "rp2350") {
        "MEMORY { FLASH : ORIGIN = 0x10000000, LENGTH = 4M
                  RAM : ORIGIN = 0x20000000, LENGTH = 512K }
         SECTIONS {
             .start_block : ALIGN(4) {
                 KEEP(*(.start_block))
                 KEEP(*(.boot_info))
             } > FLASH
         } INSERT AFTER .vector_table;
         _stext = ALIGN(ADDR(.start_block) + SIZEOF(.start_block), 8);"
    } else {
        "MEMORY { BOOT2 : ORIGIN = 0x10000000, LENGTH = 256
                  FLASH : ORIGIN = 0x10000100, LENGTH = 2M - 256
                  RAM : ORIGIN = 0x20000000, LENGTH = 264K }
         SECTIONS { .boot2 ORIGIN(BOOT2) : { KEEP(*(.boot2)); } > BOOT2 } INSERT BEFORE .text;"
    };
    fs::write(out.join("memory.x"), memory).unwrap();
    println!("cargo:rustc-link-search={}", out.display());
    println!("cargo:rustc-link-arg=-Tlink.x");
}
