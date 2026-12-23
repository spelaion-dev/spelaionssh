//! When files changed, as both sides of a transfer can say it: whole seconds since 1970, which
//! is all SFTP version 3 and a server's `stat` give. A file system may keep less (FAT keeps
//! even seconds), so two times of one file can differ by [`TOLERANCE_SECS`] after a copy that
//! kept it.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How far apart two times of the same file may be, in seconds.
pub const TOLERANCE_SECS: u32 = 1;

/// A local time as the server can hold it: whole seconds, the fraction dropped. `None` when the
/// system gives none, or one outside what 32 bits hold.
pub(crate) fn of_local(time: Option<SystemTime>) -> Option<u32> {
    let since = time?.duration_since(UNIX_EPOCH).ok()?;
    usable(u32::try_from(since.as_secs()).ok())
}

/// A server's time, when it says one: a server that keeps none sends nothing or zero.
pub(crate) fn usable(seconds: Option<u32>) -> Option<u32> {
    seconds.filter(|seconds| *seconds != 0)
}

pub(crate) fn to_local(seconds: u32) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(u64::from(seconds))
}

pub(crate) fn same(one: u32, other: u32) -> bool {
    one.abs_diff(other) <= TOLERANCE_SECS
}

/// Whether `source` was changed after `destination`. A time that is not known is never newer:
/// nothing is replaced on a guess.
pub(crate) fn newer(source: Option<u32>, destination: Option<u32>) -> bool {
    match (usable(source), usable(destination)) {
        (Some(source), Some(destination)) => source > destination && !same(source, destination),
        (Some(_) | None, None) | (None, Some(_)) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_a_second_apart_are_one_file_s_and_newer_is_past_that() {
        assert!(same(100, 101) && same(101, 100) && !same(100, 102));
        assert!(newer(Some(102), Some(100)));
        assert!(!newer(Some(101), Some(100)));
        assert!(!newer(Some(100), Some(102)));
    }

    #[test]
    fn an_unknown_time_is_never_newer() {
        for (source, destination) in [(None, Some(5)), (Some(5), None), (Some(5), Some(0))] {
            assert!(
                !newer(source, destination),
                "{source:?} over {destination:?}"
            );
        }
    }

    #[test]
    fn a_local_time_drops_its_fraction_and_one_no_server_can_hold_is_unknown() {
        let time = UNIX_EPOCH + Duration::from_millis(10_900);
        assert_eq!(of_local(Some(time)), Some(10));
        assert_eq!(of_local(Some(UNIX_EPOCH - Duration::from_secs(5))), None);
        let far = UNIX_EPOCH + Duration::from_secs(u64::from(u32::MAX) + 1);
        assert_eq!(of_local(Some(far)), None);
        assert_eq!(of_local(None), None);
    }
}
