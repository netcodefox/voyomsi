//! The devices of buses of the original OMSI 2 install (`OMSI_ROOT`): found, drawn, pressed.
//! `OMSI_TELEMETRY_OUT` names a folder the displays are written to as PNG files.

use omsi_telemetry::{device, display, layout, Kind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn root() -> Option<PathBuf> {
    std::env::var_os("OMSI_ROOT").map(PathBuf::from).filter(|r| r.join("Vehicles").is_dir())
}

fn load(root: &Path, bus: &str) -> Option<omsi_sim::VehicleInstance> {
    let path = root.join(bus);
    if !path.exists() {
        eprintln!("skipped: no {}", path.display());
        return None;
    }
    let ty = Arc::new(omsi_sim::VehicleType::load(root, &path).expect(bus));
    let mut v = omsi_sim::VehicleInstance::new(ty, omsi_sim::VehicleHost::new(Default::default()));
    v.host.clock.timegap = 1.0 / 30.0;
    let mut fonts = omsi_sim::texttex::FontLibrary::new(root);
    let decode = |p: &Path| omsi_texture::decode_file(p).ok().map(|i| (i.width, i.height, i.rgba));
    v.init_text_textures(&mut fonts, &decode);
    Some(v)
}

/// Some seconds of the bus with its electrics on, as the game runs them.
fn run(v: &mut omsi_sim::VehicleInstance, seconds: f32) {
    for _ in 0..(seconds * 30.0) as usize {
        v.update(1.0 / 30.0);
        v.update_text_textures();
    }
}

fn press(v: &mut omsi_sim::VehicleInstance, event: &str) {
    assert!(v.trigger(event), "{event}");
    v.update_scripts_only(0.0);
    run(v, 0.2);
    v.trigger(&format!("{event}_off"));
    run(v, 0.3);
}

fn save(name: &str, pic: &display::Picture) {
    if let Some(dir) = std::env::var_os("OMSI_TELEMETRY_OUT") {
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(Path::new(&dir).join(format!("{name}.png")), pic.png()).unwrap();
    }
}

fn power_on(v: &mut omsi_sim::VehicleInstance) {
    // the battery and the key turned, the way a driver starts the bus
    for var in ["elec_busbar_main", "bat_switch", "elec_busbar_av", "cp_hauptschalter", "cp_schluessel_trans", "cp_ignitionkey_trans", "elec_busbar_on", "elec_busbar_main_sw", "elec_bat_switch"] {
        v.set_var(var, 1.0);
    }
}

#[test]
#[ignore = "needs the original OMSI 2 install (OMSI_ROOT)"]
fn the_hamburg_bus_has_an_atron_fr_compact() {
    let Some(root) = root() else { return };
    let Some(mut v) = load(&root, "Vehicles/HH109_Stadtbus_VHH/HHStadtbus_VHH.bus") else { return };
    power_on(&mut v);
    run(&mut v, 3.0);
    let devices = device::find_devices(&v);
    for d in &devices {
        eprintln!("{} {:?} {} keys, layers {:?}, display {:?}, layout {}", d.word, d.kind, d.keys.len(), d.layers.len(), d.display, d.layout);
        for k in &d.keys {
            eprintln!("  {} {:?} {:?} {:?} panel {}", k.event, k.role, k.label, k.rect, k.panel);
        }
        let front = device::front_of(&device::display_geometry(&v, &d.layers)).unwrap();
        for &i in &d.layers {
            let def = &v.ty.model.meshes[v.ty.meshes[i].def_index];
            eprintln!("  layer {} {:?} visible {}", def.file, device::bounds_on(&front, &device::geometry(&v, i, true)), v.mesh_props[i].visible);
        }
    }
    let atron = devices.iter().find(|d| d.word == "atron").expect("the Atron");
    assert_eq!(atron.kind, Kind::Printer);
    assert_eq!(atron.layout, layout::ATRON_FR_COMPACT);
    assert_eq!(layout::bound(atron), 23);
    assert!(atron.display.is_some());
    assert!(!atron.layers.is_empty());
    // the keys lie on the front, the softkeys either side of the display
    let key = |r: &str| atron.keys.iter().find(|k| k.role.as_deref() == Some(r)).unwrap();
    let disp = atron.display.unwrap();
    assert!(key("l1").rect[0] < disp[0] && key("r1").rect[0] > disp[0] + disp[2] * 0.9, "{:?} {:?} {disp:?}", key("l1").rect, key("r1").rect);
    assert!(key("l1").rect[1] < key("l5").rect[1]);
    assert!(key("7").rect[1] < key("1").rect[1] && key("1").rect[0] < key("3").rect[0]);

    let mut comp = display::Compositor::new(v.ty.texture_dirs(&root));
    let before = comp.draw(&mut v, atron).expect("a picture of the display");
    save("atron_before", &before);
    let face = comp.face(&mut v, atron).expect("a picture of the face");
    save("atron_face", &face);
    assert!(before.width >= 200 && before.height >= 100, "{}x{}", before.width, before.height);
    // the display shows something: not one colour
    let first = &before.rgba[0..4];
    assert!(before.rgba.chunks(4).any(|c| c != first));
    // keys change what it shows
    for k in ["atron_t_F", "atron_t_L1", "atron_t_1", "atron_t_OK"] {
        press(&mut v, k);
    }
    let after = comp.draw(&mut v, atron).unwrap();
    save("atron_after", &after);
    assert_ne!(before.hash(), after.hash(), "the keys changed nothing on the display");
}

#[test]
#[ignore = "needs the original OMSI 2 install (OMSI_ROOT)"]
fn the_sd202_has_an_ibis_and_a_ticket_printer() {
    let Some(root) = root() else { return };
    let Some(mut v) = load(&root, "Vehicles/MAN_SD202/MAN_D86_drucker.bus") else { return };
    power_on(&mut v);
    run(&mut v, 3.0);
    let devices = device::find_devices(&v);
    for d in &devices {
        eprintln!("{} {:?} {} keys, layers {:?}, display {:?}, layout {}", d.word, d.kind, d.keys.len(), d.layers.len(), d.display, d.layout);
    }
    let ibis = devices.iter().find(|d| d.kind == Kind::Ibis).expect("the IBIS");
    assert!(ibis.keys.len() >= 16);
    for r in ["0", "9", "clear", "enter"] {
        assert!(ibis.keys.iter().any(|k| k.role.as_deref() == Some(r)), "{r}");
    }
    let printer = devices.iter().find(|d| d.kind == Kind::Printer).expect("the ticket printer");
    assert!(printer.keys.len() >= 10);
    for &i in &ibis.layers {
        for (_, t) in device::display_slots(&v, i) {
            if let device::Shows::Text(n) = t {
                eprintln!("  IBIS text {n}: {:?} = {:?}", v.ty.model.text_textures[n].variable, v.text_textures[n].last_text);
            }
        }
    }
    let mut comp = display::Compositor::new(v.ty.texture_dirs(&root));
    let before = comp.draw(&mut v, ibis).expect("the IBIS display");
    save("ibis_before", &before);
    save("ibis_face", &comp.face(&mut v, ibis).expect("the IBIS face"));
    if let Some(p) = comp.face(&mut v, printer) {
        save("printer_face", &p);
    }
    for k in ["IBIS_setmode_linie_kurs", "IBIS_1", "IBIS_2"] {
        press(&mut v, k);
    }
    let after = comp.draw(&mut v, ibis).unwrap();
    save("ibis_after", &after);
    assert_ne!(before.hash(), after.hash(), "typing on the IBIS changed nothing on its display");
    if let Some(p) = comp.draw(&mut v, printer) {
        save("printer", &p);
    }
}
