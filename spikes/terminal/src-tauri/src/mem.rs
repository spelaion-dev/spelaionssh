//! Memory of the app and of the webview's processes.
//!
//! The webview does not live in the app's process: WebView2 and WebKitGTK start children of
//! the app, WKWebView's processes are started by launchd. A figure for "the app" is the sum
//! over all of them, and it is taken here so the same code runs on the three systems.
//!
//! Two sums are reported, because neither is right alone:
//! - `rss`: resident memory of each process added up. It counts pages shared between the
//!   processes once per process, so it is an upper bound.
//! - `private`: on Windows the private working set (Task Manager's "Memory" column), on Linux
//!   the proportional set size (`Pss` of `smaps_rollup`), which shares each shared page out.
//!   Zero on macOS.

use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcMem {
    pub pid: u32,
    pub name: String,
    pub rss: u64,
    pub private: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub at_ms: u64,
    pub rss: u64,
    pub private: u64,
    pub processes: Vec<ProcMem>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Peak {
    pub rss: u64,
    pub private: u64,
    pub samples: u64,
    /// `(ms since the app started, rss, private)`, one entry per sample.
    pub timeline: Vec<(u64, u64, u64)>,
}

pub struct Sampler {
    started: Instant,
    own_pid: Pid,
    own_start: u64,
    sys: Mutex<System>,
    peak: Mutex<Peak>,
    stop: AtomicBool,
}

impl Sampler {
    pub fn start(interval: Duration) -> Arc<Self> {
        let own_pid = Pid::from_u32(std::process::id());
        let mut sys = System::new().expect("read the process table");
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[own_pid]),
            true,
            ProcessRefreshKind::nothing(),
        );
        let own_start = sys.process(own_pid).map(|p| p.start_time()).unwrap_or(0);
        let sampler = Arc::new(Self {
            started: Instant::now(),
            own_pid,
            own_start,
            sys: Mutex::new(sys),
            peak: Mutex::new(Peak::default()),
            stop: AtomicBool::new(false),
        });
        let background = sampler.clone();
        std::thread::Builder::new()
            .name("mem-sampler".into())
            .spawn(move || {
                while !background.stop.load(Ordering::Relaxed) {
                    let snap = background.snapshot();
                    let mut peak = background.peak.lock().unwrap();
                    peak.rss = peak.rss.max(snap.rss);
                    peak.private = peak.private.max(snap.private);
                    peak.samples += 1;
                    peak.timeline.push((snap.at_ms, snap.rss, snap.private));
                    drop(peak);
                    std::thread::sleep(interval);
                }
            })
            .expect("spawn the memory sampler");
        sampler
    }

    /// Forgets the peak and the timeline: what follows is what a scenario measures.
    pub fn reset_peak(&self) {
        *self.peak.lock().unwrap() = Peak::default();
    }

    pub fn peak(&self) -> Peak {
        self.peak.lock().unwrap().clone()
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut sys = self.sys.lock().unwrap();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_memory(),
        );

        let mut children: HashMap<Pid, Vec<Pid>> = HashMap::new();
        for (pid, process) in sys.processes() {
            if let Some(parent) = process.parent() {
                children.entry(parent).or_default().push(*pid);
            }
        }
        let mut wanted: HashSet<Pid> = HashSet::new();
        let mut queue = vec![self.own_pid];
        while let Some(pid) = queue.pop() {
            if wanted.insert(pid) {
                if let Some(kids) = children.get(&pid) {
                    queue.extend(kids.iter().copied());
                }
            }
        }
        // WKWebView's processes are children of launchd, not of the app. They are taken by
        // name and by having started after the app, which is only safe on a machine where
        // nothing else opens a web view meanwhile (a CI runner).
        if cfg!(target_os = "macos") {
            for (pid, process) in sys.processes() {
                let name = process.name().to_string_lossy();
                if name.starts_with("com.apple.WebKit") && process.start_time() >= self.own_start {
                    wanted.insert(*pid);
                }
            }
        }

        let mut processes: Vec<ProcMem> = wanted
            .iter()
            .filter_map(|pid| sys.process(*pid).map(|p| (pid, p)))
            // Threads show up as processes on Linux; only whole processes are counted.
            .filter(|(_, p)| p.thread_kind().is_none())
            .map(|(pid, p)| ProcMem {
                pid: pid.as_u32(),
                name: p.name().to_string_lossy().into_owned(),
                rss: p.memory(),
                private: private_bytes(pid.as_u32(), p.virtual_memory()),
            })
            .collect();
        processes.sort_by(|a, b| b.rss.cmp(&a.rss));
        Snapshot {
            at_ms: self.started.elapsed().as_millis() as u64,
            rss: processes.iter().map(|p| p.rss).sum(),
            private: processes.iter().map(|p| p.private).sum(),
            processes,
        }
    }
}

#[cfg(target_os = "windows")]
fn private_bytes(pid: u32, _virtual_memory: u64) -> u64 {
    // The private working set: the "Memory" column of Task Manager.
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: the handle is checked before use and closed once; the counters are a plain
    // struct the call fills, and its size is passed along.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return 0;
        }
        let mut counters: PROCESS_MEMORY_COUNTERS_EX2 = std::mem::zeroed();
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        let ok = K32GetProcessMemoryInfo(
            handle,
            &mut counters as *mut PROCESS_MEMORY_COUNTERS_EX2 as *mut PROCESS_MEMORY_COUNTERS,
            size,
        );
        CloseHandle(handle);
        if ok == 0 {
            0
        } else {
            counters.PrivateWorkingSetSize as u64
        }
    }
}

#[cfg(target_os = "linux")]
fn private_bytes(pid: u32, _virtual_memory: u64) -> u64 {
    let Ok(text) = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")) else {
        return 0;
    };
    text.lines()
        .find_map(|line| line.strip_prefix("Pss:"))
        .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
        .map(|kb| kb * 1024)
        .unwrap_or(0)
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn private_bytes(_pid: u32, _virtual_memory: u64) -> u64 {
    0
}
