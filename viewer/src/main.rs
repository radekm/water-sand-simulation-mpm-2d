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
        Box::new(|cc| {
            // Výchozí fonty egui jsou vypnuté, Inter je vložený v binárce. Používá se i místo neproporcionálního
            // písma, aby egui mělo font pro obě rodiny.
            let mut fonts = eframe::egui::FontDefinitions::empty();
            fonts.font_data.insert(
                "Inter".to_owned(),
                std::sync::Arc::new(eframe::egui::FontData::from_static(include_bytes!(
                    "../fonts/Inter_18pt-Regular.ttf"
                ))),
            );
            fonts.families.insert(eframe::egui::FontFamily::Proportional, vec!["Inter".to_owned()]);
            fonts.families.insert(eframe::egui::FontFamily::Monospace, vec!["Inter".to_owned()]);
            cc.egui_ctx.set_fonts(fonts);
            Ok(Box::new(ViewerApp {}))
        }),
    )
    .expect("Failed to run viewer");
}
