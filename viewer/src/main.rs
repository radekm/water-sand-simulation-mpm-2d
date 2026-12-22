use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec2;

// Rychlost, při které mají částice nejsvětlejší barvu [m/s].
const MAX_DISPLAYED_SPEED: f32 = 5.0;

// Pokyny z GUI pro vlákno simulace. Zámek se drží jen na dobu kopírování.
struct Control {
    running: bool,
    // Simulace nesmí běžet rychleji než reálný čas.
    limit_to_real_time: bool,
    // Čas simulace, který se má dopočítat i při pozastavené simulaci (tlačítko Step).
    pending_time: f32,
    // Požadavek na novou scénu s daným počtem buněk na šířku nádrže.
    reset: Option<usize>,
    params: mpm_core::WaterParams,
}

// Stav simulace pro vykreslení. Vlákno simulace ho zapisuje po každé dávce kroků, GUI si ho jednou za snímek
// zkopíruje. Kopírování trvá i při nejjemnější mřížce jen kolem 0,1 ms.
#[derive(Default)]
struct Snapshot {
    positions: Vec<Vec2>,
    velocities: Vec<Vec2>,
    time: f64,
    grid_size_x: usize,
    grid_size_y: usize,
    dx: f32,
    tank_min: Vec2,
    tank_max: Vec2,
    mean_volume_ratio: f32,
    last_dt: f32,
    steps_per_second: f32,
    // Kolik sekund simulace se spočítá za sekundu reálného času.
    speed: f32,
}

struct ViewerApp {
    control: Arc<parking_lot::Mutex<Control>>,
    // Budí vlákno simulace, které při pozastavené simulaci čeká na nové pokyny.
    control_changed: Arc<parking_lot::Condvar>,
    shared_snapshot: Arc<parking_lot::Mutex<Snapshot>>,
    snapshot: Snapshot,
    running: bool,
    limit_to_real_time: bool,
    // Počet buněk mřížky na šířku nádrže, projeví se po resetu.
    tank_cells_x: usize,
    gravity: f32,
    sound_speed: f32,
    fps: f32,
}

impl eframe::App for ViewerApp {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        let frame_dt = ui.ctx().input(|input| input.unstable_dt);
        // Při pozastavené simulaci se překresluje jen podle potřeby a doba mezi snímky nic neříká.
        if self.running && frame_dt > 0.0 {
            self.fps += 0.05 * (1.0 / frame_dt - self.fps);
        }

        {
            // Pole se kopírují do už alokované paměti, aby se pod zámkem nealokovalo.
            let shared = self.shared_snapshot.lock();
            let mut positions = std::mem::take(&mut self.snapshot.positions);
            let mut velocities = std::mem::take(&mut self.snapshot.velocities);
            positions.clone_from(&shared.positions);
            velocities.clone_from(&shared.velocities);
            self.snapshot = Snapshot { positions, velocities, ..*shared };
        }
        let snapshot = &self.snapshot;

        let mut step_clicked = false;
        let mut reset_clicked = false;
        eframe::egui::Panel::left("controls").resizable(false).exact_size(260.0).show(ui, |ui| {
            ui.add_space(8.0);
            ui.heading("Dam Break");
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                let label = if self.running { "Pause" } else { "Run" };
                if ui.button(label).clicked() {
                    self.running = !self.running;
                }
                let step_button = eframe::egui::Button::new("Step");
                step_clicked =
                    ui.add_enabled(!self.running, step_button).on_hover_text("Advance by 1/60 s").clicked();
                reset_clicked = ui.button("Reset").clicked();
            });
            ui.checkbox(&mut self.limit_to_real_time, "Limit to real time");
            ui.add_space(12.0);

            ui.label("Grid resolution (applied on reset)");
            ui.add(eframe::egui::Slider::new(&mut self.tank_cells_x, 64..=512).step_by(2.0).suffix(" cells"));
            ui.add_space(8.0);
            ui.label("Gravity");
            ui.add(eframe::egui::Slider::new(&mut self.gravity, 0.0..=20.0).suffix(" m/s²"));
            ui.add_space(8.0);
            ui.label("Speed of sound");
            ui.add(eframe::egui::Slider::new(&mut self.sound_speed, 10.0..=100.0).suffix(" m/s"))
                .on_hover_text("Lower values allow larger time steps but make the water more compressible");

