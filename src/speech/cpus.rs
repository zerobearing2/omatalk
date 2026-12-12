//! How many intra-op threads ORT gets: one per physical core the process may run on.

use std::collections::HashSet;
use std::fs;
use std::num::NonZero;
use std::path::Path;
use std::thread;

/// One thread per physical core the process may run on, capped by
/// `available_parallelism` (which also counts cgroup quotas). Falls back to
/// that cap when the topology cannot be read.
///
/// Any explicit count also stops ORT pinning each worker to an SMT pair. Pinned
/// workers ran the first short inference in 142 or 214 ms (bimodal, 8 cores,
/// 16 threads); unpinned, 8 threads ran every one in 137 to 140 ms.
pub fn intra_threads() -> usize {
    let cap = thread::available_parallelism().map_or(1, NonZero::get);
    allowed_cpus()
        .and_then(|cpus| physical_cores(Path::new("/"), &cpus))
        .map_or(cap, |cores| cores.min(cap))
}

/// Distinct physical cores among `cpus`, from `root`'s sysfs. `None` when any
/// cpu's sibling list cannot be read, or `cpus` is empty.
fn physical_cores(root: &Path, cpus: &[usize]) -> Option<usize> {
    let cores: HashSet<String> = cpus
        .iter()
        .map(|cpu| {
            let siblings = format!("sys/devices/system/cpu/cpu{cpu}/topology/core_cpus_list");
            fs::read_to_string(root.join(siblings))
                .ok()
                .map(|list| list.trim().to_owned())
        })
        .collect::<Option<_>>()?;
    (!cores.is_empty()).then_some(cores.len())
}

/// The cpus this process may run on. `None` when the kernel refuses to say.
fn allowed_cpus() -> Option<Vec<usize>> {
    // SAFETY: an all-zero cpu_set_t is the empty set, and the kernel writes at
    // most size_of::<cpu_set_t>() bytes into it.
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    if unsafe { libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &mut set) } != 0
    {
        return None;
    }
    // SAFETY: every index is below CPU_SETSIZE, the set's capacity.
    Some(
        (0..libc::CPU_SETSIZE as usize)
            .filter(|&cpu| unsafe { libc::CPU_ISSET(cpu, &set) })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn sysfs(label: &str, lists: &[&str]) -> TempDir {
        let root = TempDir::new(label);
        for (cpu, list) in lists.iter().enumerate() {
            let topology = root
                .path()
                .join(format!("sys/devices/system/cpu/cpu{cpu}/topology"));
            fs::create_dir_all(&topology).unwrap();
            fs::write(topology.join("core_cpus_list"), format!("{list}\n")).unwrap();
        }
        root
    }

    #[test]
    fn physical_cores_counts_smt_siblings_once() {
        let root = sysfs("cores-smt", &["0,2", "1,3", "0,2", "1,3"]);
        assert_eq!(physical_cores(root.path(), &[0, 1, 2, 3]), Some(2));
        assert_eq!(physical_cores(root.path(), &[0, 2]), Some(1));
    }

    #[test]
    fn physical_cores_without_smt_is_one_per_cpu() {
        let root = sysfs("cores-nosmt", &["0", "1"]);
        assert_eq!(physical_cores(root.path(), &[0, 1]), Some(2));
    }

    #[test]
    fn physical_cores_is_none_when_the_topology_is_unreadable_or_empty() {
        let none = TempDir::new("cores-none");
        assert_eq!(physical_cores(none.path(), &[0, 1]), None);
        let partial = sysfs("cores-partial", &["0"]);
        assert_eq!(physical_cores(partial.path(), &[0, 1]), None);
        assert_eq!(physical_cores(partial.path(), &[]), None);
    }

    #[test]
    fn allowed_cpus_follows_the_thread_affinity() {
        let all = allowed_cpus().expect("sched_getaffinity");
        let first = *all.first().expect("at least one cpu");
        // SAFETY: the set is zeroed, then given one valid cpu. Affinity applies
        // to this test thread only, and is restored before the assert.
        let (pinned, restored) = unsafe {
            let size = std::mem::size_of::<libc::cpu_set_t>();
            let mut one: libc::cpu_set_t = std::mem::zeroed();
            libc::CPU_SET(first, &mut one);
            let mut before: libc::cpu_set_t = std::mem::zeroed();
            libc::sched_getaffinity(0, size, &mut before);
            assert_eq!(libc::sched_setaffinity(0, size, &one), 0);
            let pinned = allowed_cpus();
            (pinned, libc::sched_setaffinity(0, size, &before))
        };
        assert_eq!(restored, 0);
        assert_eq!(pinned, Some(vec![first]));
    }
}
