//! Restricted child process entrypoint and synchronous bridge for Boa.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::sync::Arc;

type WorkerIo = Arc<std::sync::Mutex<(BufReader<std::io::Stdin>, std::io::Stdout)>>;

#[derive(Clone)]
pub struct ScriptBridge {
    worker_io: Option<WorkerIo>,
}

impl ScriptBridge {
    #[cfg(test)]
    pub fn noop() -> Self {
        Self { worker_io: None }
    }

    pub fn call(&self, tool: &str, args: Value) -> Result<String, String> {
        let io = self.worker_io.as_ref().ok_or("bridge unavailable")?;
        let mut io = io.lock().map_err(|_| "worker bridge unavailable")?;
        serde_json::to_writer(&mut io.1, &json!({"tool":tool,"args":args}))
            .map_err(|e| e.to_string())?;
        io.1.write_all(b"\n").map_err(|e| e.to_string())?;
        io.1.flush().map_err(|e| e.to_string())?;
        let mut line = String::new();
        io.0.read_line(&mut line).map_err(|e| e.to_string())?;
        serde_json::from_str::<Result<String, String>>(&line).map_err(|e| e.to_string())?
    }
}

pub fn run_worker() -> Result<(), String> {
    // SAFETY: this runs before Boa is initialized in the isolated child process.
    unsafe {
        let mem = libc::rlimit {
            rlim_cur: 256 * 1024 * 1024,
            rlim_max: 256 * 1024 * 1024,
        };
        if libc::setrlimit(libc::RLIMIT_AS, &mem) != 0 {
            return Err("cannot set JS memory limit".into());
        }
        let secs = std::env::var("DOGHOT_WORKER_CPU_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(60);
        let cpu = libc::rlimit {
            rlim_cur: secs,
            rlim_max: secs.saturating_add(1),
        };
        if libc::setrlimit(libc::RLIMIT_CPU, &cpu) != 0 {
            return Err("cannot set JS CPU limit".into());
        }
    }
    let mut input = String::new();
    BufReader::new(std::io::stdin())
        .read_line(&mut input)
        .map_err(|e| e.to_string())?;
    let req: Value = serde_json::from_str(&input).map_err(|e| e.to_string())?;
    let bridge = ScriptBridge {
        worker_io: Some(Arc::new(std::sync::Mutex::new((
            BufReader::new(std::io::stdin()),
            std::io::stdout(),
        )))),
    };
    let result = super::js::eval_sync(bridge, req["code"].as_str().unwrap_or(""));
    serde_json::to_writer(std::io::stdout(), &result).map_err(|e| e.to_string())?;
    println!();
    Ok(())
}