            ui.add_space(16.0);
            eframe::egui::Grid::new("stats").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                ui.label("Time");
                ui.label(format!("{:.3} s", snapshot.time));
                ui.end_row();
                ui.label("Particles");
                ui.label(format!("{}", snapshot.positions.len()));
                ui.end_row();
                ui.label("Grid nodes");
                ui.label(format!("{} × {}", snapshot.grid_size_x, snapshot.grid_size_y));
                ui.end_row();
                ui.label("Time step");
                ui.label(format!("{:.1} µs", snapshot.last_dt * 1e6));
                ui.end_row();
                ui.label("Steps per second");
                ui.label(format!("{:.0}", snapshot.steps_per_second));
                ui.end_row();
                ui.label("Speed");
                ui.label(format!("{:.2}× real time", snapshot.speed));
                ui.end_row();
                ui.label("Mean volume ratio");
                ui.label(format!("{:.4}", snapshot.mean_volume_ratio));
                ui.end_row();
                ui.label("FPS");
                ui.label(format!("{:.0}", self.fps));
                ui.end_row();
            });
        });

        {
            let mut control = self.control.lock();
            control.running = self.running;
            control.limit_to_real_time = self.limit_to_real_time;
            if step_clicked {
                control.pending_time += 1.0 / 60.0;
            }
            if reset_clicked {
                control.reset = Some(self.tank_cells_x);
            }
            // Rychlost zvuku c = sqrt(K γ / ρ) určuje modul K ve stavové rovnici.
            let params = &mut control.params;
            params.gravity = Vec2::new(0.0, -self.gravity);
            params.bulk_modulus = mpm_core::WATER_DENSITY * self.sound_speed * self.sound_speed / params.gamma;
        }
        self.control_changed.notify_one();

        eframe::egui::CentralPanel::default().show(ui, |ui| {
            let (response, painter) = ui.allocate_painter(ui.available_size(), eframe::egui::Sense::hover());
            // Vlákno simulace ještě nevydalo první snímek.
            if snapshot.grid_size_x == 0 {
                return;
            }
            let area = response.rect.shrink(16.0);
            let grid_extent =
                Vec2::new((snapshot.grid_size_x - 1) as f32, (snapshot.grid_size_y - 1) as f32) * snapshot.dx;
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
                eframe::egui::Rect::from_two_pos(to_screen(snapshot.tank_min), to_screen(snapshot.tank_max)),
                0.0,
                eframe::egui::Color32::from_gray(20),
            );

            // Částice se kreslí jako čtverečky v jedné síti trojúhelníků, je to výrazně rychlejší než kruhy.
            let size = eframe::egui::Vec2::splat((snapshot.dx / 2.0 * scale).max(1.5));
            let slow = eframe::egui::Color32::from_rgb(25, 70, 190);
            let fast = eframe::egui::Color32::from_rgb(200, 240, 255);
            let mut mesh = eframe::egui::Mesh::default();
            mesh.reserve_vertices(4 * snapshot.positions.len());
            mesh.reserve_triangles(2 * snapshot.positions.len());
            for (position, velocity) in snapshot.positions.iter().zip(&snapshot.velocities) {
                let color = slow.lerp_to_gamma(fast, (velocity.length() / MAX_DISPLAYED_SPEED).min(1.0));
                mesh.add_colored_rect(eframe::egui::Rect::from_center_size(to_screen(*position), size), color);
            }
            painter.add(eframe::egui::Shape::mesh(mesh));
        });
    }
}

