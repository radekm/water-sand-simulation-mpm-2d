use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec2;

// Rychlost, při které mají částice nejsvětlejší barvu [m/s].
const MAX_DISPLAYED_SPEED: f32 = 5.0;

// Stav sdílený mezi vláknem s GUI a vláknem, které počítá simulaci.
struct Shared {
    sim: mpm_core::Simulation,
    running: bool,
    // Simulace nesmí běžet rychleji než reálný čas.
    limit_to_real_time: bool,
    // Čas simulace, který se má dopočítat i při pozastavené simulaci (tlačítko Step).
    pending_time: f32,
    // Statistiky počítané vláknem simulace.
    last_dt: f32,
    steps_per_second: f32,
    // Kolik sekund simulace se spočítá za sekundu reálného času.
    speed: f32,
}

struct ViewerApp {
    shared: Arc<parking_lot::Mutex<Shared>>,
    // Počet uzlů mřížky ve směru x, projeví se po resetu.
    grid_size_x: usize,
    gravity: f32,
    sound_speed: f32,
    // Kopie dat částic pro vykreslení, aby se zámek nedržel během kreslení.
    positions: Vec<Vec2>,
    velocities: Vec<Vec2>,
    fps: f32,
}

impl eframe::App for ViewerApp {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        let frame_dt = ui.ctx().input(|input| input.unstable_dt);
        if frame_dt > 0.0 {
            self.fps += 0.05 * (1.0 / frame_dt - self.fps);
        }

        let mut shared = self.shared.lock();

        eframe::egui::Panel::left("controls").resizable(false).exact_size(260.0).show(ui, |ui| {
            ui.add_space(8.0);
            ui.heading("Dam Break");
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                let label = if shared.running { "Pause" } else { "Run" };
                if ui.button(label).clicked() {
                    shared.running = !shared.running;
                }
                let step_button = eframe::egui::Button::new("Step");
                if ui.add_enabled(!shared.running, step_button).on_hover_text("Advance by 1/60 s").clicked() {
                    shared.pending_time += 1.0 / 60.0;
                }
                if ui.button("Reset").clicked() {
                    let params = shared.sim.params;
                    shared.sim = mpm_core::Simulation::dam_break(self.grid_size_x);
                    shared.sim.params = params;
                    shared.pending_time = 0.0;
                }
            });
            ui.checkbox(&mut shared.limit_to_real_time, "Limit to real time");
            ui.add_space(12.0);

            ui.label("Grid resolution (applied on reset)");
            ui.add(eframe::egui::Slider::new(&mut self.grid_size_x, 64..=512).suffix(" nodes"));
            ui.add_space(8.0);
            ui.label("Gravity");
            ui.add(eframe::egui::Slider::new(&mut self.gravity, 0.0..=20.0).suffix(" m/s²"));
            ui.add_space(8.0);
            ui.label("Speed of sound");
            ui.add(eframe::egui::Slider::new(&mut self.sound_speed, 10.0..=100.0).suffix(" m/s"))
                .on_hover_text("Lower values allow larger time steps but make the water more compressible");

            // Rychlost zvuku c = sqrt(K γ / ρ) určuje modul K ve stavové rovnici.
            let params = &mut shared.sim.params;
            params.gravity = Vec2::new(0.0, -self.gravity);
            params.bulk_modulus = params.density * self.sound_speed * self.sound_speed / params.gamma;

            ui.add_space(16.0);
            eframe::egui::Grid::new("stats").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                let sim = &shared.sim;
                let mean_volume_ratio = sim.volume_ratio.iter().sum::<f32>() / sim.volume_ratio.len() as f32;
                ui.label("Time");
                ui.label(format!("{:.3} s", sim.time));
                ui.end_row();
                ui.label("Particles");
                ui.label(format!("{}", sim.positions.len()));
                ui.end_row();
                ui.label("Grid");
                ui.label(format!("{} × {}", sim.grid_size_x, sim.grid_size_y));
                ui.end_row();
                ui.label("Time step");
                ui.label(format!("{:.1} µs", shared.last_dt * 1e6));
                ui.end_row();
                ui.label("Steps per second");
                ui.label(format!("{:.0}", shared.steps_per_second));
                ui.end_row();
                ui.label("Speed");
                ui.label(format!("{:.2}× real time", shared.speed));
                ui.end_row();
                ui.label("Mean volume ratio");
                ui.label(format!("{mean_volume_ratio:.4}"));
                ui.end_row();
                ui.label("FPS");
                ui.label(format!("{:.0}", self.fps));
                ui.end_row();
            });
        });

        self.positions.clear();
        self.positions.extend_from_slice(&shared.sim.positions);
        self.velocities.clear();
        self.velocities.extend_from_slice(&shared.sim.velocities);
        let (tank_min, tank_max) = shared.sim.tank_bounds();
        let grid_extent = Vec2::new((shared.sim.grid_size_x - 1) as f32, (shared.sim.grid_size_y - 1) as f32)
            * shared.sim.dx;
        let particle_size = shared.sim.dx / 2.0;
        drop(shared);

        eframe::egui::CentralPanel::default().show(ui, |ui| {
            let (response, painter) = ui.allocate_painter(ui.available_size(), eframe::egui::Sense::hover());
            let area = response.rect.shrink(16.0);
            // Měřítko zachovává poměr stran, osa y míří ve světě nahoru a na obrazovce dolů.
            let scale = (area.width() / grid_extent.x).min(area.height() / grid_extent.y);
            let origin = area.center() + eframe::egui::vec2(-grid_extent.x, grid_extent.y) * scale / 2.0;
            let to_screen = |p: Vec2| origin + eframe::egui::vec2(p.x, -p.y) * scale;

            painter.rect_filled(
                eframe::egui::Rect::from_two_pos(to_screen(Vec2::ZERO), to_screen(grid_extent)),
                0.0,
                eframe::egui::Color32::from_gray(70),
            );
            painter.rect_filled(
                eframe::egui::Rect::from_two_pos(to_screen(tank_min), to_screen(tank_max)),
                0.0,
                eframe::egui::Color32::from_gray(20),
            );

            // Částice se kreslí jako čtverečky v jedné síti trojúhelníků, je to výrazně rychlejší než kruhy.
            let half_size = (particle_size * scale).max(1.5) / 2.0;
            let slow = eframe::egui::Color32::from_rgb(25, 70, 190);
            let fast = eframe::egui::Color32::from_rgb(200, 240, 255);
            let mut mesh = eframe::egui::Mesh::default();
            mesh.reserve_vertices(4 * self.positions.len());
            mesh.reserve_triangles(2 * self.positions.len());
            for (position, velocity) in self.positions.iter().zip(&self.velocities) {
                let color = slow.lerp_to_gamma(fast, (velocity.length() / MAX_DISPLAYED_SPEED).min(1.0));
                let size = eframe::egui::Vec2::splat(2.0 * half_size);
                let rect = eframe::egui::Rect::from_center_size(to_screen(*position), size);
                mesh.add_colored_rect(rect, color);
            }
            painter.add(eframe::egui::Shape::mesh(mesh));
        });

        ui.ctx().request_repaint();
    }
}

