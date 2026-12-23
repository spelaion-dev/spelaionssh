//! The numbers of what a server answers (ADR-041): the first line of `/proc/stat`, two lines of
//! `/proc/meminfo` and the size of `/`. Pure, and nothing it is given is trusted: what comes out
//! is a number or nothing, never a text.

use russh_sftp::extensions::Statvfs;

use super::MemoryFigures;

/// How much of a file's answer is looked at, whatever the server sends.
pub(super) const MOST_BYTES: usize = 4096;

/// The CPU's time since the server started, in its own unit, as `/proc/stat` counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CpuTimes {
    total: u64,
    idle: u64,
}

/// The first line of `/proc/stat`: `cpu`, then how long it spent on each kind of work. At least
/// the first four are there (user, nice, system, idle); after them, waiting for the disk (which
/// is idle too), two kinds of interrupts and what the hypervisor took. A guest's time, after
/// those, is in the user's already.
pub(super) fn cpu_times(answer: &[u8]) -> Option<CpuTimes> {
    let looked_at = &answer[..answer.len().min(MOST_BYTES)];
    // Without its end the line may be cut in the middle of a number.
    let end = looked_at.iter().position(|byte| *byte == b'\n')?;
    let line = std::str::from_utf8(&looked_at[..end]).ok()?;
    let mut words = line.split_ascii_whitespace();
    if words.next() != Some("cpu") {
        return None;
    }
    let times: Vec<u64> = words
        .take(8)
        .map(number)
        .collect::<Option<Vec<u64>>>()
        .filter(|times| times.len() >= 4)?;
    let total = times
        .iter()
        .try_fold(0u64, |sum, time| sum.checked_add(*time))?;
    // A part of the sum above, which did not overflow.
    let idle = times[3] + times.get(4).copied().unwrap_or(0);
    Some(CpuTimes { total, idle })
}

/// The share of the CPU in use between two readings, in percent. `None` when no time passed for
/// it, or its counters went back.
pub(super) fn cpu_percent(before: CpuTimes, now: CpuTimes) -> Option<u8> {
    let passed = now.total.checked_sub(before.total)?;
    // The time waiting for the disk may go back a little on its own.
    let idle = now.idle.saturating_sub(before.idle).min(passed);
    rounded(passed - idle, passed)
}

/// `MemTotal` and `MemAvailable` of `/proc/meminfo`: what is in use is what a program could not
/// have, so the memory that only keeps files at hand counts as free.
pub(super) fn memory(answer: &[u8]) -> Option<MemoryFigures> {
    let looked_at = &answer[..answer.len().min(MOST_BYTES)];
    let mut lines: Vec<&[u8]> = looked_at.split(|byte| *byte == b'\n').collect();
    // What follows the last line's end: nothing, or a line that may be cut.
    lines.pop();
    let bytes_of = |name: &str| {
        let line = lines
            .iter()
            .find_map(|line| std::str::from_utf8(line).ok()?.strip_prefix(name))?;
        let mut words = line.split_ascii_whitespace();
        let kilobytes = number(words.next()?)?;
        (words.next() == Some("kB") && words.next().is_none())
            .then_some(kilobytes)?
            .checked_mul(1024)
    };
    let total = bytes_of("MemTotal:").filter(|total| *total > 0)?;
    let used = total.checked_sub(bytes_of("MemAvailable:")?)?;
    Some(MemoryFigures { used, total })
}

/// The share of a file system in use, in percent, as `df` counts it: of what an ordinary
/// account can use, rounded up.
pub(super) fn disk_percent(size: &Statvfs) -> Option<u8> {
    let used = size.blocks.checked_sub(size.blocks_free)?;
    if size.blocks == 0 || size.blocks_avail > size.blocks_free {
        return None;
    }
    let usable = u128::from(used) + u128::from(size.blocks_avail);
    if usable == 0 {
        return None;
    }
    u8::try_from((u128::from(used) * 100).div_ceil(usable)).ok()
}

/// A plain decimal number: no sign, nothing but digits.
fn number(word: &str) -> Option<u64> {
    word.bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| word.parse().ok())
        .flatten()
}

