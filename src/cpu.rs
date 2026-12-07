use std::{fs::read_to_string, num::ParseIntError};

use crate::cli::CoreSel;

/// sysfs directories of the hybrid PMUs: P-cores (`cpu_core`) and E-cores (`cpu_atom`).
/// Each holds a `cpus` list and the perf `type` id for that core type.
const PMU_DIRS: [&str; 2] = ["/sys/devices/cpu_core", "/sys/devices/cpu_atom"];

/// Parses a kernel CPU list such as `0-3,6` into `[0, 1, 2, 3, 6]`.
pub fn parse_cpu_list(s: &str) -> Result<Vec<usize>, ParseIntError> {
    if s.trim().is_empty() {
        return Ok(vec![]);
    }

    s.trim()
        .split(',')
        .map(|e| {
            if let Some((a, b)) = e.split_once('-') {
                Ok((a.parse::<usize>()?..=b.parse()?).collect::<Vec<_>>())
            } else {
                Ok(vec![e.parse()?])
            }
        })
        .collect::<Result<Vec<Vec<usize>>, ParseIntError>>()
        .map(|v| v.into_iter().flatten().collect())
}

/// Maps a core selection to a CPU number; `P`/`E` pick the last CPU of that type.
pub fn resolve(sel: &CoreSel) -> Result<usize, String> {
    let last_cpu = |dir: &str| -> Result<usize, String> {
        let path = format!("{dir}/cpus");
        read_cpu_list(&path)?
            .last()
            .copied()
            .ok_or_else(|| format!("{path} lists no CPUs"))
    };
    match sel {
        CoreSel::P => last_cpu(PMU_DIRS[0]),
        CoreSel::E => last_cpu(PMU_DIRS[1]),
        CoreSel::Id(i) => Ok(*i as usize),
    }
}

/// Restricts the calling thread to run only on `cpu`.
pub fn pin(cpu: usize) -> Result<(), String> {
    if cpu >= libc::CPU_SETSIZE as usize {
        return Err("cpu index is greater than CPU_SETSIZE".to_string());
    }

    // SAFETY: `cpu_set_t` is a plain bitmask; all zeros is a valid empty set.
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    // SAFETY: `cpu < CPU_SETSIZE` was checked above, so the bit index is in bounds.
    unsafe { libc::CPU_SET(cpu, &mut set) };

    // SAFETY: the kernel only reads `set` during the call, and the size passed matches its type.
    let rc = unsafe { libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set) };

    if rc != 0 {
        return Err(format!(
            "Error setting affinity: {}",
            std::io::Error::last_os_error()
        ));
    }

    Ok(())
}

/// Returns the perf PMU type id (`cpu_core` or `cpu_atom`) for the core type `cpu` belongs to.
pub fn pmu_type(cpu: usize) -> Result<u32, String> {
    let (dir, _) = pmu_of(cpu)?;
    let path = format!("{dir}/type");
    read_to_string(&path)
        .map_err(|e| format!("reading {path}: {e}"))?
        .trim()
        .parse::<u32>()
        .map_err(|e| format!("parsing {path}: {e}"))
}

/// All CPUs of the same core type (P or E) as `cpu`, including `cpu` itself.
pub fn same_type_cpus(cpu: usize) -> Result<Vec<usize>, String> {
    pmu_of(cpu).map(|(_, cpus)| cpus)
}

/// Finds the PMU directory whose CPU list contains `cpu`, with that list.
fn pmu_of(cpu: usize) -> Result<(&'static str, Vec<usize>), String> {
    for dir in PMU_DIRS {
        let cpus = read_cpu_list(&format!("{dir}/cpus"))?;
        if cpus.contains(&cpu) {
            return Ok((dir, cpus));
        }
    }
    Err(format!(
        "cpu {cpu} is in neither {} nor {}",
        PMU_DIRS[0], PMU_DIRS[1]
    ))
}

/// Reads and parses a sysfs CPU list file such as `/sys/devices/cpu_core/cpus`.
fn read_cpu_list(path: &str) -> Result<Vec<usize>, String> {
    let s = read_to_string(path).map_err(|e| format!("reading {path}: {e}"))?;
    parse_cpu_list(&s).map_err(|e| format!("parsing {path}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_cpu_list() {
        let s = "\n 0-5,7,10-15\t\n";
        let out = parse_cpu_list(s);
        assert_eq!(
            out.unwrap(),
            vec![0, 1, 2, 3, 4, 5, 7, 10, 11, 12, 13, 14, 15]
        )
    }

    #[test]
    fn test_parse_cpu_list_empty_input() {
        let s = "\n\t\n";
        let out = parse_cpu_list(s);
        assert_eq!(out.unwrap(), vec![])
    }

    #[test]
    fn test_resolve_valid_input() {
        // P, E assetions are not possible as it depends on machine
        assert_eq!(resolve(&CoreSel::Id(5)).unwrap(), 5);
        assert_eq!(resolve(&CoreSel::Id(500)).unwrap(), 500);
    }

    #[test]
    fn read_cpu_list_reports_path_on_error() {
        let err = read_cpu_list("/nonexistent/cpus").unwrap_err();
        assert!(err.contains("/nonexistent/cpus"), "{err}");
    }

    // The tests below read sysfs, so they need a hybrid CPU with both PMU directories.

    #[test]
    fn same_type_cpus_returns_the_list_holding_cpu() {
        for dir in PMU_DIRS {
            let cpus = read_cpu_list(&format!("{dir}/cpus")).unwrap();
            for &c in &cpus {
                assert_eq!(same_type_cpus(c).unwrap(), cpus, "cpu {c} in {dir}");
            }
        }
    }

    #[test]
    fn same_type_cpus_rejects_unknown_cpu() {
        let err = same_type_cpus(usize::MAX).unwrap_err();
        assert!(err.contains("neither"), "{err}");
    }

    #[test]
    fn pmu_type_differs_between_core_types() {
        let first = |dir: &str| read_cpu_list(&format!("{dir}/cpus")).unwrap()[0];
        let p = pmu_type(first(PMU_DIRS[0])).unwrap();
        let e = pmu_type(first(PMU_DIRS[1])).unwrap();
        assert_ne!(p, e);
    }
}
