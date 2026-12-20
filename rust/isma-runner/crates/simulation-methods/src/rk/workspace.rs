//! Per-step buffers for the RK framework — the Rust-side counterpart of the
//! JVM `RkMethod`'s per-call allocations.
//!
//! The JVM allocates fresh `DoubleArray`s on every `attemptStep` call (stage
//! buffers, stage-state and next-state scratch, a per-stage rhs scratch).
//! The native contract requires zero steady-state allocation, so these
//! buffers live on the method instance ([`RkWorkspace`]) and are reused
//! across steps: [`RkWorkspace::ensure`] is a no-op once sized, and the step
//! loop never allocates.
//!
//! All buffers are fully written before they are read (the rhs contract
//! overwrites `out` completely, stages are overwritten each evaluation), so
//! reuse never observes stale values.

/// View of the framework's per-stage derivative buffers.
///
/// Stage `s` occupies `data[s * stride..(s + 1) * stride]` — the flat
/// equivalent of the JVM's `Array<DoubleArray>`: indexed access via
/// [`Stages::get`] mirrors `stages[s]` without per-stage allocation.
#[derive(Debug, Clone, Copy)]
pub struct Stages<'a> {
    data: &'a [f64],
    stride: usize,
}

impl<'a> Stages<'a> {
    pub(crate) fn new(data: &'a [f64], stride: usize) -> Self {
        Self { data, stride }
    }

    /// Number of stages.
    pub fn count(&self) -> usize {
        // A zero stride only occurs for the degenerate zero-dimensional
        // system, where there are no stages either.
        self.data.len().checked_div(self.stride).unwrap_or(0)
    }

    /// Stage [index], mirroring the JVM's `stages[index]`.
    ///
    /// # Panics
    ///
    /// If `index` is out of range.
    pub fn get(&self, index: usize) -> &'a [f64] {
        let start = index * self.stride;
        &self.data[start..start + self.stride]
    }
}

/// Per-step buffers for the RK framework, owned by the method instance
/// (see the module docs).
#[derive(Debug, Default)]
pub struct RkWorkspace {
    /// System dimension the buffers are sized for.
    pub(crate) n: usize,
    /// Number of stages the [`RkWorkspace::stages`] buffer is sized for.
    pub(crate) stage_count: usize,
    /// f(t, y) at the start of the step.
    pub(crate) f0: Vec<f64>,
    /// Stage derivatives: stage `s` is `stages[s * n..(s + 1) * n]`, each
    /// already multiplied by the step.
    pub(crate) stages: Vec<f64>,
    /// Stage state `y + sum_j a[s][j] * stage_j`.
    pub(crate) y_stage: Vec<f64>,
    /// Candidate next state.
    pub(crate) y_next: Vec<f64>,
    /// Scratch: f at the current stage.
    pub(crate) stage_f: Vec<f64>,
}

impl RkWorkspace {
    /// Empty workspace; sized on the first [`RkWorkspace::ensure`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Ensures the buffers are sized for dimension [n] and [stage_count]
    /// stages.
    ///
    /// No-op (no allocation) when already sized — steady-state steps never
    /// allocate. Reallocation happens only when the dimension or the stage
    /// count changes (once per simulation in practice).
    pub fn ensure(&mut self, n: usize, stage_count: usize) {
        if self.n != n || self.stage_count != stage_count {
            self.n = n;
            self.stage_count = stage_count;
            self.f0.clear();
            self.f0.resize(n, 0.0);
            self.y_stage.clear();
            self.y_stage.resize(n, 0.0);
            self.y_next.clear();
            self.y_next.resize(n, 0.0);
            self.stage_f.clear();
            self.stage_f.resize(n, 0.0);
            self.stages.clear();
            self.stages.resize(n * stage_count, 0.0);
        }
    }

    /// The system dimension the workspace is sized for.
    pub fn dimension(&self) -> usize {
        self.n
    }

    /// f(t, y) at the start of the step.
    pub fn f0(&self) -> &[f64] {
        &self.f0
    }

    /// Per-stage derivative view.
    pub fn stages(&self) -> Stages<'_> {
        Stages::new(&self.stages, self.n)
    }

    /// Candidate next state.
    pub fn y_next(&self) -> &[f64] {
        &self.y_next
    }
}
