#![windows_subsystem = "windows"]
mod archive;
mod capture;
mod dialogs;
mod inventory;
mod lab;
mod net;
mod pairs;
mod recording;
mod studio;
mod style;
use eframe::egui::*;
fn app_icon() -> IconData {
    let image = image::load_from_memory(include_bytes!("../assets/TraceDesk.png"))
        .expect("embedded icon")
        .into_rgba8();
    IconData {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    }
}
fn main() -> eframe::Result {
    let args: Vec<_> = std::env::args_os().collect();
    if args.get(1).is_some_and(|x| x == "--run-suite") {
        std::process::exit(lab::run_cli(&args[2..]));
    }
    let preview = if args.get(1).is_some_and(|x| x == "--preview") {
        args.get(2).map(std::path::PathBuf::from)
    } else {
        None
    };
    let small = args.iter().any(|x| x == "--small");
    let opts = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_icon(app_icon())
            .with_inner_size(if small { [1010., 708.] } else { [1280., 828.] })
            .with_min_inner_size([1010., 708.]),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "TraceDesk    /    设备监视器",
        opts,
        Box::new(move |cc| Ok(Box::new(studio::Studio::new(&cc.egui_ctx, preview)))),
    )
}
