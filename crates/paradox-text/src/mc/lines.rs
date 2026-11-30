//! Lines [`McText::prepare_wire`](super::McText::prepare_wire) is asked for again.
//!
//! The host keeps the strings it prepared, so what reaches this side is mostly new: a line of
//! the debug screen with a number that just changed, a name that just joined the tab list. Such
//! a line must cost nothing here beyond its preparation. But the same line does come back: a
//! name tag over every one of forty mobs in the frame they come into view, a string the host's
//! own cache had no room for yet, or let go of. The second time a line is asked for its output
//! is kept, and from the third time on the answer is a copy of those bytes.
//!
//! A line is found by a few words of its input (length, header, first, middle and last records),
//! and then compared byte for byte: two inputs get the same answer only when they are the same
//! input. Keeping track of a line seen once is a copy of its input, a few hundred bytes; nothing
//! is hashed in full and no output is copied until a line has proved that it repeats.
//!
//! Everything kept is valid for one atlas epoch and one set of fonts; see [`LineCache::find`]
//! and [`LineCache::clear`].

/// Lines kept track of, a power of two.
const SLOTS: usize = 128;
/// A longer input is not kept track of (some 250 glyphs).
const MAX_INPUT: usize = 2048;
/// A longer output is not kept (some 300 quads). With [`SLOTS`] and [`MAX_INPUT`] this bounds
/// what the cache can hold, whatever the host sends.
const MAX_OUTPUT: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    /// No line here.
    #[default]
    Empty,
    /// Asked for once: only the input is kept.
    Seen,
    /// Asked for twice: the output is kept.
    Ready,
    /// Asked for twice, and the game draws it itself.
    Vanilla,
}

#[derive(Debug, Default)]
struct Line {
    input: Vec<u8>,
    output: Vec<u8>,
    state: State,
}

/// What [`LineCache::find`] knows about a line. The number is the line's place, to hand back
/// to [`LineCache::note`], [`LineCache::keep`] or [`LineCache::keep_vanilla`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Found {
    /// Too long to keep track of.
    Untracked,
    /// Not the line in its place: asked for the first time, as far as the cache knows.
    New(usize),
    /// Asked for once before; nothing is kept for it yet.
    Seen(usize),
    /// Its output is kept: [`LineCache::output`].
    Ready(usize),
    /// Kept as a line the game draws itself.
    Vanilla,
}

/// The lines asked for lately, and the output of those asked for more than once.
#[derive(Debug, Default)]
pub(super) struct LineCache {
    /// Empty until the first line arrives, then [`SLOTS`] long.
    lines: Vec<Line>,
    /// The atlas epoch the kept outputs belong to.
    epoch: u64,
    hits: u64,
}

/// The eight bytes of `bytes` at `at` as one word.
#[inline]
fn word(bytes: &[u8], at: usize) -> u64 {
    let mut w = [0u8; 8];
    w.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(w)
}

