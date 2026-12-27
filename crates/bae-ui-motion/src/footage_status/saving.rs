//! Files that cannot be read while another program saves them.
//!
//! What is wrong with a file is remembered for as long as it is the same one, by its length and
//! time. A program that has just saved it holds on to it for a moment more, or puts the end of it
//! there last: read then it could not be, and as neither changed any more it never was again
//! (#2643, layers of a Photoshop file that were missing after a save).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use super::Stamp;

/// How long after its last change a file may still be being saved.
const SAVING: Duration = Duration::from_secs(120);
/// A file is tried again so often, after 1, 2, 4 … seconds, 15 at most.
const TRIES: u32 = 12;
const LONGEST: Duration = Duration::from_secs(15);

/// Whether a file of `stamp` was saved so short a while before `now` that it may not be whole.
pub(crate) fn just_saved(stamp: Stamp, now: SystemTime) -> bool {
    let Some(saved) = stamp.1 else {
        return false;
    };
    // (The clock of a server is not quite this one.)
    match now.duration_since(saved) {
        Ok(since) => since < SAVING,
        Err(ahead) => ahead.duration() < SAVING,
    }
}

struct Try {
    stamp: Stamp,
    count: u32,
    next: Instant,
}

/// The files that could not be read and are tried again.
#[derive(Default)]
pub(super) struct Tries(HashMap<PathBuf, Try>);

impl Tries {
    /// Which of `files`, none of which can be read, are to be read anew now, and when to look
    /// again. `held`: another program has it.
    pub(super) fn due<'a>(
        &mut self,
        files: impl IntoIterator<Item = (&'a Path, Stamp, bool)>,
        now: Instant,
        clock: SystemTime,
    ) -> (Vec<PathBuf>, Option<Instant>) {
        let mut before = std::mem::take(&mut self.0);
        let mut due = Vec::new();
        for (path, stamp, held) in files {
            if !held && !just_saved(stamp, clock) {
                continue;
            }
            let known = before.remove(path).filter(|t| t.stamp == stamp);
            let mut again = known.unwrap_or(Try {
                stamp,
                count: 0,
                next: now + Duration::from_secs(1),
            });
            if again.count < TRIES && now >= again.next {
                again.count += 1;
                again.next = now + LONGEST.min(Duration::from_secs(1 << again.count.min(4)));
                due.push(path.to_owned());
            }
            self.0.insert(path.to_owned(), again);
        }
        let waiting = self.0.values().filter(|t| t.count < TRIES);
        let next = waiting.map(|t| t.next).min();
        (due, next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_was_just_saved_is_tried_again_and_an_old_one_is_not() {
        let (start, clock) = (Instant::now(), SystemTime::now());
        let ago = |seconds| Some(clock - Duration::from_secs(seconds));
        let (new, old) = (Path::new("new.psd"), Path::new("old.psd"));
        let held = Path::new("held.psd");
        let mut tries = Tries::default();
        let mut times = Vec::new();
        for second in 0..400 {
            let now = start + Duration::from_secs(second);
            let clock = clock + Duration::from_secs(second);
            let files = [
                (new, (70, ago(3)), false),
                (old, (70, ago(5000)), false),
                (held, (70, ago(5000)), true),
            ];
            let (due, next) = tries.due(files, now, clock);
            assert!(!due.contains(&old.to_owned()));
            if due.contains(&new.to_owned()) {
                times.push(second);
            }
            assert!(second >= 135 || next.is_some_and(|n| n > now));
        }
        // Until it is no longer new.
        assert_eq!(times, [1, 3, 7, 15, 30, 45, 60, 75, 90, 105]);
        assert_eq!(tries.0[held].count, TRIES);

        // Saved once more: from the beginning.
        let now = start + Duration::from_secs(500);
        let again = |tries: &mut Tries, now| {
            let file = (held, (71, ago(5000)), true);
            tries.due([file], now, clock).0
        };
        assert!(again(&mut tries, now).is_empty());
        assert_eq!(again(&mut tries, now + Duration::from_secs(1)), [held]);
    }
}
