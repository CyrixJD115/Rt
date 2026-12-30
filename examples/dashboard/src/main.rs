//! Two cancellable streams share Rt's two background workers.
use std::{
    fs::{self, File},
    io::{BufRead, BufReader},
    process::ExitCode,
    time::Duration,
};

const INTERVAL: Duration = Duration::from_millis(500);

fn cpu_times() -> rt::Result<(u64, u64)> {
    let mut first = String::new();
    BufReader::new(File::open("/proc/stat")?).read_line(&mut first)?;
    parse_cpu(&first)
}

fn parse_cpu(line: &str) -> rt::Result<(u64, u64)> {
    // The first eight fields include guest time already. Treat I/O wait as idle.
    let Some(line) = line.strip_prefix("cpu ") else {
        return Err("Missing aggregate CPU times".into());
    };
    let mut fields = line.split_whitespace();
    let mut times = [0_u64; 8];
    for time in &mut times {
        *time = fields.next().ok_or("Missing CPU counter")?.parse()?;
    }
    Ok((times.iter().sum(), times[3] + times[4]))
}

fn memory(source: &str) -> rt::Result<(f64, f64)> {
    let gib = |name: &str| -> rt::Result<f64> {
        let kib = source
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|line| line.split_whitespace().next())
            .ok_or_else(|| format!("Missing {name} in /proc/meminfo"))?;
        Ok(kib.parse::<u64>()? as f64 / 1_048_576.0)
    };
    let total = gib("MemTotal:")?;
    let available = gib("MemAvailable:")?;
    if total == 0.0 || available > total {
        return Err("Invalid memory counters".into());
    }
    Ok((total - available, total))
}

fn main() -> ExitCode {
    rt::App::new("org.example.Dashboard", "System activity")
        .state("interval", INTERVAL.as_millis())
        .background("cpu", |task, (): ()| {
            let mut previous = cpu_times()?;
            while !task.wait_cancelled(INTERVAL) {
                let now = cpu_times()?;
                let total = now.0.saturating_sub(previous.0);
                let idle = now.1.saturating_sub(previous.1);
                if total > 0 {
                    task.progress(100.0 * total.saturating_sub(idle) as f64 / total as f64);
                }
                previous = now;
            }
            Ok(())
        })
        .background("memory", |task, (): ()| {
            loop {
                task.progress(memory(&fs::read_to_string("/proc/meminfo")?)?);
                if task.wait_cancelled(INTERVAL) {
                    return Ok(());
                }
            }
        })
        .run(rt::qml!())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excludes_guest_columns_and_counts_wait_as_idle() {
        assert_eq!(parse_cpu("cpu  5 0 2 10 3 0 0 0 4 1").unwrap(), (20, 13));
        assert!(parse_cpu("cpu 1 2").is_err());
    }

    #[test]
    fn counts_available_instead_of_only_free_memory() {
        let data = "MemTotal: 2097152 kB\nMemFree: 0 kB\nMemAvailable: 524288 kB";
        assert_eq!(memory(data).unwrap(), (1.5, 2.0));
        assert!(memory("MemTotal: 100 kB").is_err());
    }
}
