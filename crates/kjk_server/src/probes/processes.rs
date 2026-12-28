//! The processes of a server, as a check starts and kills them.

use std::fs::File;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};

/// What a process does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Directory,
    /// It runs the universe with this number, or waits until it is free.
    Universe(u16),
}

impl std::fmt::Display for Role {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Directory => write!(f, "the directory"),
            Self::Universe(nth) => write!(f, "the universe {nth}"),
        }
    }
}

impl Role {
    /// The words with which a program becomes such a process. The settings come after them.
    fn words(self) -> Vec<String> {
        match self {
            Self::Directory => vec!["directory".to_string()],
            Self::Universe(nth) => vec!["universe".to_string(), nth.to_string()],
        }
    }
}

struct Process {
    number: u32,
    role: Role,
    child: Child,
    log: Option<PathBuf>,
}

/// The processes of a server. Those that still run are killed when this is dropped.
pub struct Processes {
    program: PathBuf,
    settings: PathBuf,
    /// What stands after the settings when a universe starts.
    after: Vec<String>,
    /// What each process says is written into a file of its own in this folder.
    logs: Option<PathBuf>,
    running: Vec<Process>,
    /// How many were started.
    count: u32,
}

impl Processes {
    /// `program` takes the same words as `kjk-server`.
    pub const fn new(program: PathBuf, settings: PathBuf) -> Self {
        Self {
            program,
            settings,
            after: Vec::new(),
            logs: None,
            running: Vec::new(),
            count: 0,
        }
    }

    /// The program of a project gets these words after the settings when it starts a universe.
    pub fn with_words(mut self, words: Vec<String>) -> Self {
        self.after = words;
        self
    }

    /// From now on a process writes into a file in `folder` instead of the output of the check.
    pub fn with_logs(mut self, folder: PathBuf) -> Result<Self, String> {
        std::fs::create_dir_all(&folder).map_err(text)?;
        self.logs = Some(folder);
        Ok(self)
    }

    /// Starts a process. The answer is its number.
    pub fn start(&mut self, role: Role) -> Result<u32, String> {
        let number = self.count;
        self.count += 1;
        let mut command = Command::new(&self.program);
        command.args(role.words()).arg(&self.settings);
        if matches!(role, Role::Universe(_)) {
            command.args(&self.after);
        }
        let log = (self.logs.as_ref()).map(|folder| folder.join(format!("{number}.log")));
        if let Some(log) = &log {
            let file = File::create(log).map_err(text)?;
            let same = file.try_clone().map_err(text)?;
            command.stdout(Stdio::from(file)).stderr(Stdio::from(same));
        }
        let child = command.spawn();
        let child =
            child.map_err(|why| format!("{} does not start: {why}", self.program.display()))?;
        self.running.push(Process {
            number,
            role,
            child,
            log,
        });
        Ok(number)
    }

    /// The numbers of the processes with this role, the oldest one first.
    pub fn of(&self, role: Role) -> Vec<u32> {
        let same = self.running.iter().filter(|one| one.role == role);
        same.map(|one| one.number).collect()
    }

    /// The numbers by which the computer knows the processes, each with its role.
    pub fn ids(&self) -> Vec<(Role, u32)> {
        let all = self.running.iter();
        all.map(|one| (one.role, one.child.id())).collect()
    }

    /// What the process has written into its file.
    pub fn log(&self, number: u32) -> String {
        let process = self.running.iter().find(|one| one.number == number);
        let log = process.and_then(|one| one.log.as_ref());
        log.and_then(|log| std::fs::read_to_string(log).ok())
            .unwrap_or_else(String::new)
    }

    fn take(&mut self, number: u32) -> Result<Process, String> {
        let at = self.running.iter().position(|one| one.number == number);
        Ok(self.running.remove(at.ok_or("no such process")?))
    }

    /// Kills a process. It cannot save or say anything any more.
    pub fn kill(&mut self, number: u32) -> Result<(), String> {
        let mut process = self.take(number)?;
        process.child.kill().map_err(text)?;
        process.child.wait().map_err(text)?;
        Ok(())
    }

    /// Kills all processes at the same moment.
    pub fn kill_all(&mut self) -> Result<(), String> {
        for process in &mut self.running {
            process.child.kill().map_err(text)?;
        }
        for mut process in self.running.drain(..) {
            process.child.wait().map_err(text)?;
        }
        Ok(())
    }

    /// Asks a process to stop, as systemd and Docker do, and waits for it. The answer is false
    /// where a program cannot ask another one.
    pub fn stop(&mut self, number: u32) -> Result<bool, String> {
        if !cfg!(unix) {
            return Ok(false);
        }
        let mut process = self.take(number)?;
        let asked = Command::new("kill")
            .arg(process.child.id().to_string())
            .status();
        asked.map_err(text)?;
        let ended = process.child.wait().map_err(text)?;
        match ended.success() {
            true => Ok(true),
            false => Err(format!("{} did not stop well: {ended}", process.role)),
        }
    }

    /// Asks one process after the other to stop, the newest one first ([`Self::stop`]).
    pub fn stop_all(&mut self) -> Result<bool, String> {
        while let Some(last) = self.running.last() {
            if !self.stop(last.number)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Takes away the processes that ended by themselves, each with the end of what it said.
    pub fn ended(&mut self) -> Vec<(Role, ExitStatus, String)> {
        let mut ended = Vec::new();
        for process in std::mem::take(&mut self.running) {
            let mut process = process;
            match process.child.try_wait() {
                Ok(Some(status)) => {
                    let log = process.log.as_ref();
                    let said = log.and_then(|log| std::fs::read_to_string(log).ok());
                    let last = said.as_deref().and_then(|said| said.lines().last());
                    ended.push((process.role, status, last.unwrap_or("").to_string()));
                }
                _ => self.running.push(process),
            }
        }
        ended
    }

    /// It is an error when a process ended by itself.
    pub fn all_run(&mut self) -> Result<(), String> {
        match self.ended().first() {
            None => Ok(()),
            Some((role, status, _)) => Err(format!("the process of {role} ended: {status}")),
        }
    }
}

impl Drop for Processes {
    fn drop(&mut self) {
        // One that has ended already cannot be killed, and that is fine.
        for process in &mut self.running {
            let _ = process.child.kill();
            let _ = process.child.wait();
        }
    }
}

fn text(why: impl ToString) -> String {
    why.to_string()
}
