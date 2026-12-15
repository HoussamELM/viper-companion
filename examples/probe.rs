//! Read-only diagnostic: lists Razer HID interfaces and queries battery,
//! firmware and lighting state. Run with `cargo run --release --example probe`.
use viper_companion::hid::Hid;
use viper_companion::protocol::*;

fn show(name: &str, r: Result<[u8; 80], Error>) {
    match r {
        Ok(a) => println!("    {name:<22} OK  {:02x?}", &a[..12]),
        Err(e) => println!("    {name:<22} ERR {e:?}"),
    }
}

fn main() {
    for p in viper_companion::hid::interface_paths("vid_1532") {
        let Some(h) = Hid::open(&p) else { println!("open failed: {p}"); continue };
        let Some(i) = h.info(&p) else { println!("caps failed: {p}"); continue };
        println!("pid {:04x} page {:04x} usage {:04x} feat {}  {}", i.pid, i.usage_page, i.usage, i.feature_len, p);
        if i.feature_len != 91 { continue; }
        let led = if i.pid == 0x007e { 0x05 } else { LED_LOGO };
        show("firmware", transact(&h, 0xFF, 0x00, 0x81, &[], 2));
        show("serial", transact(&h, 0xFF, 0x00, 0x82, &[], 0x16));
        show("battery", transact(&h, 0xFF, 0x07, 0x80, &[], 2));
        show("charging", transact(&h, 0xFF, 0x07, 0x84, &[], 2));
        show("brightness", transact(&h, 0x3F, 0x0F, 0x84, &[VARSTORE, led], 3));
        show("effect(get 0x82)", transact(&h, 0x3F, 0x0F, 0x82, &[VARSTORE, led], 0x0C));
        show("idle", transact(&h, 0xFF, 0x07, 0x83, &[], 2));
        show("device mode", transact(&h, 0xFF, 0x00, 0x84, &[], 2));
    }
}
