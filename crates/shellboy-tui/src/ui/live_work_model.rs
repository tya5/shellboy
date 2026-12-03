use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LiveWorkTarget {
    Shell {
        execution_id: String,
        turn_id: Option<String>,
    },
    Wait {
        operation_id: String,
        execution_id: String,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitInfo {
    pub target: Option<WaitTarget>,
    pub timeout: Option<Duration>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaitTarget {
    Shell(String),
    Run(String),
    Thread(String),
}
#[derive(Clone, Debug)]
pub struct LiveWorkRow {
    pub target: LiveWorkTarget,
    pub label: String,
    pub description: Option<String>,
    pub state: String,
    pub started_at: Option<String>,
    pub elapsed_base: Option<Duration>,
    pub last_output_at: Option<String>,
    pub wait_info: Option<WaitInfo>,
    pub output_age_base: Option<Duration>,
}
impl PartialEq for LiveWorkRow {
    fn eq(&self, other: &Self) -> bool {
        self.target == other.target
            && self.label == other.label
            && self.description == other.description
            && self.state == other.state
            && self.started_at == other.started_at
            && self.last_output_at == other.last_output_at
            && self.wait_info == other.wait_info
    }
}
impl Eq for LiveWorkRow {}
#[derive(Clone, Debug)]
pub struct LiveWorkSnapshot {
    pub run_id: String,
    pub rows: Vec<LiveWorkRow>,
    pub shells: u64,

    pub waits: Option<u64>,
    pub overflow: u64,
    pub counts_capped: bool,
    pub observed_at: Instant,
}
impl PartialEq for LiveWorkSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.run_id == other.run_id
            && self.rows == other.rows
            && self.shells == other.shells
            && self.waits == other.waits
            && self.overflow == other.overflow
            && self.counts_capped == other.counts_capped
    }
}
impl Eq for LiveWorkSnapshot {}
impl LiveWorkTarget {
    pub fn retained_bytes(&self) -> usize {
        match self {
            Self::Shell {
                execution_id,
                turn_id,
            } => execution_id.capacity() + opt_string_bytes(turn_id),
            Self::Wait {
                operation_id,
                execution_id,
            } => operation_id.capacity() + execution_id.capacity(),
        }
    }
}
impl LiveWorkSnapshot {
    pub fn retained_bytes(&self) -> usize {
        self.run_id.capacity()
            + self.rows.capacity() * std::mem::size_of::<LiveWorkRow>()
            + self
                .rows
                .iter()
                .map(|row| {
                    row.target.retained_bytes()
                        + row.label.capacity()
                        + row.state.capacity()
                        + opt_string_bytes(&row.description)
                        + opt_string_bytes(&row.started_at)
                        + opt_string_bytes(&row.last_output_at)
                        + row
                            .wait_info
                            .as_ref()
                            .and_then(|wait| wait.target.as_ref())
                            .map_or(0, |target| match target {
                                WaitTarget::Shell(id)
                                | WaitTarget::Run(id)
                                | WaitTarget::Thread(id) => id.capacity(),
                            })
                })
                .sum::<usize>()
    }
}

fn opt_string_bytes(value: &Option<String>) -> usize {
    value.as_ref().map_or(0, String::capacity)
}
