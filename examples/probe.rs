//! Read-only diagnostic: lists Razer HID interfaces and queries battery,
//! firmware, lighting, DPI and polling-rate state. Run with `cargo run --release --example probe`.
use viper_companion::hid::Hid;
use viper_companion::protocol::*;

fn show(name: &str, r: Result<[u8; 80], Error>) {
    match r {
        Ok(a) => println!("    {name:<22} OK  {:02x?}", &a[..12]),
        Err(e) => println!("    {name:<22} ERR {e:?}"),
    }
}

fn main() {
    // `probe --wait`: wait (up to 30 min) until a sleeping wireless mouse
    // answers, so the rest of the report isn't all "no response".
    if std::env::args().any(|a| a == "--wait") {
        eprintln!("Waiting for the mouse... move it to wake it up.");
        'wait: for _ in 0..900 {
            for p in viper_companion::hid::interface_paths("vid_1532") {
                if let Some(h) = Hid::open(&p) {
                    if h.info(&p).map_or(false, |i| i.feature_len == 91) {
                        // 0xFF is the Viper Ultimate's transaction ID; many other mice use 0x1F.
                        if [0xFF, 0x1F].iter().any(|&tid| transact(&h, tid, 0x07, 0x80, &[], 2).is_ok()) {
                            break 'wait;
                        }
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
        eprintln!("Got it.");
    }
    for p in viper_companion::hid::interface_paths("vid_1532") {
        let Some(h) = Hid::open(&p) else { println!("open failed: {p}"); continue };
        let Some(i) = h.info(&p) else { println!("caps failed: {p}"); continue };
        println!("pid {:04x} page {:04x} usage {:04x} feat {}  {}", i.pid, i.usage_page, i.usage, i.feature_len, p);
        if i.feature_len != 91 { continue; }
        let led = if i.pid == 0x007e { 0x05 } else { LED_LOGO };
        show("firmware", transact(&h, 0xFF, 0x00, 0x81, &[], 2));
        show("battery", transact(&h, 0xFF, 0x07, 0x80, &[], 2));
        show("battery (tid 1f)", transact(&h, 0x1F, 0x07, 0x80, &[], 2));
        show("charging", transact(&h, 0xFF, 0x07, 0x84, &[], 2));
        show("brightness", transact(&h, 0x3F, 0x0F, 0x84, &[VARSTORE, led], 3));
        show("effect(get 0x82)", transact(&h, 0x3F, 0x0F, 0x82, &[VARSTORE, led], 0x0C));
        show("idle", transact(&h, 0xFF, 0x07, 0x83, &[], 2));
        show("device mode", transact(&h, 0xFF, 0x00, 0x84, &[], 2));
        show("polling rate", transact(&h, 0xFF, 0x00, 0x85, &[], 1));
        show("dpi (tid ff)", transact(&h, 0xFF, 0x04, 0x85, &[NOSTORE], 7));
        show("dpi (tid 3f)", transact(&h, 0x3F, 0x04, 0x85, &[NOSTORE], 7));
        match transact(&h, 0xFF, 0x04, 0x86, &[VARSTORE], 0x26) {
            Ok(a) => println!("    {:<22} OK  {:02x?}", "dpi stages", &a[..3 + 7 * 5]),
            Err(e) => println!("    {:<22} ERR {e:?}", "dpi stages"),
        }
    }
}