/// `part` of `whole` in percent, rounded to the nearest; `None` of nothing.
fn rounded(part: u64, whole: u64) -> Option<u8> {
    if whole == 0 {
        return None;
    }
    let (part, whole) = (u128::from(part), u128::from(whole));
    u8::try_from((part * 200 + whole) / (whole * 2)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &[u8] = b"cpu  100 5 45 800 50 0 0 0 0 0\ncpu0 1 1 1 1 1 1 1 1 0 0\nintr 9\n";
    const MEMINFO: &[u8] = b"MemTotal:       16000000 kB\nMemFree:         1000000 kB\nMemAvailable:   12000000 kB\nBuffers: 1 kB\n";

    fn statvfs(blocks: u64, blocks_free: u64, blocks_avail: u64) -> Statvfs {
        Statvfs {
            block_size: 4096,
            fragment_size: 4096,
            blocks,
            blocks_free,
            blocks_avail,
            inodes: 0,
            inodes_free: 0,
            inodes_avail: 0,
            fs_id: 0,
            flags: 0,
            name_max: 255,
        }
    }

    #[test]
    fn the_cpu_in_use_is_what_was_not_idle_between_two_readings() {
        let before = cpu_times(STAT).expect("a reading");
        // 100 more, of which 60 idle and 15 waiting for the disk, which is idle too.
        let now = cpu_times(b"cpu  115 5 55 860 65 0 0 0 0 0\n").expect("a reading");
        assert_eq!(cpu_percent(before, now), Some(25));
    }

    /// An old kernel counts only the first four; a guest's time is in the user's already.
    #[test]
    fn four_columns_are_enough_and_guests_are_not_counted_twice() {
        let before = cpu_times(b"cpu 0 0 0 0\n").expect("a reading");
        let now = cpu_times(b"cpu 50 0 0 50\n").expect("a reading");
        assert_eq!(cpu_percent(before, now), Some(50));
        let before = cpu_times(b"cpu 0 0 0 0 0 0 0 0 0 0\n").expect("a reading");
        let now = cpu_times(b"cpu 50 0 0 50 0 0 0 0 50 0\n").expect("a reading");
        assert_eq!(cpu_percent(before, now), Some(50));
    }

    /// No time passed, or the counters went back (a machine restored): no figure, no panic.
    #[test]
    fn counters_that_do_not_move_forward_give_no_cpu() {
        let one = cpu_times(STAT).expect("a reading");
        assert_eq!(cpu_percent(one, one), None);
        let later = cpu_times(b"cpu 900 5 45 800 50 0 0 0\n").expect("a reading");
        assert_eq!(cpu_percent(later, one), None);
        // Only the idle time went back, as `iowait` may: all of it was in use.
        let idle_back = cpu_times(b"cpu 200 5 45 790 50 0 0 0\n").expect("a reading");
        assert_eq!(cpu_percent(one, idle_back), Some(100));
    }

    #[test]
    fn what_is_not_the_cpu_line_gives_nothing() {
        let endless = vec![b'1'; 100_000];
        for answer in [
            &b""[..],
            b"\n",
            b"cpu\n",
            b"cpu 1 2 3\n",
            b"cpu0 1 2 3 4 5\n",
            b"cpu 1 2 x 4 5\n",
            b"cpu 1 2 -3 4 5\n",
            b"cpu 1 2 3 4 5",
            b"cpu 18446744073709551615 1 1 1\n",
            b"cpu 99999999999999999999999 1 1 1\n",
            b"\x1b]0;owned\x07cpu 1 2 3 4\n",
            b"cpu 1 2 3 \x1b[31m4\n",
            b"\xff\xfe\n",
            &endless,
        ] {
            assert_eq!(
                cpu_times(answer),
                None,
                "{:?}",
                &answer[..answer.len().min(40)]
            );
        }
    }

    #[test]
    fn the_memory_in_use_is_what_is_not_available() {
        assert_eq!(
            memory(MEMINFO),
            Some(MemoryFigures {
                used: 4_000_000 * 1024,
                total: 16_000_000 * 1024
            })
        );
    }

    #[test]
    fn what_is_not_the_memory_gives_nothing() {
        // Past the first 4 KB nothing is looked at.
        let mut late = vec![b'x'; MOST_BYTES];
        late.push(b'\n');
        late.extend_from_slice(MEMINFO);
        // Cut in the middle of a number.
        let mut cut = vec![b'x'; MOST_BYTES - 40];
        cut.push(b'\n');
        cut.extend_from_slice(MEMINFO);
        for answer in [
            &b""[..],
            b"MemTotal: 16000000 kB\n",
            b"MemAvailable: 16000000 kB\n",
            b"MemTotal: 0 kB\nMemAvailable: 0 kB\n",
            b"MemTotal: 10 kB\nMemAvailable: 20 kB\n",
            b"MemTotal: 10 MB\nMemAvailable: 5 MB\n",
            b"MemTotal: 10\nMemAvailable: 5\n",
            b"MemTotal: 10 kB extra\nMemAvailable: 5 kB\n",
            b"MemTotal: \x1b[2J10 kB\nMemAvailable: 5 kB\n",
            b"MemTotal: 18446744073709551615 kB\nMemAvailable: 5 kB\n",
            &late,
            &cut,
        ] {
            assert_eq!(
                memory(answer),
                None,
                "{:?}",
                String::from_utf8_lossy(answer)
            );
        }
    }

    #[test]
    fn the_disk_in_use_is_as_df_says_it() {
        // 1000 blocks, 400 free, 350 of them for an ordinary account: 600 / 950 = 63.2 %.
        assert_eq!(disk_percent(&statvfs(1000, 400, 350)), Some(64));
        assert_eq!(disk_percent(&statvfs(1000, 1000, 1000)), Some(0));
        assert_eq!(disk_percent(&statvfs(1000, 50, 0)), Some(100));
        assert_eq!(
            disk_percent(&statvfs(u64::MAX, 0, 0)),
            Some(100),
            "a size no disk has, and no overflow"
        );
    }

    #[test]
    fn a_disk_that_makes_no_sense_gives_nothing() {
        assert_eq!(disk_percent(&statvfs(0, 0, 0)), None);
        assert_eq!(disk_percent(&statvfs(10, 20, 5)), None);
        assert_eq!(disk_percent(&statvfs(10, 5, 8)), None);
    }
}