fn main() {
    let shared = Arc::new(parking_lot::Mutex::new(Shared {
        sim: mpm_core::Simulation::dam_break(128),
        running: false,
        limit_to_real_time: true,
        pending_time: 0.0,
        last_dt: 0.0,
        steps_per_second: 0.0,
        speed: 0.0,
    }));

    // Vlákno simulace počítá kroky v dávkách, mezi dávkami uvolní zámek, aby GUI mohlo číst a měnit stav.
    // Při omezení na reálný čas smí simulace dopočítat jen tolik času, kolik ho reálně uplynulo.
    let sim_shared = shared.clone();
    std::thread::spawn(move || {
        let mut last_iteration = Instant::now();
        let mut real_time_budget = 0.0f32;
        let mut stats_start = Instant::now();
        let mut stats_steps = 0u32;
        let mut stats_sim_time = 0.0f32;
        loop {
            let now = Instant::now();
            let elapsed = (now - last_iteration).as_secs_f32();
            last_iteration = now;

            let mut shared = sim_shared.lock();
            let shared = &mut *shared;
            // Rozpočet je omezený, aby simulace po zpomalení nedoháněla zpoždění příliš dlouho.
            real_time_budget = if shared.running { (real_time_budget + elapsed).min(0.1) } else { 0.0 };
            let mut stepped = false;
            while now.elapsed() < Duration::from_millis(4) {
                let mut dt = shared.sim.max_stable_dt();
                if shared.pending_time > 0.0 {
                    dt = dt.min(shared.pending_time);
                    shared.pending_time -= dt;
                } else if !shared.running || shared.limit_to_real_time && real_time_budget <= 0.0 {
                    break;
                }
                shared.sim.step(dt);
                real_time_budget -= dt;
                shared.last_dt = dt;
                stats_steps += 1;
                stats_sim_time += dt;
                stepped = true;
            }

            let stats_elapsed = stats_start.elapsed().as_secs_f32();
            if stats_elapsed >= 0.5 {
                shared.steps_per_second = stats_steps as f32 / stats_elapsed;
                shared.speed = stats_sim_time / stats_elapsed;
                stats_start = Instant::now();
                stats_steps = 0;
                stats_sim_time = 0.0;
            }

            if !stepped {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    });

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_inner_size([1280.0, 800.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Water and Sand Simulation",
        options,
        Box::new(move |cc| {
            // Výchozí fonty egui jsou vypnuté, Inter je vložený v binárce. Používá se i místo neproporcionálního
            // písma, aby egui mělo font pro obě rodiny.
            let mut fonts = eframe::egui::FontDefinitions::empty();
            fonts.font_data.insert(
                "Inter".to_owned(),
                Arc::new(eframe::egui::FontData::from_static(include_bytes!(
                    "../fonts/Inter_18pt-Regular.ttf"
                ))),
            );
            fonts.families.insert(eframe::egui::FontFamily::Proportional, vec!["Inter".to_owned()]);
            fonts.families.insert(eframe::egui::FontFamily::Monospace, vec!["Inter".to_owned()]);
            cc.egui_ctx.set_fonts(fonts);
            let params = shared.lock().sim.params;
            Ok(Box::new(ViewerApp {
                shared,
                grid_size_x: 128,
                gravity: -params.gravity.y,
                sound_speed: (params.bulk_modulus * params.gamma / params.density).sqrt(),
                positions: Vec::new(),
                velocities: Vec::new(),
                fps: 60.0,
            }))
        }),
    )
    .expect("Failed to run viewer");
}
