//! Two real OS processes write the same state file at the same time, as the desktop app and
//! `spelaionssh mcp` do (ADR-013).
//!
//! The test re-runs its own executable twice, each time running only `writer_process`, which
//! does nothing unless the parent set `CHILD_ENV`. Both children open a file that does not
//! exist yet, so they also race to create and migrate it.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant, SystemTime};

use spelaionssh_store::{ConnectionRef, Store};

const CHILD_ENV: &str = "SPELAIONSSH_STORE_TEST_WRITER";
const ROUNDS: u64 = 300;
const WAIT_LIMIT: Duration = Duration::from_secs(60);

/// What the parent tells a child: the file, the start signal and the child's name.
struct Job {
    db: PathBuf,
    go: PathBuf,
    name: String,
}

impl Job {
    /// The file a child creates once it is running and waiting for the start signal.
    fn ready(&self) -> PathBuf {
        self.go.with_extension(format!("{}-ready", self.name))
    }

    fn to_env(&self) -> String {
        format!(
            "{}\n{}\n{}",
            self.db.display(),
            self.go.display(),
            self.name
        )
    }

    fn from_env(value: &str) -> Self {
        let mut parts = value.split('\n');
        let mut next = || parts.next().expect("a malformed writer job").to_owned();
        Self {
            db: PathBuf::from(next()),
            go: PathBuf::from(next()),
            name: next(),
        }
    }
}

fn unix_ms() -> u128 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_millis()
}

fn wait_for(path: &Path) {
    let start = Instant::now();
    while !path.exists() {
        assert!(
            start.elapsed() < WAIT_LIMIT,
            "{} never appeared",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
#[ignore = "run as a child process by two_processes_write_at_once"]
fn writer_process() {
    let Ok(value) = std::env::var(CHILD_ENV) else {
        return;
    };
    let job = Job::from_env(&value);
    std::fs::write(job.ready(), b"ready").unwrap();
    wait_for(&job.go);

    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(async {
        let first = unix_ms();
        let store = Store::open(&job.db).await.unwrap();
        let shared = ConnectionRef::personal("shared");
        for round in 0..ROUNDS {
            store
                .record_opened(shared.clone(), SystemTime::now())
                .await
                .unwrap();
            let own = ConnectionRef::in_folder(&job.name, format!("server-{round}"));
            store.record_opened(own, SystemTime::now()).await.unwrap();
        }
        let last = unix_ms();
        // Read by the parent to check that the two writers overlapped in time. The test
        // harness may have printed the test's name on the same line.
        println!(
            "
WRITES {first} {last}"
        );
    });
}

fn spawn_writer(job: &Job) -> std::process::Child {
    Command::new(std::env::current_exe().unwrap())
        .args([
            "writer_process",
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD_ENV, job.to_env())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap()
}

/// The `(first, last)` write times a child printed.
fn write_span(name: &str, output: &Output) -> (u128, u128) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "writer {name} failed: {}\n--- stdout\n{stdout}\n--- stderr\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let line = stdout
        .lines()
        .find_map(|line| line.split_once("WRITES ").map(|(_, times)| times))
        .unwrap_or_else(|| panic!("writer {name} did not run its writes:\n{stdout}"));
    let mut times = line.split(' ').map(|t| t.parse::<u128>().unwrap());
    (times.next().unwrap(), times.next().unwrap())
}

#[tokio::test]
async fn two_processes_write_at_once() {
    let dir = spelaionssh_testing::folder();
    let db = dir.path().join("ssh").join("state.db");
    let go = dir.path().join("go");
    let jobs: Vec<_> = ["app", "mcp"]
        .into_iter()
        .map(|name| Job {
            db: db.clone(),
            go: go.clone(),
            name: name.to_owned(),
        })
        .collect();

    let children: Vec<_> = jobs.iter().map(spawn_writer).collect();
    // Once both are running and waiting, let them go together: how long each takes to start
    // does not decide whether they overlap.
    for job in &jobs {
        wait_for(&job.ready());
    }
    std::fs::write(&go, b"go").unwrap();
    let outputs: Vec<_> = children
        .into_iter()
        .map(|child| child.wait_with_output().unwrap())
        .collect();

    let (app_first, app_last) = write_span("app", &outputs[0]);
    let (mcp_first, mcp_last) = write_span("mcp", &outputs[1]);
    assert!(
        app_first <= mcp_last && mcp_first <= app_last,
        "the writers did not overlap: app {app_first}..{app_last}, mcp {mcp_first}..{mcp_last}"
    );

    let store = Store::open(&db).await.unwrap();
    let recent = store.recent(usize::MAX).await.unwrap();
    // Every write of both is there: one shared row and each child's own rows.
    assert_eq!(recent.len() as u64, 1 + 2 * ROUNDS);
    let shared = recent
        .iter()
        .find(|r| r.connection == ConnectionRef::personal("shared"))
        .expect("the shared connection is missing");
    assert_eq!(shared.times_opened, 2 * ROUNDS, "a write was lost");
    for job in &jobs {
        for round in 0..ROUNDS {
            let own = ConnectionRef::in_folder(&job.name, format!("server-{round}"));
            assert!(
                recent.iter().any(|r| r.connection == own),
                "{} lost server-{round}",
                job.name
            );
        }
    }
}