/// The place of `input`, from its length and six of its words: both halves of the header, the
/// first record, the middle one and the last two (the last style, with its colour). `input` is
/// at least 16 bytes, in whole words.
fn slot(input: &[u8]) -> usize {
    let n = input.len();
    let mut h = n as u64;
    for at in [0, 8, 16usize.min(n - 8), (n / 2) & !7, n - 16, n - 8] {
        h = (h ^ word(input, at)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= h >> 29;
    }
    (h >> 40) as usize & (SLOTS - 1)
}

impl LineCache {
    /// Looks `input` up. `epoch` is the atlas epoch now: what was kept under another one is
    /// dropped first, since its quads point into pages that were cleared.
    pub(super) fn find(&mut self, input: &[u8], epoch: u64) -> Found {
        if epoch != self.epoch {
            self.clear();
            self.epoch = epoch;
        }
        if input.len() > MAX_INPUT || input.len() < 16 || input.len() % 8 != 0 {
            return Found::Untracked;
        }
        if self.lines.is_empty() {
            self.lines.resize_with(SLOTS, Line::default);
        }
        let at = slot(input);
        let line = &self.lines[at];
        if line.state == State::Empty || line.input.as_slice() != input {
            return Found::New(at);
        }
        match line.state {
            State::Ready => {
                self.hits += 1;
                Found::Ready(at)
            }
            State::Vanilla => {
                self.hits += 1;
                Found::Vanilla
            }
            State::Empty | State::Seen => Found::Seen(at),
        }
    }

    /// A line asked for the first time takes place `at`: only its input is copied.
    pub(super) fn note(&mut self, at: usize, input: &[u8]) {
        let line = &mut self.lines[at];
        line.input.clear();
        line.input.extend_from_slice(input);
        line.output.clear();
        line.state = State::Seen;
    }

    /// Keeps the output of the line in place `at`, which was asked for before. An output too
    /// long to keep leaves the line as it is: prepared every time.
    pub(super) fn keep(&mut self, at: usize, output: &[u8]) {
        if output.len() > MAX_OUTPUT {
            return;
        }
        let line = &mut self.lines[at];
        line.output.clear();
        line.output.extend_from_slice(output);
        line.state = State::Ready;
    }

    /// Keeps the line in place `at`, which was asked for before, as one the game draws itself.
    pub(super) fn keep_vanilla(&mut self, at: usize) {
        let line = &mut self.lines[at];
        line.output.clear();
        line.state = State::Vanilla;
    }

    /// The kept output of the line [`find`](Self::find) answered [`Found::Ready`] for.
    pub(super) fn output(&self, at: usize) -> &[u8] {
        &self.lines[at].output
    }

    /// Lines answered from what was kept, since the cache was made.
    pub(super) fn hits(&self) -> u64 {
        self.hits
    }

    /// Forgets every line: the fonts changed, or the atlas was cleared. The buffers stay.
    pub(super) fn clear(&mut self) {
        for line in &mut self.lines {
            line.state = State::Empty;
            line.input.clear();
            line.output.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An input of `words` words whose words all hold `fill`, except the one at `mark`.
    fn input(words: usize, fill: u64, mark: usize, value: u64) -> Vec<u8> {
        let mut v = Vec::with_capacity(words * 8);
        for i in 0..words {
            v.extend_from_slice(&(if i == mark { value } else { fill }).to_le_bytes());
        }
        v
    }

    #[test]
    fn a_line_is_kept_the_second_time_and_answered_from_the_third() {
        let mut cache = LineCache::default();
        let line = input(12, 7, 3, 99);
        let Found::New(at) = cache.find(&line, 1) else {
            panic!("a line never seen is new");
        };
        cache.note(at, &line);
        assert_eq!(cache.find(&line, 1), Found::Seen(at));
        cache.keep(at, b"quads");
        assert_eq!(cache.find(&line, 1), Found::Ready(at));
        assert_eq!(cache.output(at), b"quads");
        assert_eq!(cache.find(&line, 1), Found::Ready(at));
        assert_eq!(cache.hits(), 2);
    }

    #[test]
    fn a_line_seen_once_is_not_answered() {
        let mut cache = LineCache::default();
        let line = input(6, 1, 0, 2);
        let Found::New(at) = cache.find(&line, 1) else {
            panic!("new");
        };
        cache.note(at, &line);
        // Seen is all it is until something is kept for it, however often it is asked for.
        assert_eq!(cache.find(&line, 1), Found::Seen(at));
        assert_eq!(cache.find(&line, 1), Found::Seen(at));
        assert_eq!(cache.hits(), 0);
    }

    #[test]
    fn a_verdict_is_kept_like_an_output() {
        let mut cache = LineCache::default();
        let line = input(4, 5, 1, 6);
        let Found::New(at) = cache.find(&line, 1) else {
            panic!("new");
        };
        cache.note(at, &line);
        cache.keep_vanilla(at);
        assert_eq!(cache.find(&line, 1), Found::Vanilla);
        assert_eq!(cache.hits(), 1);
    }

    #[test]
    fn lines_that_share_a_place_are_told_apart_by_every_byte() {
        let mut cache = LineCache::default();
        // Twelve words; the sampled ones are 0, 1, 2, 6, 10 and 11. These two differ in word 4
        // only, so they have the same place.
        let a = input(12, 7, 4, 100);
        let b = input(12, 7, 4, 101);
        assert_eq!(slot(&a), slot(&b));
        let Found::New(at) = cache.find(&a, 1) else {
            panic!("new");
        };
        cache.note(at, &a);
        cache.keep(at, b"a");
        assert_eq!(cache.find(&a, 1), Found::Ready(at));
        // The other line is not the one kept there, whatever the place says.
        assert_eq!(cache.find(&b, 1), Found::New(at));
        cache.note(at, &b);
        assert_eq!(cache.find(&b, 1), Found::Seen(at));
        // It took the place: the first line starts over, and its old output is gone with it.
        assert_eq!(cache.find(&a, 1), Found::New(at));
        cache.note(at, &a);
        assert_eq!(cache.find(&a, 1), Found::Seen(at));
        assert!(cache.output(at).is_empty());
    }

    #[test]
    fn a_line_that_is_a_prefix_of_another_is_another_line() {
        let mut cache = LineCache::default();
        let long = input(8, 3, 0, 3);
        let short = long[..48].to_vec();
        for line in [&long, &short] {
            let Found::New(at) = cache.find(line, 1) else {
                panic!("new");
            };
            cache.note(at, line);
            cache.keep(at, line);
        }
        for line in [&long, &short] {
            match cache.find(line, 1) {
                // Still kept: then it is its own output that comes back.
                Found::Ready(at) => assert_eq!(cache.output(at), line.as_slice()),
                // Or the other one took its place.
                Found::New(_) => {}
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn another_epoch_forgets_every_line() {
        let mut cache = LineCache::default();
        let line = input(5, 9, 2, 1);
        let Found::New(at) = cache.find(&line, 4) else {
            panic!("new");
        };
        cache.note(at, &line);
        cache.keep(at, b"old pages");
        assert_eq!(cache.find(&line, 4), Found::Ready(at));
        assert_eq!(cache.find(&line, 5), Found::New(at));
        // And so does clear(), within an epoch.
        cache.note(at, &line);
        cache.keep(at, b"new pages");
        cache.clear();
        assert_eq!(cache.find(&line, 5), Found::New(at));
    }

    #[test]
    fn what_is_too_long_is_not_kept() {
        let mut cache = LineCache::default();
        let longest = input(MAX_INPUT / 8, 1, 0, 1);
        assert!(matches!(cache.find(&longest, 1), Found::New(_)));
        let too_long = input(MAX_INPUT / 8 + 1, 1, 0, 1);
        assert_eq!(cache.find(&too_long, 1), Found::Untracked);
        // Shorter than a header, or not in whole words: not an input this side reads at all.
        assert_eq!(cache.find(&[0u8; 8], 1), Found::Untracked);
        assert_eq!(cache.find(&[0u8; 20], 1), Found::Untracked);

        let line = input(3, 2, 0, 2);
        let Found::New(at) = cache.find(&line, 1) else {
            panic!("new");
        };
        cache.note(at, &line);
        cache.keep(at, &[0u8; MAX_OUTPUT + 1]);
        assert_eq!(cache.find(&line, 1), Found::Seen(at), "an output too long leaves the line seen");
        cache.keep(at, &[0u8; MAX_OUTPUT]);
        assert_eq!(cache.find(&line, 1), Found::Ready(at));
    }

    #[test]
    fn the_shortest_inputs_have_a_place() {
        // A header alone (the empty string), and a header with one record.
        for words in [2usize, 3, 4] {
            let line = input(words, 0, 0, 0);
            assert!(slot(&line) < SLOTS, "{words} words");
        }
    }
}
