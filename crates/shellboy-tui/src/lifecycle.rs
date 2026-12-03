//! One UI-owned shutdown display lifetime; core shutdown remains in Control.
type Progress = (u64, String, bool);
#[derive(Default)]
pub enum Lifecycle {
    #[default]
    Running,
    Quitting {
        progress: Option<Progress>,
    },
    Stopped {
        forced: bool,
    },
}
impl Lifecycle {
    pub fn begin(&mut self) {
        if matches!(self, Self::Running) {
            *self = Self::Quitting { progress: None };
        }
    }
    pub fn accept_progress(&mut self, progress: Progress) {
        if !self.is_stopped() {
            *self = Self::Quitting {
                progress: Some(progress),
            };
        }
    }
    pub fn reject_unaccepted(&mut self) {
        if matches!(self, Self::Quitting { progress: None }) {
            *self = Self::Running;
        }
    }
    pub fn stop(&mut self, forced: bool) {
        *self = Self::Stopped {
            forced: forced || self.is_forced(),
        };
    }
    pub fn progress(&self) -> Option<&Progress> {
        match self {
            Self::Quitting { progress } => progress.as_ref(),
            _ => None,
        }
    }
    pub fn blocks_input(&self) -> bool {
        !matches!(self, Self::Running)
    }
    pub fn is_quitting(&self) -> bool {
        matches!(self, Self::Quitting { .. })
    }
    pub fn is_stopped(&self) -> bool {
        matches!(self, Self::Stopped { .. })
    }
    pub fn is_forced(&self) -> bool {
        matches!(self, Self::Stopped { forced: true })
    }
}
