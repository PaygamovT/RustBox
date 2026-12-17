//! Command execution abstraction over the adb binary.

use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use tokio::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdbError {
    /// adb could not be started.
    Spawn(String),
    /// adb did not finish in time.
    Timeout,
    /// adb ran but reported failure.
    Failed(String),
}

impl fmt::Display for AdbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AdbError::Spawn(e) => write!(f, "cannot start adb: {e}"),
            AdbError::Timeout => write!(f, "adb timed out"),
            AdbError::Failed(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for AdbError {}

pub type Result<T> = std::result::Result<T, AdbError>;

/// Result of one adb invocation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Output {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    pub fn ok(stdout: impl Into<String>) -> Self {
        Self {
            code: 0,
            stdout: stdout.into(),
            stderr: String::new(),
        }
    }

    pub fn fail(stderr: impl Into<String>) -> Self {
        Self {
            code: 1,
            stdout: String::new(),
            stderr: stderr.into(),
        }
    }

    pub fn success(&self) -> bool {
        self.code == 0
    }

    /// Best human-readable message: stderr if present, else stdout.
    pub fn message(&self) -> String {
        let s = if self.stderr.trim().is_empty() {
            &self.stdout
        } else {
            &self.stderr
        };
        s.trim().to_string()
    }
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Runs adb with the given arguments (without the program name).
pub trait CommandRunner: Send + Sync {
    fn run<'a>(&'a self, args: &'a [&'a str]) -> BoxFuture<'a, Result<Output>>;

    /// Like [`run`](Self::run) but for slow commands (e.g. `install`).
    fn run_long<'a>(&'a self, args: &'a [&'a str]) -> BoxFuture<'a, Result<Output>> {
        self.run(args)
    }
}

/// Spawns the real adb binary.
pub struct RealRunner {
    adb: PathBuf,
    timeout: Duration,
    long_timeout: Duration,
}

impl RealRunner {
    pub fn new(adb: impl Into<PathBuf>) -> Self {
        Self {
            adb: adb.into(),
            timeout: Duration::from_secs(15),
            long_timeout: Duration::from_secs(300),
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    async fn exec(&self, args: &[&str], timeout: Duration) -> Result<Output> {
        let mut cmd = Command::new(&self.adb);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let out = tokio::time::timeout(timeout, cmd.output())
            .await
            .map_err(|_| AdbError::Timeout)?
            .map_err(|e| AdbError::Spawn(e.to_string()))?;
        Ok(Output {
            code: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

impl CommandRunner for RealRunner {
    fn run<'a>(&'a self, args: &'a [&'a str]) -> BoxFuture<'a, Result<Output>> {
        Box::pin(self.exec(args, self.timeout))
    }

    fn run_long<'a>(&'a self, args: &'a [&'a str]) -> BoxFuture<'a, Result<Output>> {
        Box::pin(self.exec(args, self.long_timeout))
    }
}

type Handler = Box<dyn FnMut(&[String]) -> Result<Output> + Send>;

/// Scripted runner for tests: a closure answers each call and calls are recorded.
pub struct FakeRunner {
    handler: Mutex<Handler>,
    calls: Mutex<Vec<Vec<String>>>,
}

impl FakeRunner {
    pub fn new(handler: impl FnMut(&[String]) -> Result<Output> + Send + 'static) -> Self {
        Self {
            handler: Mutex::new(Box::new(handler)),
            calls: Mutex::new(Vec::new()),
        }
    }

    /// All argument lists seen so far.
    pub fn calls(&self) -> Vec<Vec<String>> {
        self.calls.lock().unwrap().clone()
    }

    /// Number of calls whose arguments contain `needle` as a contiguous window.
    pub fn count(&self, needle: &[&str]) -> usize {
        self.calls()
            .iter()
            .filter(|c| {
                c.windows(needle.len())
                    .any(|w| w.iter().zip(needle).all(|(a, b)| a == b))
            })
            .count()
    }
}

impl CommandRunner for FakeRunner {
    fn run<'a>(&'a self, args: &'a [&'a str]) -> BoxFuture<'a, Result<Output>> {
        let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        self.calls.lock().unwrap().push(owned.clone());
        let res = (self.handler.lock().unwrap())(&owned);
        Box::pin(async move { res })
    }
}
