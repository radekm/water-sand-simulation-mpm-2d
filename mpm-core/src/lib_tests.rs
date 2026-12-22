use glam::{Mat2, Vec2};

use crate::{Simulation, WATER_DENSITY};

// Nahradí částice simulace pravidelně rozmístěnými částicemi (2 × 2 na buňku) v obdélníku.
fn fill_rectangle(sim: &mut Simulation, min: Vec2, max: Vec2) {
    let spacing = sim.dx / 2.0;
    let count = ((max - min) / spacing).round().as_uvec2();
    sim.positions.clear();
    for j in 0..count.y {
        for i in 0..count.x {
            sim.positions.push(min + (Vec2::new(i as f32, j as f32) + 0.5) * spacing);
        }
    }
    let particle_count = sim.positions.len();
    sim.velocities = vec![Vec2::ZERO; particle_count];
    sim.affine = vec![Mat2::ZERO; particle_count];
    sim.volume_ratio = vec![1.0; particle_count];
}

fn run_until(sim: &mut Simulation, time: f64) {
    while sim.time < time {
        let dt = sim.max_stable_dt().min((time - sim.time) as f32);
        sim.step(dt);
    }
}

#[test]
fn p2g_conserves_mass() {
    let mut sim = Simulation::dam_break(64);
    sim.step(sim.max_stable_dt());
    let grid_mass: f64 = sim.grid_mass.iter().map(|&m| m as f64).sum();
    let particle_mass = sim.positions.len() as f64 * sim.particle_mass as f64;
    assert!((grid_mass / particle_mass - 1.0).abs() < 1e-5, "grid {grid_mass}, particles {particle_mass}");
}

// Vnitřní síly od tlaku se v součtu ruší, takže těžiště volně padající kapky zrychluje přesně s g.
#[test]
fn free_fall_conserves_momentum() {
    let mut sim = Simulation::dam_break(64);
    fill_rectangle(&mut sim, Vec2::new(1.5, 1.2), Vec2::new(2.0, 1.6));
    // Kapka je na začátku stlačená, aby uvnitř vznikly velké tlakové síly.
    sim.volume_ratio.fill(0.97);
    run_until(&mut sim, 0.2);
    let mean_velocity = sim.velocities.iter().sum::<Vec2>() / sim.positions.len() as f32;
    let expected = sim.params.gravity * sim.time as f32;
    assert!((mean_velocity - expected).length() < 1e-3 * expected.length(), "{mean_velocity} vs {expected}");
}

#[test]
fn still_water_stays_still() {
    let mut sim = Simulation::dam_break(64);
    let (min, max) = sim.tank_bounds();
    let surface = min.y + 0.5;
    fill_rectangle(&mut sim, min, Vec2::new(max.x, surface));
    // Objem částic odpovídá hydrostatickému tlaku p = ρ g h, jinak by vodou probíhaly tlakové vlny.
    let params = sim.params;
    for p in 0..sim.positions.len() {
        let pressure = WATER_DENSITY * -params.gravity.y * (surface - sim.positions[p].y);
        sim.volume_ratio[p] = (1.0 + pressure / params.bulk_modulus).powf(-1.0 / params.gamma);
    }
    run_until(&mut sim, 2.0);
    let max_speed = sim.velocities.iter().map(|v| v.length()).fold(0.0, f32::max);
    let top = sim.positions.iter().map(|p| p.y).fold(0.0, f32::max);
    assert!(max_speed < 0.05, "max speed {max_speed}");
    assert!((top - surface).abs() < 0.02, "surface {top}, expected {surface}");
}

// Poloha čela vlny se porovná s experimentem Martina a Moyce (1952) pro sloupec o šířce a a výšce 2a.
// V bezrozměrných veličinách Z = x / a a T = t sqrt(2 g / a) naměřili Z ≈ 2,3 v čase T ≈ 1,9 a Z ≈ 2,8
// v čase T ≈ 2,3. Simulace bez tření a bez zpoždění při odstranění přepážky bývá mírně napřed.
#[test]
fn dam_break_front_matches_experiment() {
    let mut sim = Simulation::dam_break(128);
    let (min, _) = sim.tank_bounds();
    let width = 0.5;
    fill_rectangle(&mut sim, min, min + Vec2::new(width, 2.0 * width));
    for (time, min_front, max_front) in [(1.9, 2.2, 2.8), (2.3, 2.7, 3.3)] {
        run_until(&mut sim, time / (2.0 * 9.81 / width as f64).sqrt());
        let front = (sim.positions.iter().map(|p| p.x).fold(0.0, f32::max) - min.x) / width;
        assert!((min_front..max_front).contains(&front), "front {front} at time {time}");
    }
}

#[test]
fn dam_break_stays_in_tank_and_keeps_volume() {
    let mut sim = Simulation::dam_break(64);
    let (min, max) = sim.tank_bounds();
    for checkpoint in 1..=6 {
        run_until(&mut sim, checkpoint as f64 * 0.5);
        for p in 0..sim.positions.len() {
            let position = sim.positions[p];
            assert!(position.is_finite() && sim.velocities[p].is_finite(), "particle {p} is not finite");
            assert!(position.cmpge(min).all() && position.cmple(max).all(), "particle {p} left tank: {position}");
        }
        let mean_volume_ratio = sim.volume_ratio.iter().sum::<f32>() / sim.positions.len() as f32;
        assert!((mean_volume_ratio - 1.0).abs() < 0.01, "mean volume ratio {mean_volume_ratio}");
    }
}

// Skutečné rozmístění částic se nesmí rozejít s jejich volume_ratio. Bez korekce hustoty se voda po rozbouření
// nahromadí u dna a těžiště klesne zhruba o čtvrtinu, přestože průměrný volume_ratio zůstane 1.
#[test]
fn settled_water_keeps_density() {
    let mut sim = Simulation::dam_break(64);
    run_until(&mut sim, 10.0);
    let (min, max) = sim.tank_bounds();
    let particle_count = sim.positions.len() as f32;
    let level = particle_count * sim.particle_volume / (max.x - min.x);
    let mean_height = sim.positions.iter().map(|p| p.y - min.y).sum::<f32>() / particle_count;
    let height_ratio = mean_height / (0.5 * level);
    assert!((height_ratio - 1.0).abs() < 0.1, "mean height ratio {height_ratio}");
    // Hustota ve spodních třech řadách buněk.
    let bottom_count = sim.positions.iter().filter(|p| p.y < min.y + 3.0 * sim.dx).count() as f32;
    let bottom_density = bottom_count * sim.particle_volume / (3.0 * sim.dx * (max.x - min.x));
    assert!((bottom_density - 1.0).abs() < 0.1, "bottom density ratio {bottom_density}");
}
