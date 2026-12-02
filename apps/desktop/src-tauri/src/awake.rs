//! Keeping the computer from idle sleep while teams work. The system's own
//! `caffeinate` holds the assertion; it is told to watch this process, so it
//! exits by itself when the app is quit, killed or crashes.

use std::process::{Child, Command, Stdio};

/// Builds the command for a process id; none where there is nothing to run.
pub type Make = fn(u32) -> Option<Command>;

/// `caffeinate -i -w <pid>`: no idle sleep for as long as that process lives.
pub fn caffeinate(pid: u32) -> Option<Command> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let mut command = Command::new("/usr/bin/caffeinate");
    command.args(["-i", "-w", &pid.to_string()]);
    Some(command)
}

/// Whether the computer should stay awake.
pub fn wanted(keep_awake: bool, working: u32) -> bool {
    keep_awake && working > 0
}

/// The assertion: held while a child runs.
pub struct Awake {
    make: Make,
    child: Option<Child>,
}

impl Awake {
    pub fn new(make: Make) -> Self {
        Self { make, child: None }
    }

    /// Hold or release the assertion. Holding twice starts nothing new; a
    /// child that died on its own is started again.
    pub fn set(&mut self, hold: bool) {
        if !hold {
            return self.release();
        }
        if self.holding() {
            return;
        }
        let Some(mut command) = (self.make)(std::process::id()) else {
            return;
        };
        match command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => self.child = Some(child),
            Err(error) => tracing::warn!(%error, "cannot keep the computer awake"),
        }
    }

    /// Whether the assertion is held now.
    pub fn holding(&mut self) -> bool {
        let Some(child) = self.child.as_mut() else {
            return false;
        };
        if matches!(child.try_wait(), Ok(None)) {
            return true;
        }
        self.child = None;
        false
    }

    fn release(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sleeper(_pid: u32) -> Option<Command> {
        let mut command = Command::new("sleep");
        command.arg("60");
        Some(command)
    }

    fn quick(_pid: u32) -> Option<Command> {
        Some(Command::new("true"))
    }

    fn nothing(_pid: u32) -> Option<Command> {
        None
    }

    #[test]
    fn stays_awake_only_while_keep_awake_is_on_and_a_team_works() {
        assert!(wanted(true, 1));
        assert!(!wanted(true, 0));
        assert!(!wanted(false, 3));
    }

    #[test]
    fn holds_once_and_lets_go_when_told() {
        let mut awake = Awake::new(sleeper);
        awake.set(true);
        let first = awake.child.as_ref().map(Child::id);
        assert!(awake.holding());
        awake.set(true);
        assert_eq!(awake.child.as_ref().map(Child::id), first);
        awake.set(false);
        assert!(!awake.holding());
        assert!(awake.child.is_none());
    }

    #[test]
    fn dropping_it_ends_the_child() {
        let mut awake = Awake::new(sleeper);
        awake.set(true);
        let pid = awake.child.as_ref().map(Child::id).expect("child");
        drop(awake);
        let alive = Command::new("kill")
            .args(["-0", &pid.to_string()])
            .output()
            .expect("kill")
            .status
            .success();
        assert!(!alive, "the child {pid} outlived the assertion");
    }

    #[test]
    fn a_child_that_died_is_started_again() {
        let mut awake = Awake::new(quick);
        awake.set(true);
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!awake.holding());
        awake.set(true);
        assert!(awake.child.is_some());
    }

    #[test]
    fn no_command_means_nothing_held() {
        let mut awake = Awake::new(nothing);
        awake.set(true);
        assert!(!awake.holding());
    }

    #[test]
    fn the_real_command_watches_this_process() {
        if let Some(command) = caffeinate(42) {
            let args: Vec<_> = command
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            assert_eq!(args, ["-i", "-w", "42"]);
        }
    }
}
