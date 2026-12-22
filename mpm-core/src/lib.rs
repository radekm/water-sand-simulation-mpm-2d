// Simulační jádro (MLS-MPM ve 2D). Nezávisí na žádné grafické knihovně.
//
// Jednotky jsou SI (metry, sekundy, kilogramy). Souřadnice y míří nahoru.

use glam::{IVec2, Mat2, Vec2};

#[cfg(test)]
mod lib_tests;

// Počet vrstev uzlů u každého okraje mřížky, které tvoří stěnu nádrže.
pub const WALL_NODES: usize = 3;

// Klidová hustota vody [kg/m³].
pub const WATER_DENSITY: f32 = 1000.0;

// Fyzikální parametry vody. Lze je měnit mezi kroky simulace.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterParams {
    pub gravity: Vec2,
    // Konstanta K ve stavové rovnici p = K (J^(-γ) - 1) [Pa].
    pub bulk_modulus: f32,
    // Exponent γ ve stavové rovnici.
    pub gamma: f32,
    // Jak rychle se poměr objemu částic přitahuje ke skutečné hustotě na mřížce [1/s], 0 korekci vypne.
    pub density_correction_rate: f32,
}

impl Default for WaterParams {
    fn default() -> Self {
        // Rychlost zvuku c = sqrt(K γ / ρ) = 50 m/s. Skutečná voda má 1480 m/s, to by vyžadovalo příliš malý
        // časový krok. Pro slabou stlačitelnost stačí, aby c bylo zhruba desetkrát větší než rychlost proudění.
        Self {
            gravity: Vec2::new(0.0, -9.81),
            bulk_modulus: 2.5e6 / 7.0,
            gamma: 7.0,
            density_correction_rate: 0.3,
        }
    }
}

// Stav simulace. Částice i mřížka jsou uložené jako struktura polí, paměť mřížky je alokovaná předem.
pub struct Simulation {
    pub params: WaterParams,

    // Počet uzlů mřížky ve směru x a y. Uzel (i, j) leží v bodě (i dx, j dx).
    pub grid_size_x: usize,
    pub grid_size_y: usize,
    pub dx: f32,
    // Hmotnost a hybnost (po výpočtu na mřížce rychlost) v uzlech, index uzlu je j * grid_size_x + i.
    pub grid_mass: Vec<f32>,
    pub grid_velocity: Vec<Vec2>,
    // Objem vnitřku nádrže, který připadá na uzel (integrál jeho váhové funkce). U stěn je menší než dx².
    pub grid_volume: Vec<f32>,

    // Hmotnost a počáteční objem jedné částice (všechny částice jsou stejné).
    pub particle_mass: f32,
    pub particle_volume: f32,
    pub positions: Vec<Vec2>,
    pub velocities: Vec<Vec2>,
    // Afinní matice rychlosti C z APIC, odhad gradientu rychlosti v okolí částice.
    pub affine: Vec<Mat2>,
    // Poměr aktuálního a počátečního objemu částice (determinant deformačního gradientu).
    pub volume_ratio: Vec<f32>,

    // Čas simulace [s]. Přesnost f32 by při sčítání velmi malých kroků nestačila.
    pub time: f64,
}

