struct ViewerApp {}

impl eframe::App for ViewerApp {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        eframe::egui::CentralPanel::default().show(ui, |_ui| {});
    }
}

fn main() {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_inner_size([1280.0, 800.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Water and Sand Simulation",
        options,
        Box::new(|_cc| Ok(Box::new(ViewerApp {}))),
    )
    .expect("Failed to run viewer");
}
