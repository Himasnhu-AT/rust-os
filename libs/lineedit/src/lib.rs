//! Line editing for the text console, in user space: the kernel's console-read call hands over raw
//! bytes (CR for Enter, DEL or BS for backspace), and everything else happens here.
//!
//! [LineEditor] is a byte-at-a-time state machine; [LineReader] drives it from a [Console]
//! (reads in chunks, so bytes that arrive after a newline are kept for the next line).
//!
//! Rules, all explicit:
//! - Printable ASCII is appended; DEL and BS erase one character; ^U erases the line; ^C abandons
//!   it ([Outcome::Interrupted]); ^D on an empty line is end of input ([Outcome::Eof]).
//! - CR, LF and CR LF each end a line once (a CR LF pair is not two lines).
//! - Escape sequences (arrow keys and the like) are consumed without effect.
//! - A line longer than the limit, or containing a byte the editor does not accept (non-ASCII,
//!   control characters such as TAB), is never returned truncated or repaired: it ends with
//!   [Outcome::Rejected] when Enter is pressed. Erasing does not clear the mark; only ^U does.
//! - With echo off (passwords) nothing is echoed except the final newline.
#![no_std]
#![forbid(unsafe_code)]

/// Largest line limit a [LineEditor] can be configured with.
pub const CAP: usize = 256;

const BEL: u8 = 7;
const BS: u8 = 8;
const LF: u8 = b'\n';
const CR: u8 = b'\r';
const ESC: u8 = 0x1b;
const DEL: u8 = 0x7f;
const CTRL_C: u8 = 3;
const CTRL_D: u8 = 4;
const CTRL_U: u8 = 21;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reject {
    TooLong,
    NotAscii,
    Control,
}

/// How a finished line ended (what [LineReader::read_line] returns).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Done {
    /// A complete line is available from [LineReader::line].
    Line,
    /// Enter was pressed on a line that must not be used.
    Rejected(Reject),
    /// ^C: the line was abandoned.
    Interrupted,
    /// ^D on an empty line.
    Eof,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Keep feeding bytes.
    Pending,
    /// A complete line is available from [LineEditor::line].
    Line,
    /// Enter was pressed on a line that must not be used.
    Rejected(Reject),
    /// ^C: the line was abandoned.
    Interrupted,
    /// ^D on an empty line.
    Eof,
}

/// What to show for one input byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Echo {
    None,
    Byte(u8),
    /// Move the cursor back over n characters and blank them (BS SPACE BS each).
    Erase(usize),
    /// ^C and a newline.
    Interrupt,
    Newline,
}