impl Simulation {
    // Nádrž s vnitřními rozměry 4 × 2 m, v levém dolním rohu sloupec vody 1 m široký a 1,2 m vysoký.
    // `tank_cells_x` je počet buněk mřížky na šířku vnitřku nádrže, na výšku je jich polovina.
    pub fn dam_break(tank_cells_x: usize) -> Self {
        assert!(tank_cells_x >= 32 && tank_cells_x.is_multiple_of(2), "Cell count must be even and at least 32");
        // Vnitřek nádrže začíná i končí v posledním uzlu stěny, za ním je na každé straně WALL_NODES - 1 uzlů.
        let grid_size_x = tank_cells_x + 1 + 2 * (WALL_NODES - 1);
        let grid_size_y = tank_cells_x / 2 + 1 + 2 * (WALL_NODES - 1);
        let dx = 4.0 / tank_cells_x as f32;
        let params = WaterParams::default();

        // Do každé buňky mřížky se vloží 2 × 2 částice v pravidelném rozestupu.
        let spacing = dx / 2.0;
        let origin = Vec2::splat((WALL_NODES - 1) as f32 * dx);
        let count_x = (1.0 / spacing).round() as usize;
        let count_y = (1.2 / spacing).round() as usize;
        let mut positions = Vec::with_capacity(count_x * count_y);
        for j in 0..count_y {
            for i in 0..count_x {
                positions.push(origin + (Vec2::new(i as f32, j as f32) + 0.5) * spacing);
            }
        }

        // Integrál jednorozměrného kvadratického B-splinu přes vnitřek nádrže v jednotkách dx.
        let axis_volume = |node: usize, node_count: usize| -> f32 {
            match node.min(node_count - 1 - node) + 1 {
                WALL_NODES => 0.5,
                n if n + 1 == WALL_NODES => 1.0 / 48.0,
                n if n == WALL_NODES + 1 => 47.0 / 48.0,
                n if n > WALL_NODES => 1.0,
                _ => 0.0,
            }
        };
        let mut grid_volume = Vec::with_capacity(grid_size_x * grid_size_y);
        for j in 0..grid_size_y {
            for i in 0..grid_size_x {
                grid_volume.push(axis_volume(i, grid_size_x) * axis_volume(j, grid_size_y) * dx * dx);
            }
        }

        let particle_count = positions.len();
        let particle_volume = spacing * spacing;
        Self {
            params,
            grid_size_x,
            grid_size_y,
            dx,
            grid_mass: vec![0.0; grid_size_x * grid_size_y],
            grid_velocity: vec![Vec2::ZERO; grid_size_x * grid_size_y],
            grid_volume,
            particle_mass: WATER_DENSITY * particle_volume,
            particle_volume,
            positions,
            velocities: vec![Vec2::ZERO; particle_count],
            affine: vec![Mat2::ZERO; particle_count],
            volume_ratio: vec![1.0; particle_count],
            time: 0.0,
        }
    }

    // Největší časový krok, při kterém je krok stabilní (podmínka CFL). Uvažuje rychlost zvuku v nejstlačenější
    // částici i největší rychlost částic.
    pub fn max_stable_dt(&self) -> f32 {
        let params = &self.params;
        // Ze stavové rovnice c² = dp/dρ = K γ / ρ₀ · J^(1-γ), stlačením tedy rychlost zvuku roste.
        let min_volume_ratio = self.volume_ratio.iter().copied().fold(1.0, f32::min);
        let stiffness = params.bulk_modulus * params.gamma * min_volume_ratio.powf(1.0 - params.gamma);
        let sound_speed = (stiffness / WATER_DENSITY).sqrt();
        let max_speed = self.velocities.iter().map(|v| v.length()).fold(0.0, f32::max);
        0.4 * self.dx / (sound_speed + max_speed)
    }

    // Vnitřek nádrže (levý dolní a pravý horní roh). Stěny tvoří uzly ležící na hranici a za ní.
    pub fn tank_bounds(&self) -> (Vec2, Vec2) {
        let wall = (WALL_NODES - 1) as f32;
        let min = Vec2::splat(wall * self.dx);
        let max = Vec2::new((self.grid_size_x - 1) as f32 - wall, (self.grid_size_y - 1) as f32 - wall) * self.dx;
        (min, max)
    }

