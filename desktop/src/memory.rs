//! Measures how much memory the browser and its page processes use.

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Clone, Default)]
pub struct Sample {
    /// Our own process.
    pub app: u64,
    /// The Blood program without its pages.
    pub blood: u64,
    /// Page processes of Blood, by process id.
    pub pages: HashMap<u32, u64>,
    /// Processes of the system engine that belong to us.
    pub full: u64,
}

impl Sample {
    pub fn total(&self) -> u64 {
        self.app + self.blood + self.full + self.pages.values().sum::<u64>()
    }
}

#[derive(Clone, Default)]
pub struct Meter {
    pub sample: Arc<Mutex<Sample>>,
    /// Process id of the Blood program, 0 if it isn't running.
    pub blood: Arc<AtomicU32>,
}

impl Meter {
    /// `tick` runs after every measurement, and learns whether it differs from the last.
    pub fn start(tick: impl Fn(bool) + Send + 'static) -> Self {
        let meter = Self::default();
        let shared = meter.clone();
        std::thread::Builder::new()
            .name("memory".into())
            .spawn(move || {
                let Ok(mut system) = System::new() else { return };
                loop {
                    let sample = measure(&mut system, shared.blood.load(Ordering::Relaxed));
                    let moved = {
                        let mut old = shared.sample.lock().unwrap();
                        let moved = old.total().abs_diff(sample.total()) > 1 << 20 || old.pages.len() != sample.pages.len();
                        *old = sample;
                        moved
                    };
                    tick(moved);
                    std::thread::sleep(Duration::from_secs(2));
                }
            })
            .expect("thread");
        meter
    }

    pub fn get(&self) -> Sample {
        self.sample.lock().unwrap().clone()
    }
}

fn measure(system: &mut System, blood: u32) -> Sample {
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_memory().without_tasks());
    let me = std::process::id();
    let parents: HashMap<u32, u32> = system.processes().iter().filter_map(|(id, p)| Some((id.as_u32(), p.parent()?.as_u32()))).collect();
    let mut sample = Sample::default();
    for (id, process) in system.processes() {
        let id = id.as_u32();
        let mut at = id;
        let mut under_blood = false;
        for _ in 0..16 {
            under_blood |= at == blood && blood != 0;
            if at == me {
                break;
            }
            match parents.get(&at) {
                Some(&parent) => at = parent,
                None => break,
            }
        }
        if at != me {
            continue;
        }
        let bytes = proportional(id).unwrap_or_else(|| process.memory());
        if id == me {
            sample.app = bytes;
        } else if id == blood {
            sample.blood = bytes;
        } else if under_blood {
            sample.pages.insert(id, bytes);
        } else {
            sample.full += bytes;
        }
    }
    sample
}

/// Memory with shared parts divided among their users.
#[cfg(target_os = "linux")]
fn proportional(id: u32) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{id}/smaps_rollup")).ok()?;
    let line = text.lines().find(|l| l.starts_with("Pss:"))?;
    Some(line.split_whitespace().nth(1)?.parse::<u64>().ok()? * 1024)
}

/// What Activity Monitor shows. The usual count also holds files that macOS can drop at any time.
#[cfg(target_os = "macos")]
fn proportional(id: u32) -> Option<u64> {
    // SAFETY: the struct is plain numbers, and the flavor names its type.
    unsafe {
        let mut usage: libc::rusage_info_v2 = std::mem::zeroed();
        let done = libc::proc_pid_rusage(id as i32, libc::RUSAGE_INFO_V2, (&raw mut usage).cast());
        (done == 0).then_some(usage.ri_phys_footprint)
    }
}

#[cfg(windows)]
fn proportional(_: u32) -> Option<u64> {
    None
}