impl Echo {
    /// Emits the bytes through f in pieces of at most 3 bytes.
    pub fn emit(&self, mut f: impl FnMut(&[u8])) {
        match *self {
            Echo::None => {}
            Echo::Byte(b) => f(&[b]),
            Echo::Erase(n) => {
                for _ in 0..n {
                    f(&[BS, b' ', BS]);
                }
            }
            Echo::Interrupt => f(b"^C\n"),
            Echo::Newline => f(b"\n"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub echo: Echo,
    pub outcome: Outcome,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Esc {
    None,
    Seen,
    Csi,
}

pub struct LineEditor {
    buf: [u8; CAP],
    max: usize,
    len: usize,
    echo: bool,
    prev_cr: bool,
    esc: Esc,
    reject: Option<Reject>,
    finished: bool,
}

impl LineEditor {
    /// An editor accepting lines of at most max bytes (1..=[CAP]).
    pub fn new(max: usize) -> LineEditor {
        assert!((1..=CAP).contains(&max), "line limit out of range");
        LineEditor {
            buf: [0; CAP],
            max,
            len: 0,
            echo: true,
            prev_cr: false,
            esc: Esc::None,
            reject: None,
            finished: false,
        }
    }

    /// Chooses whether typed characters are echoed (effective from the next byte).
    pub fn set_echo(&mut self, on: bool) {
        self.echo = on;
    }

    /// Starts a fresh line (the CR LF memory is kept).
    pub fn reset(&mut self) {
        self.buf.fill(0);
        self.len = 0;
        self.esc = Esc::None;
        self.reject = None;
        self.finished = false;
    }

    /// The finished line (valid after [Outcome::Line]; ASCII by construction).
    pub fn line(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }

    /// Characters typed so far on the unfinished line.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn echoed(&self, e: Echo) -> Echo {
        if self.echo { e } else { Echo::None }
    }

    fn end(&mut self) -> Step {
        self.finished = true;
        let outcome = match self.reject {
            Some(r) => Outcome::Rejected(r),
            None => Outcome::Line,
        };
        // the newline is shown even without echo, so the next prompt starts on its own line
        Step {
            echo: Echo::Newline,
            outcome,
        }
    }

    fn note(&mut self, r: Reject) {
        self.reject.get_or_insert(r);
    }

    pub fn feed(&mut self, b: u8) -> Step {
        if self.finished {
            // the previous line was consumed by the caller; its buffer is wiped before reuse
            self.reset();
        }
        let pending = |echo| Step {
            echo,
            outcome: Outcome::Pending,
        };
        match self.esc {
            Esc::Seen if b < 0x20 || b == DEL => self.esc = Esc::None, // a control byte is not part of it
            Esc::Seen => {
                self.esc = if b == b'[' || b == b'O' {
                    Esc::Csi
                } else {
                    Esc::None
                };
                return pending(Echo::None);
            }
            Esc::Csi => match b {
                0x20..=0x3f => return pending(Echo::None),
                0x40..=0x7e => {
                    self.esc = Esc::None;
                    return pending(Echo::None);
                }
                // anything else ends the sequence and is handled as a normal byte below
                _ => self.esc = Esc::None,
            },
            Esc::None => {}
        }
        let was_cr = core::mem::replace(&mut self.prev_cr, false);
        match b {
            CR => {
                self.prev_cr = true;
                self.end()
            }
            LF if was_cr => pending(Echo::None),
            LF => self.end(),
            ESC => {
                self.esc = Esc::Seen;
                pending(Echo::None)
            }
            CTRL_C => {
                self.finished = true;
                Step {
                    echo: Echo::Interrupt,
                    outcome: Outcome::Interrupted,
                }
            }
            CTRL_D if self.len == 0 && self.reject.is_none() => {
                self.finished = true;
                Step {
                    echo: Echo::None,
                    outcome: Outcome::Eof,
                }
            }
            CTRL_D => {
                self.note(Reject::Control);
                pending(self.echoed(Echo::Byte(BEL)))
            }
            BS | DEL => {
                if self.len == 0 {
                    return pending(Echo::None);
                }
                self.len -= 1;
                self.buf[self.len] = 0;
                pending(self.echoed(Echo::Erase(1)))
            }
            CTRL_U => {
                let n = self.len;
                self.buf[..n].fill(0);
                self.len = 0;
                self.reject = None;
                pending(self.echoed(Echo::Erase(n)))
            }
            0x20..=0x7e => {
                if self.len < self.max {
                    self.buf[self.len] = b;
                    self.len += 1;
                    pending(self.echoed(Echo::Byte(b)))
                } else {
                    self.note(Reject::TooLong);
                    pending(self.echoed(Echo::Byte(BEL)))
                }
            }
            0x80..=0xff => {
                self.note(Reject::NotAscii);
                pending(self.echoed(Echo::Byte(BEL)))
            }
            _ => {
                self.note(Reject::Control);
                pending(self.echoed(Echo::Byte(BEL)))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IoError {
    /// No byte arrived within the idle timeout.
    Timeout,
    /// The system reported that input was lost (ring overflow or a damaged byte).
    Lost,
    /// Any other failure (a negative system call result).
    Other(i64),
}

/// The console as the line reader sees it.
pub trait Console {
    /// Blocks until at least one byte is available (at most buf.len() are returned) or timeout_ms
    /// passes.
    fn read(&mut self, buf: &mut [u8], timeout_ms: u64) -> Result<usize, IoError>;
    fn write(&mut self, bytes: &[u8]);
}

pub struct LineReader {
    ed: LineEditor,
    pend: [u8; 64],
    pos: usize,
    end: usize,
}

impl LineReader {
    pub fn new(max_line: usize) -> LineReader {
        LineReader {
            ed: LineEditor::new(max_line),
            pend: [0; 64],
            pos: 0,
            end: 0,
        }
    }

    /// The line after [Outcome::Line].
    pub fn line(&self) -> &str {
        self.ed.line()
    }

    /// Bytes received but not yet consumed (typed ahead).
    pub fn buffered(&self) -> usize {
        self.end - self.pos
    }

    fn discard(&mut self) {
        self.ed.reset();
        self.pend.fill(0);
        self.pos = 0;
        self.end = 0;
    }

    /// Reads one line. Bytes typed ahead are used first. Any error discards the partial line (and
    /// everything buffered, which may be damaged), so a half-typed password never survives.
    pub fn read_line<C: Console>(
        &mut self,
        con: &mut C,
        echo: bool,
        idle_timeout_ms: u64,
    ) -> Result<Done, IoError> {
        if !self.ed.finished {
            self.ed.reset(); // an earlier read ended mid-line (Err): start clean
        }
        self.ed.set_echo(echo);
        loop {
            while self.pos < self.end {
                let b = self.pend[self.pos];
                self.pend[self.pos] = 0;
                self.pos += 1;
                let step = self.ed.feed(b);
                step.echo.emit(|s| con.write(s));
                match step.outcome {
                    Outcome::Pending => {}
                    Outcome::Line => return Ok(Done::Line),
                    Outcome::Rejected(r) => return Ok(Done::Rejected(r)),
                    Outcome::Interrupted => return Ok(Done::Interrupted),
                    Outcome::Eof => return Ok(Done::Eof),
                }
            }
            self.pos = 0;
            self.end = 0;
            match con.read(&mut self.pend, idle_timeout_ms) {
                Ok(n) => {
                    // a console that returns more than it was given is broken, not trusted
                    self.end = n.min(self.pend.len());
                }
                Err(e) => {
                    self.discard();
                    return Err(e);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{collections::VecDeque, string::String, vec::Vec};

    /// Feeds bytes and collects echo and outcomes.
    fn run(ed: &mut LineEditor, input: &[u8]) -> (Vec<u8>, Vec<(Outcome, String)>) {
        let mut echo = Vec::new();
        let mut outs = Vec::new();
        for &b in input {
            let s = ed.feed(b);
            s.echo.emit(|x| echo.extend_from_slice(x));
            if s.outcome != Outcome::Pending {
                outs.push((s.outcome, String::from(ed.line())));
            }
        }
        (echo, outs)
    }

    fn lines(input: &[u8], max: usize) -> Vec<(Outcome, String)> {
        run(&mut LineEditor::new(max), input).1
    }

    #[test]
    fn plain_lines_with_every_line_ending() {
        for end in [&b"\n"[..], b"\r", b"\r\n"] {
            let mut inp = b"one".to_vec();
            inp.extend_from_slice(end);
            inp.extend_from_slice(b"two");
            inp.extend_from_slice(end);
            let l = lines(&inp, 32);
            assert_eq!(
                l,
                [(Outcome::Line, "one".into()), (Outcome::Line, "two".into())],
                "ending {end:?}"
            );
        }
    }

    #[test]
    fn crlf_is_one_line_but_lf_cr_is_two() {
        assert_eq!(lines(b"a\r\nb\r\n", 8).len(), 2);
        // empty lines in a row are real empty lines
        assert_eq!(lines(b"\n\n\n", 8).len(), 3);
        assert_eq!(lines(b"\r\r", 8).len(), 2);
        assert_eq!(lines(b"\n\r", 8).len(), 2);
        // a CR LF split by the caller's chunking is still one line end (memory survives reset)
        let mut ed = LineEditor::new(8);
        assert_eq!(run(&mut ed, b"x\r").1.len(), 1);
        assert_eq!(run(&mut ed, b"\ny\n").1, [(Outcome::Line, "y".into())]);
    }

    #[test]
    fn backspace_and_delete_erase_one_character() {
        for key in [8u8, 127u8] {
            let mut ed = LineEditor::new(16);
            let (echo, out) = run(&mut ed, &[b'a', b'b', b'x', key, b'c', b'\n']);
            assert_eq!(out, [(Outcome::Line, "abc".into())]);
            assert_eq!(echo, b"abx\x08 \x08c\n");
        }
    }

    #[test]
    fn backspace_on_an_empty_line_does_nothing() {
        let mut ed = LineEditor::new(16);
        let (echo, out) = run(&mut ed, &[127, 8, 127, b'\n']);
        assert_eq!(out, [(Outcome::Line, "".into())]);
        assert_eq!(echo, b"\n", "no stray erase sequences");
        // erasing past the start of the line never reaches the previous line
        let mut ed = LineEditor::new(16);
        let out = run(&mut ed, b"ab\n\x7f\x7fc\n").1;
        assert_eq!(
            out,
            [(Outcome::Line, "ab".into()), (Outcome::Line, "c".into())]
        );
    }

    #[test]
    fn kill_line_clears_everything_including_a_rejection() {
        let mut ed = LineEditor::new(4);
        let (echo, out) = run(&mut ed, b"abcdefgh\x15ok\n");
        assert_eq!(out, [(Outcome::Line, "ok".into())]);
        assert!(echo.starts_with(b"abcd\x07\x07\x07\x07"));
        let n = echo.windows(3).filter(|w| *w == b"\x08 \x08").count();
        assert_eq!(n, 4);
    }

    #[test]
    fn overflow_is_rejected_not_truncated() {
        let l = lines(b"12345678\nnext\n", 4);
        assert_eq!(
            l,
            [
                (Outcome::Rejected(Reject::TooLong), "1234".into()),
                (Outcome::Line, "next".into())
            ]
        );
        // exactly at the limit is fine
        assert_eq!(lines(b"1234\n", 4), [(Outcome::Line, "1234".into())]);
        // erasing after the overflow does not make the line valid
        assert_eq!(
            lines(b"123456\x7f\x7f\x7f\n", 4)[0].0,
            Outcome::Rejected(Reject::TooLong)
        );
    }

    #[test]
    fn limit_of_one_and_the_maximum() {
        assert_eq!(lines(b"a\n", 1), [(Outcome::Line, "a".into())]);
        assert_eq!(lines(b"ab\n", 1)[0].0, Outcome::Rejected(Reject::TooLong));
        let mut long = std::vec![b'x'; CAP];
        long.push(b'\n');
        assert_eq!(lines(&long, CAP)[0].0, Outcome::Line);
        long.insert(0, b'x');
        assert_eq!(lines(&long, CAP)[0].0, Outcome::Rejected(Reject::TooLong));
    }

    #[test]
    #[should_panic(expected = "line limit")]
    fn zero_limit_is_a_bug() {
        LineEditor::new(0);
    }

    #[test]
    #[should_panic(expected = "line limit")]
    fn limit_above_capacity_is_a_bug() {
        LineEditor::new(CAP + 1);
    }

    #[test]
    fn non_ascii_and_control_bytes_reject_the_line() {
        assert_eq!(
            lines("h\u{e9}llo\n".as_bytes(), 16)[0].0,
            Outcome::Rejected(Reject::NotAscii)
        );
        assert_eq!(
            lines(b"a\tb\n", 16)[0].0,
            Outcome::Rejected(Reject::Control)
        );
        assert_eq!(
            lines(b"a\x00b\n", 16)[0].0,
            Outcome::Rejected(Reject::Control)
        );
        // the first reason wins
        assert_eq!(
            lines(b"a\tb\xff\n", 16)[0].0,
            Outcome::Rejected(Reject::Control)
        );
        // and the next line is clean again
        let l = lines(b"\xff\nok\n", 16);
        assert_eq!(l[1], (Outcome::Line, "ok".into()));
    }

    #[test]
    fn interrupt_abandons_the_line() {
        let mut ed = LineEditor::new(16);
        let (echo, out) = run(&mut ed, b"secret\x03fresh\n");
        assert_eq!(
            out,
            [
                (Outcome::Interrupted, "secret".into()),
                (Outcome::Line, "fresh".into())
            ]
        );
        assert!(echo.windows(3).any(|w| w == b"^C\n"));
        // the abandoned text is gone from the buffer once the next line starts
        let mut ed = LineEditor::new(16);
        run(&mut ed, b"secret\x03");
        ed.feed(b'x');
        assert!(ed.buf[1..8].iter().all(|b| *b == 0));
    }

    #[test]
    fn eof_only_on_an_empty_line() {
        assert_eq!(lines(b"\x04", 8), [(Outcome::Eof, "".into())]);
        // after typing something ^D is refused and the line is marked bad
        let l = lines(b"ab\x04\n", 8);
        assert_eq!(l, [(Outcome::Rejected(Reject::Control), "ab".into())]);
        // after an erase back to empty it is end of input again
        assert_eq!(lines(b"a\x7f\x04", 8)[0].0, Outcome::Eof);
    }

    #[test]
    fn escape_sequences_are_swallowed() {
        // up arrow, left arrow, delete key (CSI 3 ~), SS3 sequence, and a bare ESC + letter
        let l = lines(b"a\x1b[Ab\x1b[D\x1b[3~c\x1bOPd\x1bxe\n", 16);
        assert_eq!(l, [(Outcome::Line, "abcde".into())]);
        // a CSI with parameters and intermediates
        assert_eq!(lines(b"\x1b[1;5Cz\n", 16), [(Outcome::Line, "z".into())]);
        // a control byte inside a sequence ends it and is handled (here: newline)
        assert_eq!(lines(b"a\x1b[\n", 16), [(Outcome::Line, "a".into())]);
        // an unfinished sequence at the end of a line does not leak into the next line
        let l = lines(b"a\x1b\nb\n", 16);
        assert_eq!(l.len(), 2);
    }

    #[test]
    fn silent_mode_echoes_only_the_newline() {
        let mut ed = LineEditor::new(16);
        ed.set_echo(false);
        let (echo, out) = run(&mut ed, b"hunter2\x7fX\n");
        assert_eq!(out, [(Outcome::Line, "hunterX".into())]);
        assert_eq!(echo, b"\n");
        // overflow and rejects are silent too (no bell that reveals the length)
        let mut ed = LineEditor::new(2);
        ed.set_echo(false);
        let (echo, _) = run(&mut ed, b"abcdef\n");
        assert_eq!(echo, b"\n");
    }

    #[test]
    fn every_byte_value_is_handled_without_panic() {
        for b in 0..=255u8 {
            let mut ed = LineEditor::new(4);
            for _ in 0..8 {
                ed.feed(b);
            }
            ed.feed(b'\n');
            ed.feed(b'\n');
        }
    }

    #[test]
    fn a_long_random_stream_never_returns_an_overlong_or_non_ascii_line() {
        let mut ed = LineEditor::new(10);
        let mut x = 0x2545_f491u32;
        let mut lines_seen = 0;
        for _ in 0..200_000 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let r = (x >> 8) as u8;
            let b = if r < 200 {
                0x20 + r % 95
            } else {
                [b'\n', 0x7f, 8, 21, 3, 4, 0x1b, b'[', b'A', 0x80][r as usize % 10]
            };
            let s = ed.feed(b);
            if s.outcome == Outcome::Line {
                lines_seen += 1;
                let l = ed.line();
                assert!(l.len() <= 10);
                assert!(l.bytes().all(|b| (0x20..0x7f).contains(&b)));
            }
        }
        assert!(lines_seen > 100);
    }

    // --- LineReader over a scripted console ---

    struct Script {
        chunks: VecDeque<Result<Vec<u8>, IoError>>,
        out: Vec<u8>,
        reads: usize,
        asked: Vec<u64>,
    }

    impl Script {
        fn new(c: Vec<Result<Vec<u8>, IoError>>) -> Script {
            Script {
                chunks: c.into(),
                out: Vec::new(),
                reads: 0,
                asked: Vec::new(),
            }
        }
    }

    impl Console for Script {
        fn read(&mut self, buf: &mut [u8], timeout_ms: u64) -> Result<usize, IoError> {
            self.reads += 1;
            self.asked.push(timeout_ms);
            match self.chunks.pop_front() {
                None => Err(IoError::Timeout),
                Some(Err(e)) => Err(e),
                Some(Ok(mut c)) => {
                    // a chunk larger than the buffer is delivered in pieces, like the real ring
                    let rest = if c.len() > buf.len() {
                        c.split_off(buf.len())
                    } else {
                        Vec::new()
                    };
                    buf[..c.len()].copy_from_slice(&c);
                    let n = c.len();
                    if !rest.is_empty() {
                        self.chunks.push_front(Ok(rest));
                    }
                    Ok(n)
                }
            }
        }
        fn write(&mut self, b: &[u8]) {
            self.out.extend_from_slice(b);
        }
    }

    #[test]
    fn partial_lines_wait_for_the_rest() {
        let mut con = Script::new(std::vec![
            Ok(b"al".to_vec()),
            Ok(b"ic".to_vec()),
            Ok(b"e\n".to_vec())
        ]);
        let mut r = LineReader::new(32);
        assert_eq!(r.read_line(&mut con, true, 1000), Ok(Done::Line));
        assert_eq!(r.line(), "alice");
        assert_eq!(con.reads, 3);
        assert_eq!(con.out, b"alice\n");
        assert_eq!(con.asked, [1000, 1000, 1000]);
    }

    #[test]
    fn typed_ahead_bytes_are_kept_for_the_next_line() {
        let mut con = Script::new(std::vec![Ok(b"alice\nsecret\nexit\r\nrest".to_vec())]);
        let mut r = LineReader::new(32);
        assert_eq!(r.read_line(&mut con, true, 10), Ok(Done::Line));
        assert_eq!(r.line(), "alice");
        assert_eq!(r.read_line(&mut con, false, 10), Ok(Done::Line));
        assert_eq!(r.line(), "secret");
        assert_eq!(r.read_line(&mut con, true, 10), Ok(Done::Line));
        assert_eq!(r.line(), "exit");
        assert_eq!(con.reads, 1, "one read served three lines");
        // the password was not echoed; the user name was
        assert_eq!(con.out, b"alice\n\nexit\n");
        assert_eq!(
            r.buffered(),
            5,
            "the LF of the CR LF and the start of the next line"
        );
        // the unfinished "rest" is completed by the next chunk
        con.chunks.push_back(Ok(b"!\n".to_vec()));
        assert_eq!(r.read_line(&mut con, true, 10), Ok(Done::Line));
        assert_eq!(r.line(), "rest!");
    }

    #[test]
    fn chunks_larger_than_the_buffer_are_not_lost() {
        let mut data = std::vec![b'a'; 200];
        data.push(b'\n');
        let mut con = Script::new(std::vec![Ok(data)]);
        let mut r = LineReader::new(250);
        assert_eq!(r.read_line(&mut con, false, 10), Ok(Done::Line));
        assert_eq!(r.line().len(), 200);
    }

    #[test]
    fn timeout_discards_the_partial_line() {
        let mut con = Script::new(std::vec![
            Ok(b"half".to_vec()),
            Err(IoError::Timeout),
            Ok(b"new\n".to_vec())
        ]);
        let mut r = LineReader::new(32);
        assert_eq!(r.read_line(&mut con, false, 10), Err(IoError::Timeout));
        assert_eq!(r.buffered(), 0);
        assert_eq!(r.read_line(&mut con, false, 10), Ok(Done::Line));
        assert_eq!(r.line(), "new", "the half-typed text did not survive");
    }

    #[test]
    fn lost_input_discards_the_line_and_everything_buffered() {
        let mut con = Script::new(std::vec![
            Ok(b"abc\ndef".to_vec()),
            Err(IoError::Lost),
            Ok(b"ghi\n".to_vec()),
        ]);
        let mut r = LineReader::new(32);
        assert_eq!(r.read_line(&mut con, true, 10), Ok(Done::Line));
        assert_eq!(r.line(), "abc");
        assert_eq!(r.read_line(&mut con, true, 10), Err(IoError::Lost));
        assert_eq!(r.buffered(), 0);
        assert_eq!(r.read_line(&mut con, true, 10), Ok(Done::Line));
        assert_eq!(r.line(), "ghi");
    }

    #[test]
    fn other_errors_pass_through() {
        let mut con = Script::new(std::vec![Err(IoError::Other(-4))]);
        let mut r = LineReader::new(32);
        assert_eq!(r.read_line(&mut con, true, 10), Err(IoError::Other(-4)));
    }

    #[test]
    fn interrupt_and_eof_come_through_the_reader() {
        let mut con = Script::new(std::vec![Ok(b"zz\x03\x04".to_vec())]);
        let mut r = LineReader::new(32);
        assert_eq!(r.read_line(&mut con, true, 10), Ok(Done::Interrupted));
        assert_eq!(r.read_line(&mut con, true, 10), Ok(Done::Eof));
    }

    #[test]
    fn rejected_line_does_not_stop_the_next() {
        let mut con = Script::new(std::vec![Ok(b"toolongline\nok\n".to_vec())]);
        let mut r = LineReader::new(4);
        assert_eq!(
            r.read_line(&mut con, true, 10),
            Ok(Done::Rejected(Reject::TooLong))
        );
        assert_eq!(r.read_line(&mut con, true, 10), Ok(Done::Line));
        assert_eq!(r.line(), "ok");
    }

    #[test]
    fn crlf_split_across_reads_is_one_line_end() {
        let mut con = Script::new(std::vec![Ok(b"a\r".to_vec()), Ok(b"\nb\r\n".to_vec())]);
        let mut r = LineReader::new(8);
        assert_eq!(r.read_line(&mut con, true, 10), Ok(Done::Line));
        assert_eq!(r.line(), "a");
        assert_eq!(r.read_line(&mut con, true, 10), Ok(Done::Line));
        assert_eq!(r.line(), "b");
    }
}