    // Jeden krok simulace o délce `dt`: vymazání mřížky, P2G, výpočet na mřížce, G2P.
    pub fn step(&mut self, dt: f32) {
        let params = self.params;
        let dx = self.dx;
        let inv_dx = 1.0 / dx;
        // Inverze momentové matice MLS pro kvadratický B-spline, M⁻¹ = 4 / dx² I.
        let inv_moment = 4.0 * inv_dx * inv_dx;
        let size_x = self.grid_size_x;
        let size_y = self.grid_size_y;

        // Váhy kvadratického B-splinu ve třech uzlech kolem částice. `base` je index levého dolního uzlu
        // a `offset` poloha částice vůči němu v jednotkách dx (v rozsahu 0,5 až 1,5).
        let kernel = |position: Vec2| -> (IVec2, Vec2, [Vec2; 3]) {
            let base = (position * inv_dx - 0.5).floor();
            let offset = position * inv_dx - base;
            let weights = [
                0.5 * (1.5 - offset) * (1.5 - offset),
                0.75 - (offset - 1.0) * (offset - 1.0),
                0.5 * (offset - 0.5) * (offset - 0.5),
            ];
            (base.as_ivec2(), offset, weights)
        };

        // Vymazání mřížky.
        self.grid_mass.fill(0.0);
        self.grid_velocity.fill(Vec2::ZERO);

        // P2G: přenos hmotnosti a hybnosti z částic do uzlů. Síla od tlaku je přičtena rovnou do hybnosti
        // (MLS-MPM).
        for p in 0..self.positions.len() {
            let (base, offset, weights) = kernel(self.positions[p]);
            let volume_ratio = self.volume_ratio[p];
            let pressure = params.bulk_modulus * (volume_ratio.powf(-params.gamma) - 1.0);
            // Cauchyho napětí tekutiny je σ = -p I, objem částice je V₀ J.
            let stress_term = dt * self.particle_volume * volume_ratio * pressure * inv_moment;
            let affine_momentum = Mat2::from_diagonal(Vec2::splat(stress_term)) + self.particle_mass * self.affine[p];
            let momentum = self.particle_mass * self.velocities[p];
            for j in 0..3 {
                for i in 0..3 {
                    let weight = weights[i].x * weights[j].y;
                    let node_offset = (Vec2::new(i as f32, j as f32) - offset) * dx;
                    let node = (base.y as usize + j) * size_x + base.x as usize + i;
                    self.grid_mass[node] += weight * self.particle_mass;
                    self.grid_velocity[node] += weight * (momentum + affine_momentum * node_offset);
                }
            }
        }

        // Výpočet na mřížce: hybnost na rychlost, gravitace a stěny nádrže. Na stěně se nuluje složka rychlosti
        // mířící do stěny, tečná složka zůstává (stěna s prokluzem) a voda se od stěny může odtrhnout.
        for j in 0..size_y {
            for i in 0..size_x {
                let node = j * size_x + i;
                let mass = self.grid_mass[node];
                if mass <= 0.0 {
                    continue;
                }
                let mut velocity = self.grid_velocity[node] / mass + dt * params.gravity;
                if i < WALL_NODES && velocity.x < 0.0 || i >= size_x - WALL_NODES && velocity.x > 0.0 {
                    velocity.x = 0.0;
                }
                if j < WALL_NODES && velocity.y < 0.0 || j >= size_y - WALL_NODES && velocity.y > 0.0 {
                    velocity.y = 0.0;
                }
                self.grid_velocity[node] = velocity;
            }
        }

        // G2P: nová rychlost a afinní matice částic z uzlů, aktualizace objemu a posun částic.
        // Částice, které by i přes podmínky na stěnách pronikly ven, se vrátí do nádrže.
        let (min_position, max_position) = self.tank_bounds();
        for p in 0..self.positions.len() {
            let (base, offset, weights) = kernel(self.positions[p]);
            let mut velocity = Vec2::ZERO;
            let mut affine = Mat2::ZERO;
            let mut mass = 0.0;
            let mut volume = 0.0;
            for j in 0..3 {
                for i in 0..3 {
                    let weight = weights[i].x * weights[j].y;
                    let node_offset = (Vec2::new(i as f32, j as f32) - offset) * dx;
                    let node = (base.y as usize + j) * size_x + base.x as usize + i;
                    let node_velocity = self.grid_velocity[node];
                    mass += weight * self.grid_mass[node];
                    volume += weight * self.grid_volume[node];
                    velocity += weight * node_velocity;
                    // Vnější součin v (x_i - x_p)ᵀ.
                    affine += weight * Mat2::from_cols(node_velocity * node_offset.x, node_velocity * node_offset.y);
                }
            }
            affine *= inv_moment;
            self.velocities[p] = velocity;
            self.affine[p] = affine;
            // Relativní změna objemu za krok je přibližně dt · div v = dt · stopa C.
            let volume_ratio = self.volume_ratio[p] * (1.0 + dt * (affine.x_axis.x + affine.y_axis.y));
            // Integrací se J postupně rozejde se skutečnou hustotou částic a voda by se hromadila u dna. Proto se
            // pomalu přitahuje k poměru ρ₀ / ρ z mřížky. U hladiny je hustota na mřížce menší jen proto, že část
            // okolí je prázdná, cíl je tedy nejvýš 1 (nulový tlak).
            let target_ratio = (WATER_DENSITY * volume / mass).min(1.0);
            let correction = (params.density_correction_rate * dt).min(1.0);
            self.volume_ratio[p] = volume_ratio + correction * (target_ratio - volume_ratio);
            self.positions[p] = (self.positions[p] + dt * velocity).clamp(min_position, max_position);
        }

        self.time += dt as f64;
    }
}