fn main() {
    let initial_tank_cells_x = 128;
    let initial_params = mpm_core::WaterParams::default();
    let control = Arc::new(parking_lot::Mutex::new(Control {
        running: false,
        limit_to_real_time: true,
        pending_time: 0.0,
        reset: None,
        params: initial_params,
    }));
    let control_changed = Arc::new(parking_lot::Condvar::new());
    let shared_snapshot = Arc::new(parking_lot::Mutex::new(Snapshot::default()));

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
                Arc::new(eframe::egui::FontData::from_static(include_bytes!("../fonts/Inter_18pt-Regular.ttf"))),
            );
            fonts.families.insert(eframe::egui::FontFamily::Proportional, vec!["Inter".to_owned()]);
            fonts.families.insert(eframe::egui::FontFamily::Monospace, vec!["Inter".to_owned()]);
            cc.egui_ctx.set_fonts(fonts);

            // Vlákno simulace vlastní stav simulace a počítá kroky v dávkách. Zámky drží jen na převzetí pokynů
            // a zápis snímku, aby GUI nikdy nečekalo na výpočet. O překreslení žádá po každém zápisu snímku.
            // Při omezení na reálný čas smí simulace dopočítat jen tolik času, kolik ho reálně uplynulo.
            let sim_control = control.clone();
            let sim_control_changed = control_changed.clone();
            let sim_shared_snapshot = shared_snapshot.clone();
            let egui_ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                let mut sim = mpm_core::Simulation::dam_break(initial_tank_cells_x);
                // Data částic ve snímku neodpovídají simulaci (na začátku, po kroku nebo po resetu).
                let mut snapshot_stale = true;
                let mut pending_time = 0.0f32;
                let mut last_dt = 0.0f32;
                let mut mean_volume_ratio = 1.0f32;
                let mut last_iteration = Instant::now();
                let mut real_time_budget = 0.0f32;
                let mut stats_start = Instant::now();
                let mut stats_steps = 0u32;
                let mut stats_sim_time = 0.0f32;
                let mut steps_per_second = 0.0f32;
                let mut speed = 0.0f32;
                loop {
                    let now = Instant::now();
                    let elapsed = (now - last_iteration).as_secs_f32();
                    last_iteration = now;

                    let (running, limit_to_real_time, reset) = {
                        let mut control = sim_control.lock();
                        pending_time += control.pending_time;
                        control.pending_time = 0.0;
                        sim.params = control.params;
                        (control.running, control.limit_to_real_time, control.reset.take())
                    };
                    if let Some(tank_cells_x) = reset {
                        let params = sim.params;
                        sim = mpm_core::Simulation::dam_break(tank_cells_x);
                        sim.params = params;
                        pending_time = 0.0;
                        last_dt = 0.0;
                        snapshot_stale = true;
                    }

                    // Rozpočet je omezený, aby simulace po zpomalení nedoháněla zpoždění příliš dlouho. Bez omezení
                    // na reálný čas se nevede, jinak by po zapnutí omezení simulace stála, dokud by ji čas nedohnal.
                    let use_budget = running && limit_to_real_time;
                    real_time_budget = if use_budget { (real_time_budget + elapsed).min(0.1) } else { 0.0 };
                    let mut stepped = false;
                    while now.elapsed() < Duration::from_millis(4) {
                        let mut dt = sim.max_stable_dt();
                        if pending_time > 0.0 {
                            dt = dt.min(pending_time);
                            pending_time -= dt;
                        } else if !running || use_budget && real_time_budget <= 0.0 {
                            break;
                        }
                        sim.step(dt);
                        if use_budget {
                            real_time_budget -= dt;
                        }
                        last_dt = dt;
                        stats_steps += 1;
                        stats_sim_time += dt;
                        stepped = true;
                    }
                    snapshot_stale |= stepped;

                    let stats_elapsed = stats_start.elapsed().as_secs_f32();
                    if stats_elapsed >= 0.5 {
                        steps_per_second = stats_steps as f32 / stats_elapsed;
                        speed = stats_sim_time / stats_elapsed;
                        stats_start = Instant::now();
                        stats_steps = 0;
                        stats_sim_time = 0.0;
                    }
                    // Není co počítat, vlákno po zápisu snímku počká na nové pokyny.
                    let idle = !running && pending_time <= 0.0;
                    if idle {
                        steps_per_second = 0.0;
                        speed = 0.0;
                        stats_steps = 0;
                        stats_sim_time = 0.0;
                    }

                    if snapshot_stale {
                        mean_volume_ratio = sim.volume_ratio.iter().sum::<f32>() / sim.volume_ratio.len() as f32;
                    }
                    {
                        let mut snapshot = sim_shared_snapshot.lock();
                        if snapshot_stale {
                            snapshot.positions.clone_from(&sim.positions);
                            snapshot.velocities.clone_from(&sim.velocities);
                            snapshot.time = sim.time;
                            snapshot.grid_size_x = sim.grid_size_x;
                            snapshot.grid_size_y = sim.grid_size_y;
                            snapshot.dx = sim.dx;
                            (snapshot.tank_min, snapshot.tank_max) = sim.tank_bounds();
                            snapshot.mean_volume_ratio = mean_volume_ratio;
                        }
                        snapshot.last_dt = last_dt;
                        snapshot.steps_per_second = steps_per_second;
                        snapshot.speed = speed;
                    }
                    snapshot_stale = false;
                    egui_ctx.request_repaint();

                    if idle {
                        let mut control = sim_control.lock();
                        while !control.running && control.pending_time <= 0.0 && control.reset.is_none() {
                            sim_control_changed.wait(&mut control);
                        }
                        // Doba čekání se nepočítá do rozpočtu reálného času ani do statistik.
                        last_iteration = Instant::now();
                        stats_start = last_iteration;
                    } else if !stepped {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
            });

            Ok(Box::new(ViewerApp {
                control,
                control_changed,
                shared_snapshot,
                snapshot: Snapshot::default(),
                running: false,
                limit_to_real_time: true,
                tank_cells_x: initial_tank_cells_x,
                gravity: -initial_params.gravity.y,
                sound_speed: (initial_params.bulk_modulus * initial_params.gamma / mpm_core::WATER_DENSITY).sqrt(),
                fps: 60.0,
            }))
        }),
    )
    .expect("Failed to run viewer");
}
