//! A bus of the OMSI 2 install running on its own, served to a tablet as the game serves it:
//!
//!     OMSI_ROOT=<OMSI 2> cargo run -p omsi-telemetry --example tablet_demo [-- <bus file>]
//!
//! It prints the address and the pairing code; the tablet's keys are pressed on the bus.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn main() {
    let root = PathBuf::from(std::env::var_os("OMSI_ROOT").expect("OMSI_ROOT: the OMSI 2 folder"));
    let bus = std::env::args().nth(1).unwrap_or_else(|| "Vehicles/HH109_Stadtbus_VHH/HHStadtbus_VHH.bus".into());
    let ty = Arc::new(omsi_sim::VehicleType::load(&root, &root.join(&bus)).expect("the bus"));
    let mut v = omsi_sim::VehicleInstance::new(ty, omsi_sim::VehicleHost::new(Default::default()));
    v.host.clock.timegap = 1.0 / 30.0;
    let mut fonts = omsi_sim::texttex::FontLibrary::new(&root);
    let decode = |p: &Path| omsi_texture::decode_file(p).ok().map(|i| (i.width, i.height, i.rgba));
    v.init_text_textures(&mut fonts, &decode);
    for var in ["elec_busbar_main_sw", "bat_switch", "elec_bat_switch", "cp_schluessel_trans", "cp_ignitionkey_trans"] {
        v.set_var(var, 1.0);
    }
    let mut tel = omsi_telemetry::Telemetry::start(None).expect("the server");
    println!("open {}  (code {})", tel.server.address(), tel.server.code().0);
    println!("or    {}", tel.server.pair_url());
    let name = bus.rsplit('/').next().unwrap_or(&bus).trim_end_matches(".bus").to_string();
    let dt = 1.0 / 30.0;
    loop {
        let t = Instant::now();
        v.update(dt);
        v.update_text_textures();
        for k in tel.frame(Some((&mut v, &name, &root)), dt) {
            println!("{} {}", if k.down { "press" } else { "let go" }, k.event);
            if k.down {
                v.trigger(&k.event);
                v.update_scripts_only(0.0);
            } else {
                v.trigger(&format!("{}_off", k.event));
            }
        }
        std::thread::sleep(Duration::from_secs_f32(dt).saturating_sub(t.elapsed()));
    }
}
