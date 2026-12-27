//! The device's one producer owns the live mix and decoders across seeks.
use super::{BLOCK_FRAMES, Block, Monitor};
use crate::audio::{sample_to_time, time_to_sample};
use crate::mix::AudioMix;
use crate::mix::opening::{AHEAD, Opener};
use bae_model::{Time, TimeRange};
use rtrb::Producer;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

pub(super) enum Command {
    Prepare(AudioMix),
    Seek {
        epoch: u64,
        at: Time,
        range: TimeRange,
    },
    Stop,
}

/// What is heard within this long after a start has to be there for it.
const AT_FIRST: f64 = 0.1;

/// So many blocks are there before the sound begins: the first ones take the longest.
const AT_START: usize = 4;

struct Cursor {
    epoch: u64,
    /// Rendered so far.
    blocks: usize,
    /// When to look again for what is heard next.
    look: i64,
    next: i64,
    first: i64,
    end: i64,
}

pub(super) fn run(
    messages: &Receiver<Command>,
    mut ring: Producer<Block>,
    monitor: &Monitor,
    rate: u32,
) {
    let mut mix = AudioMix::default();
    let mut cursor: Option<Cursor> = None;
    let mut opener = Opener::default();
    bae_platform::sound::raise_priority();
    loop {
        let message = if cursor.is_none() {
            match messages.recv() {
                Ok(msg) => Some(msg),
                Err(_) => return,
            }
        } else if ring.slots() == 0 {
            match messages.recv_timeout(Duration::from_millis(3)) {
                Ok(msg) => Some(msg),
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => continue,
            }
        } else {
            match messages.try_recv() {
                Ok(msg) => Some(msg),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
            }
        };
        if let Some(msg) = message {
            match msg {
                Command::Prepare(new_mix) => {
                    mix = new_mix;
                    mix.prepare(rate);
                    cursor = None;
                }
                Command::Seek { epoch, at, range } => {
                    let first = time_to_sample(range.start, rate);
                    let end = time_to_sample(range.end, rate).max(first);
                    let next = time_to_sample(at, rate).clamp(first, end);
                    let at = sample_to_time(next, rate);
                    let until = at + Time::from_seconds(AT_FIRST);
                    mix.try_again();
                    mix.open_now(at, until.min(sample_to_time(end, rate)));
                    cursor = Some(Cursor {
                        epoch,
                        blocks: 0,
                        look: next,
                        first,
                        end,
                        next,
                    });
                }
                Command::Stop => cursor = None,
            }
            continue;
        }
        let Some(play) = &mut cursor else { continue };
        let mut chunk = ring.write_chunk(1).expect("one producer and a free slot");
        let (a, b) = chunk.as_mut_slices();
        let block = a.first_mut().or_else(|| b.first_mut()).unwrap();
        block.epoch = play.epoch;
        let repeats = monitor.repeat.load(Ordering::Relaxed);
        if play.next >= play.end && repeats {
            play.next = play.first;
            play.look = play.first;
        }
        if play.next >= play.look {
            play.look = play.next + i64::from(rate) / 4;
            let ahead = (AHEAD * f64::from(rate)) as i64;
            let mut ask = |from: i64, to: i64| {
                let [from, to] = [from, to.min(play.end)].map(|at| sample_to_time(at, rate));
                opener.ask(&mut mix, from, to);
            };
            ask(play.next, play.next + ahead);
            // (And from the start again.)
            if repeats && play.next + ahead > play.end {
                ask(play.first, play.first + play.next + ahead - play.end);
            }
        }
        let count = (play.end - play.next).min(BLOCK_FRAMES as i64) as usize;
        block.len = count;
        if let Err(error) = mix.render(play.next, rate, &mut block.samples[..count]) {
            tracing::warn!(%error, "Audio preview decode failed");
            block.len = 0;
        }
        play.next += block.len as i64;
        // A zero-length block marks the precise end for the consumer.
        let ended = block.len == 0;
        play.blocks += 1;
        let ready = (ended || play.blocks >= AT_START).then_some(play.epoch);
        if ended {
            cursor = None;
        }
        chunk.commit_all();
        if let Some(epoch) = ready {
            monitor.ready_epoch.store(epoch, Ordering::Release);
        }
    }
}
