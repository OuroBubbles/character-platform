use std::io::Write;
use std::path::Path;
use std::time::Duration;

/// Per-step timing written from the fixed physics step (not from a HUD).
#[derive(Clone, Debug)]
pub struct TimingSample {
    pub step: u64,
    pub sim_time: f32,
    pub dt: f32,
    pub wall: Duration,
    pub solver_iterations: usize,
    /// Wall time of this step exceeded `dt`.
    pub overran: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TimingLog {
    pub samples: Vec<TimingSample>,
    pub solver_iterations: usize,
    pub target_hz: u32,
    /// Soft-region substeps per world step (0 = no soft region). World Hz is unchanged.
    pub soft_substeps: u32,
}

impl TimingLog {
    pub fn push(&mut self, sample: TimingSample) {
        self.samples.push(sample);
    }

    pub fn steps(&self) -> usize {
        self.samples.len()
    }

    pub fn overrun_count(&self) -> usize {
        self.samples.iter().filter(|s| s.overran).count()
    }

    pub fn mean_wall_ms(&self) -> f64 {
        if self.samples.is_empty() {
            return 0.0;
        }
        let sum: f64 = self
            .samples
            .iter()
            .map(|s| s.wall.as_secs_f64() * 1000.0)
            .sum();
        sum / self.samples.len() as f64
    }

    pub fn max_wall_ms(&self) -> f64 {
        self.samples
            .iter()
            .map(|s| s.wall.as_secs_f64() * 1000.0)
            .fold(0.0, f64::max)
    }

    /// Whether the step stayed at the target Hz: the mean wall time is
    /// within the fixed dt, and no step ran in a 70 ms-class spike
    /// (max must stay under 2.5× dt, 20.8 ms at 120 Hz).
    pub fn kept_target_hz(&self) -> bool {
        if self.samples.is_empty() {
            return false;
        }
        let budget = 1000.0 / self.target_hz as f64;
        self.mean_wall_ms() <= budget * 1.05 && self.max_wall_ms() <= budget * 2.5
    }

    pub fn write_file(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        let mut f = std::fs::File::create(path)?;
        writeln!(
            f,
            "# physics timing log — from the fixed step, not a window HUD"
        )?;
        writeln!(
            f,
            "# target_hz={} solver_iterations={} steps={} overruns={} mean_wall_ms={:.4} max_wall_ms={:.4} kept_hz={} soft_substeps={}",
            self.target_hz,
            self.solver_iterations,
            self.steps(),
            self.overrun_count(),
            self.mean_wall_ms(),
            self.max_wall_ms(),
            self.kept_target_hz(),
            self.soft_substeps
        )?;
        writeln!(f, "step,sim_time,dt,wall_ms,solver_iterations,overran")?;
        for s in &self.samples {
            writeln!(
                f,
                "{},{:.6},{:.6},{:.4},{},{}",
                s.step,
                s.sim_time,
                s.dt,
                s.wall.as_secs_f64() * 1000.0,
                s.solver_iterations,
                if s.overran { 1 } else { 0 }
            )?;
        }
        Ok(())
    }
}
