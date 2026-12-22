//! One start of a favorite (ADR 0073), pure: which step starts next and which window opens when. The app asks the
//! engine for the state of every step and does what a [`Tick`] says – no timing rules here.
//!
//! Steps start from top to bottom: neighboring tunnels together (the engine queues them in this order and shows them as
//! waiting), everything else after what is before it has settled. A step that waits for the security key does not hold
//! the others back – they may log in without one.

use crate::favorites::OpenWindows;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    /// Not running: before its start, refused (port off, no sshfs) or ended by the user.
    Down,
    Busy,
    WaitingForKey,
    Up,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub tunnel: bool,
    /// It opens a window once it is up.
    pub opens: bool,
}

#[derive(Debug, Clone, Copy)]
struct Item {
    step: Step,
    started: bool,
    opened: bool,
}

#[derive(Debug, Clone)]
pub struct Run {
    items: Vec<Item>,
    windows: OpenWindows,
}

/// What to do now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tick {
    pub start: Vec<usize>,
    pub open: Vec<usize>,
    pub done: bool,
}

impl Run {
    /// `rest`: "Connect rest" – what is up already keeps its windows as they are.
    pub fn new(steps: &[Step], states: &[StepState], windows: OpenWindows, rest: bool) -> Self {
        let items = steps
            .iter()
            .zip(states)
            .map(|(step, state)| {
                let up = *state == StepState::Up;
                Item {
                    step: *step,
                    // also what is on its way already (another favorite, a click on its chip)
                    started: !matches!(state, StepState::Down | StepState::Failed),
                    opened: windows == OpenWindows::Manual || !step.opens || (rest && up),
                }
            })
            .collect();
        Self { items, windows }
    }

    /// `states`: one per step, read after the previous tick's starts.
    pub fn tick(&mut self, states: &[StepState]) -> Tick {
        let mut tick = Tick::default();
        let at = |i: usize| states.get(i).copied().unwrap_or(StepState::Down);
        if let Some(next) = self.items.iter().position(|i| !i.started) {
            let busy = |only_other: bool| {
                self.items
                    .iter()
                    .enumerate()
                    .any(|(i, item)| item.started && at(i) == StepState::Busy && !(only_other && item.step.tunnel))
            };
            if !busy(self.items[next].step.tunnel) {
                let end = if self.items[next].step.tunnel {
                    self.items[next..]
                        .iter()
                        .position(|i| !i.step.tunnel)
                        .map_or(self.items.len(), |n| next + n)
                } else {
                    next + 1
                };
                for i in next..end {
                    if !self.items[i].started {
                        self.items[i].started = true;
                        tick.start.push(i);
                    }
                }
            }
        }
        let settled = |i: usize| !matches!(at(i), StepState::Busy | StepState::WaitingForKey);
        let all = tick.start.is_empty() && self.items.iter().all(|i| i.started) && (0..self.items.len()).all(settled);
        for (i, item) in self.items.iter_mut().enumerate() {
            let now = all || self.windows == OpenWindows::Each;
            if now && !item.opened && item.started && at(i) == StepState::Up {
                item.opened = true;
                tick.open.push(i);
            }
        }
        tick.done = all;
        tick
    }

    /// Steps that have not started yet.
    pub fn waiting(&self) -> Vec<usize> {
        (0..self.items.len()).filter(|i| !self.items[*i].started).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::StepState::{Busy, Down, Failed, Up, WaitingForKey};
    use super::*;

    const DATA: Step = Step {
        tunnel: true,
        opens: true,
    };
    const TUNNEL: Step = Step {
        tunnel: true,
        opens: false,
    };
    const TERMINAL: Step = Step {
        tunnel: false,
        opens: true,
    };

    fn tick(start: &[usize], open: &[usize], done: bool) -> Tick {
        Tick {
            start: start.to_vec(),
            open: open.to_vec(),
            done,
        }
    }

    #[test]
    fn windows_together_at_the_end() {
        let steps = [DATA, TUNNEL, TERMINAL, DATA];
        let mut run = Run::new(&steps, &[Down; 4], OpenWindows::Together, false);
        assert_eq!(
            run.tick(&[Down; 4]),
            tick(&[0, 1], &[], false),
            "neighboring tunnels together"
        );
        assert_eq!(run.waiting(), [2, 3]);
        assert_eq!(run.tick(&[Up, Busy, Down, Down]), tick(&[], &[], false));
        assert_eq!(run.tick(&[Up, Failed, Down, Down]), tick(&[2], &[], false));
        assert_eq!(run.tick(&[Up, Failed, Busy, Down]), tick(&[], &[], false));
        assert_eq!(run.tick(&[Up, Failed, Up, Down]), tick(&[3], &[], false));
        assert_eq!(
            run.tick(&[Up, Failed, Up, Up]),
            tick(&[], &[0, 2, 3], true),
            "a failure does not keep the other windows"
        );
    }

    #[test]
    fn each_window_and_manual() {
        let steps = [DATA, TERMINAL];
        let mut run = Run::new(&steps, &[Down; 2], OpenWindows::Each, false);
        assert_eq!(run.tick(&[Down; 2]), tick(&[0], &[], false));
        assert_eq!(run.tick(&[Up, Down]), tick(&[1], &[0], false));
        assert_eq!(run.tick(&[Up, Busy]), tick(&[], &[], false), "once only");
        assert_eq!(run.tick(&[Up, Up]), tick(&[], &[1], true));
        let mut run = Run::new(&steps, &[Up, Up], OpenWindows::Manual, false);
        assert_eq!(run.tick(&[Up, Up]), tick(&[], &[], true));
    }

    #[test]
    fn what_is_up_already() {
        let steps = [DATA, TERMINAL];
        let mut run = Run::new(&steps, &[Up, Down], OpenWindows::Together, false);
        assert_eq!(run.tick(&[Up, Down]), tick(&[1], &[], false));
        assert_eq!(run.tick(&[Up, Up]), tick(&[], &[0, 1], true));
        let mut rest = Run::new(&steps, &[Up, Down], OpenWindows::Together, true);
        assert_eq!(rest.tick(&[Up, Down]), tick(&[1], &[], false));
        assert_eq!(
            rest.tick(&[Up, Up]),
            tick(&[], &[1], true),
            "Connect rest opens only the rest"
        );
        // everything up: a second start shows the windows again
        let mut again = Run::new(&steps, &[Up, Up], OpenWindows::Together, false);
        assert_eq!(again.tick(&[Up, Up]), tick(&[], &[0, 1], true));
    }

    #[test]
    fn waiting_for_the_key_holds_nothing_back() {
        let steps = [DATA, TERMINAL];
        let mut run = Run::new(&steps, &[Down; 2], OpenWindows::Together, false);
        assert_eq!(run.tick(&[Down; 2]), tick(&[0], &[], false));
        assert_eq!(run.tick(&[WaitingForKey, Down]), tick(&[1], &[], false));
        assert_eq!(run.tick(&[WaitingForKey, Up]), tick(&[], &[], false), "but the end");
        assert_eq!(run.tick(&[Down, Up]), tick(&[], &[1], true), "cancelled by the user");
        let mut none = Run::new(&[], &[], OpenWindows::Together, false);
        assert_eq!(none.tick(&[]), tick(&[], &[], true));
    }
}
