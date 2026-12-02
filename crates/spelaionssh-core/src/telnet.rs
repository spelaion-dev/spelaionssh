//! Telnet's side of a session (ADR-012, TERM-9): the option negotiation over the byte stream a
//! route gives, and the translation between what the terminal speaks (UTF-8) and what the
//! device speaks (the connection's `terminal.encoding`).
//!
//! Only four options are negotiated: the server may echo (ECHO) and suppress go-ahead (SGA);
//! this side may suppress go-ahead, and tells the window size (NAWS, RFC 1073) and the terminal
//! type (TTYPE, RFC 1091). Anything else is refused. Each option is negotiated as RFC 1143 asks,
//! answering only a change, so two ends never loop. A subnegotiation keeps at most
//! [`SUBNEGOTIATION_MAX`] bytes and drops the rest.
//!
//! Pure: bytes in, bytes out. The session's actor owns the stream; nothing here waits.

use crate::session::TerminalSize;

const IAC: u8 = 255;
const DONT: u8 = 254;
const DO: u8 = 253;
const WONT: u8 = 252;
const WILL: u8 = 251;
const SB: u8 = 250;
const SE: u8 = 240;

const ECHO: u8 = 1;
const SGA: u8 = 3;
const TTYPE: u8 = 24;
const NAWS: u8 = 31;

const TTYPE_IS: u8 = 0;
const TTYPE_SEND: u8 = 1;

const CR: u8 = b'\r';
const LF: u8 = b'\n';
const NUL: u8 = 0;

/// The most bytes of one subnegotiation kept. A terminal type request is two bytes; the rest
/// of a longer one is dropped, and it is not answered.
pub(crate) const SUBNEGOTIATION_MAX: usize = 64;

/// One side of one option (RFC 1143, without `WANTNO`: this side never turns an option off on
/// its own).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Side {
    #[default]
    No,
    /// Asked for, not answered yet.
    WantYes,
    Yes,
}

/// What the parser is in the middle of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Parse {
    Data,
    /// After an `IAC`.
    Iac,
    /// After `IAC` and `WILL`, `WONT`, `DO` or `DONT`.
    Verb(u8),
    /// Inside `IAC SB`.
    Sub,
    /// An `IAC` inside a subnegotiation.
    SubIac,
}

/// The bytes from the network, split: what the terminal shows, and what goes back.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Received {
    /// For the terminal, in the device's encoding still.
    pub(crate) data: Vec<u8>,
    /// Negotiation to send back to the device.
    pub(crate) reply: Vec<u8>,
}

/// The negotiation of one Telnet session.
#[derive(Debug)]
pub(crate) struct Negotiation {
    parse: Parse,
    sub: Vec<u8>,
    /// More than [`SUBNEGOTIATION_MAX`] bytes came in the current one.
    sub_overflow: bool,
    /// The last data byte was a CR: a NUL right after it only says "a bare CR".
    after_cr: bool,
    term_type: String,
    size: TerminalSize,
    /// What the device does: ECHO and SGA.
    echo: Side,
    remote_sga: Side,
    /// What this side does: SGA, NAWS and TTYPE.
    local_sga: Side,
    naws: Side,
    ttype: Side,
}

impl Negotiation {
    pub(crate) fn new(term_type: &str, size: TerminalSize) -> Self {
        Self {
            parse: Parse::Data,
            sub: Vec::new(),
            sub_overflow: false,
            after_cr: false,
            term_type: term_type.to_string(),
            size,
            echo: Side::No,
            remote_sga: Side::No,
            local_sga: Side::No,
            naws: Side::No,
            ttype: Side::No,
        }
    }

    /// What this side offers when the stream opens: to tell the window size and the terminal
    /// type, and that the device suppress go-ahead and echo, as a terminal expects.
    pub(crate) fn start(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        for (side, verb, option) in [
            (&mut self.naws, WILL, NAWS),
            (&mut self.ttype, WILL, TTYPE),
            (&mut self.remote_sga, DO, SGA),
            (&mut self.echo, DO, ECHO),
        ] {
            *side = Side::WantYes;
            out.extend_from_slice(&[IAC, verb, option]);
        }
        out
    }

    /// The window has a new size: told to the device if it agreed to hear it.
    pub(crate) fn resize(&mut self, size: TerminalSize) -> Vec<u8> {
        self.size = size;
        if self.naws == Side::Yes {
            self.window_size()
        } else {
            Vec::new()
        }
    }

    /// Bytes from the network.
    pub(crate) fn receive(&mut self, bytes: &[u8]) -> Received {
        let mut received = Received::default();
        for &byte in bytes {
            self.parse = match self.parse {
                Parse::Data => {
                    if byte == IAC {
                        Parse::Iac
                    } else {
                        self.data(byte, &mut received.data);
                        Parse::Data
                    }
                }
                Parse::Iac => match byte {
                    IAC => {
                        self.data(IAC, &mut received.data);
                        Parse::Data
                    }
                    WILL | WONT | DO | DONT => Parse::Verb(byte),
                    SB => {
                        self.sub.clear();
                        self.sub_overflow = false;
                        Parse::Sub
                    }
                    // NOP, GA, a data mark, a break, an interrupt…: nothing to show or answer.
                    _ => Parse::Data,
                },
                Parse::Verb(verb) => {
                    self.negotiate(verb, byte, &mut received.reply);
                    Parse::Data
                }
                Parse::Sub => {
                    if byte == IAC {
                        Parse::SubIac
                    } else {
                        self.sub_byte(byte);
                        Parse::Sub
                    }
                }
                Parse::SubIac => match byte {
                    SE => {
                        self.subnegotiation(&mut received.reply);
                        Parse::Data
                    }
                    IAC => {
                        self.sub_byte(IAC);
                        Parse::Sub
                    }
                    // Not allowed inside a subnegotiation: it ends there, unanswered.
                    _ => Parse::Data,
                },
            };
        }
        received
    }

    /// What the person typed, in the device's encoding, for the network: an `IAC` doubled,
    /// and a CR not followed by LF sent as CR NUL (RFC 854's bare CR).
    pub(crate) fn send(&self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len() + 2);
        for (i, &byte) in bytes.iter().enumerate() {
            match byte {
                IAC => out.extend_from_slice(&[IAC, IAC]),
                CR if bytes.get(i + 1) != Some(&LF) => out.extend_from_slice(&[CR, NUL]),
                _ => out.push(byte),
            }
        }
        out
    }

    /// Whether the device echoes what is typed (it agreed to ECHO).
    #[cfg(test)]
    fn device_echoes(&self) -> bool {
        self.echo == Side::Yes
    }

    fn data(&mut self, byte: u8, data: &mut Vec<u8>) {
        if self.after_cr && byte == NUL {
            self.after_cr = false;
            return;
        }
        self.after_cr = byte == CR;
        data.push(byte);
    }

    fn sub_byte(&mut self, byte: u8) {
        if self.sub.len() < SUBNEGOTIATION_MAX {
            self.sub.push(byte);
        } else {
            self.sub_overflow = true;
        }
    }

    /// `IAC verb option` from the device, answered only when it changes something.
    fn negotiate(&mut self, verb: u8, option: u8, reply: &mut Vec<u8>) {
        match verb {
            // The device offers, or refuses, to do something.
            WILL | WONT => {
                let Some(side) = self.remote(option) else {
                    if verb == WILL {
                        reply.extend_from_slice(&[IAC, DONT, option]);
                    }
                    return;
                };
                let (next, answer) = answer(*side, verb == WILL);
                *side = next;
                if let Some(yes) = answer {
                    reply.extend_from_slice(&[IAC, if yes { DO } else { DONT }, option]);
                }
            }
            // The device asks this side to do something, or not to.
            DO | DONT => {
                let Some(side) = self.local(option) else {
                    if verb == DO {
                        reply.extend_from_slice(&[IAC, WONT, option]);
                    }
                    return;
                };
                let was = *side;
                let (next, answer) = answer(was, verb == DO);
                *side = next;
                if let Some(yes) = answer {
                    reply.extend_from_slice(&[IAC, if yes { WILL } else { WONT }, option]);
                }
                // Agreed to tell the window size: tell it now.
                if option == NAWS && was != Side::Yes && next == Side::Yes {
                    reply.extend_from_slice(&self.window_size());
                }
            }
            _ => {}
        }
    }

    /// The device's side of an option this side accepts, or `None` to refuse it.
    fn remote(&mut self, option: u8) -> Option<&mut Side> {
        match option {
            ECHO => Some(&mut self.echo),
            SGA => Some(&mut self.remote_sga),
            _ => None,
        }
    }

    /// This side of an option it can do, or `None` to refuse it.
    fn local(&mut self, option: u8) -> Option<&mut Side> {
        match option {
            SGA => Some(&mut self.local_sga),
            NAWS => Some(&mut self.naws),
            TTYPE => Some(&mut self.ttype),
            _ => None,
        }
    }

    /// A whole subnegotiation from the device. Only a terminal type request is answered, and
    /// only once this side agreed to TTYPE.
    fn subnegotiation(&mut self, reply: &mut Vec<u8>) {
        if self.sub_overflow {
            return;
        }
        if self.sub == [TTYPE, TTYPE_SEND] && self.ttype == Side::Yes {
            reply.extend_from_slice(&[IAC, SB, TTYPE, TTYPE_IS]);
            for &byte in self.term_type.as_bytes() {
                // A terminal type is ASCII; an IAC in it would end the subnegotiation.
                if byte != IAC {
                    reply.push(byte);
                }
            }
            reply.extend_from_slice(&[IAC, SE]);
        }
    }

    /// `IAC SB NAWS width height IAC SE`, a 255 in a size doubled.
    fn window_size(&self) -> Vec<u8> {
        let mut out = vec![IAC, SB, NAWS];
        for value in [self.size.cols, self.size.rows] {
            for byte in value.to_be_bytes() {
                out.push(byte);
                if byte == IAC {
                    out.push(IAC);
                }
            }
        }
        out.extend_from_slice(&[IAC, SE]);
        out
    }
}

/// RFC 1143 for an option this side accepts: the side's next state, and what to answer
/// (`Some(true)` agree, `Some(false)` refuse, `None` nothing) when the other end says `yes` or
/// no.
fn answer(side: Side, yes: bool) -> (Side, Option<bool>) {
    match (side, yes) {
        (Side::No, true) => (Side::Yes, Some(true)),
        (Side::No, false) => (Side::No, None),
        // The answer to what this side asked: nothing more to say.
        (Side::WantYes, true) => (Side::Yes, None),
        (Side::WantYes, false) => (Side::No, None),
        (Side::Yes, true) => (Side::Yes, None),
        (Side::Yes, false) => (Side::No, Some(false)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

    fn negotiation() -> Negotiation {
        Negotiation::new("xterm-256color", SIZE)
    }

    #[test]
    fn it_starts_by_offering_the_window_size_and_terminal_type_and_asking_for_echo() {
        let mut telnet = negotiation();
        assert_eq!(
            telnet.start(),
            [
                IAC, WILL, NAWS, IAC, WILL, TTYPE, IAC, DO, SGA, IAC, DO, ECHO
            ]
        );
    }

    #[test]
    fn data_passes_through_and_a_doubled_iac_is_one_byte() {
        let mut telnet = negotiation();
        let received = telnet.receive(b"login: \xff\xff!");
        assert_eq!(received.data, b"login: \xff!");
        assert!(received.reply.is_empty());
    }

    #[test]
    fn the_answers_to_what_it_offered_are_not_answered_again() {
        let mut telnet = negotiation();
        telnet.start();
        let received = telnet.receive(&[
            IAC, DO, NAWS, IAC, DO, TTYPE, IAC, WILL, SGA, IAC, WILL, ECHO,
        ]);
        // Agreeing to NAWS sends the size at once; nothing else is said.
        assert_eq!(received.reply, [IAC, SB, NAWS, 0, 80, 0, 24, IAC, SE]);
        assert!(received.data.is_empty());
        assert!(telnet.device_echoes());
        // Said again, nothing changes and nothing is answered: no loop.
        let again = telnet.receive(&[IAC, DO, NAWS, IAC, WILL, ECHO]);
        assert!(again.reply.is_empty());
    }

    #[test]
    fn a_device_that_asks_first_is_agreed_with_once() {
        let mut telnet = negotiation();
        let received = telnet.receive(&[IAC, DO, TTYPE, IAC, WILL, ECHO, IAC, DO, SGA]);
        assert_eq!(
            received.reply,
            [IAC, WILL, TTYPE, IAC, DO, ECHO, IAC, WILL, SGA]
        );
        assert!(telnet.receive(&[IAC, DO, TTYPE]).reply.is_empty());
    }

    #[test]
    fn anything_else_is_refused_and_a_refusal_is_not_answered() {
        let mut telnet = negotiation();
        // Binary (0), linemode (34), environment (39), status (5).
        let received = telnet.receive(&[IAC, DO, 0, IAC, WILL, 34, IAC, DO, 39, IAC, WILL, 5]);
        assert_eq!(
            received.reply,
            [IAC, WONT, 0, IAC, DONT, 34, IAC, WONT, 39, IAC, DONT, 5]
        );
        assert!(
            telnet
                .receive(&[IAC, DONT, 0, IAC, WONT, 34])
                .reply
                .is_empty()
        );
    }

    #[test]
    fn a_device_that_stops_echoing_is_acknowledged_once() {
        let mut telnet = negotiation();
        telnet.receive(&[IAC, WILL, ECHO]);
        assert_eq!(telnet.receive(&[IAC, WONT, ECHO]).reply, [IAC, DONT, ECHO]);
        assert!(!telnet.device_echoes());
        assert!(telnet.receive(&[IAC, WONT, ECHO]).reply.is_empty());
    }

    #[test]
    fn the_terminal_type_is_sent_when_asked_and_only_after_agreeing() {
        let mut telnet = negotiation();
        let request = [IAC, SB, TTYPE, TTYPE_SEND, IAC, SE];
        assert!(telnet.receive(&request).reply.is_empty(), "not agreed yet");
        telnet.receive(&[IAC, DO, TTYPE]);
        let mut expected = vec![IAC, SB, TTYPE, TTYPE_IS];
        expected.extend_from_slice(b"xterm-256color");
        expected.extend_from_slice(&[IAC, SE]);
        assert_eq!(telnet.receive(&request).reply, expected);
    }

    #[test]
    fn a_subnegotiation_split_across_reads_is_put_back_together() {
        let mut telnet = negotiation();
        telnet.receive(&[IAC, DO, TTYPE]);
        let mut reply = Vec::new();
        for byte in [IAC, SB, TTYPE, TTYPE_SEND, IAC, SE] {
            reply.extend(telnet.receive(&[byte]).reply);
        }
        assert!(reply.starts_with(&[IAC, SB, TTYPE, TTYPE_IS]));
        assert!(reply.ends_with(&[IAC, SE]));
    }

    #[test]
    fn a_subnegotiation_longer_than_the_limit_is_dropped_unanswered() {
        let mut telnet = negotiation();
        telnet.receive(&[IAC, DO, TTYPE]);
        let mut long = vec![IAC, SB, TTYPE, TTYPE_SEND];
        long.extend(std::iter::repeat_n(b'x', SUBNEGOTIATION_MAX * 1000));
        long.extend_from_slice(&[IAC, SE]);
        long.extend_from_slice(b"after");
        let received = telnet.receive(&long);
        assert!(received.reply.is_empty());
        assert_eq!(received.data, b"after", "what follows is data again");
        assert!(telnet.sub.len() <= SUBNEGOTIATION_MAX);
    }

    #[test]
    fn a_resize_is_told_only_once_the_device_agreed_and_a_255_is_doubled() {
        let mut telnet = negotiation();
        assert!(
            telnet
                .resize(TerminalSize {
                    cols: 100,
                    rows: 30
                })
                .is_empty()
        );
        let agreed = telnet.receive(&[IAC, DO, NAWS]);
        assert_eq!(
            agreed.reply,
            [IAC, WILL, NAWS, IAC, SB, NAWS, 0, 100, 0, 30, IAC, SE]
        );
        assert_eq!(
            telnet.resize(TerminalSize {
                cols: 255,
                rows: 300
            }),
            [IAC, SB, NAWS, 0, 255, 255, 1, 44, IAC, SE]
        );
        // Told to stop: no more sizes.
        assert_eq!(telnet.receive(&[IAC, DONT, NAWS]).reply, [IAC, WONT, NAWS]);
        assert!(telnet.resize(SIZE).is_empty());
    }

    #[test]
    fn other_commands_are_neither_shown_nor_answered() {
        let mut telnet = negotiation();
        // NOP, go-ahead, data mark, are-you-there.
        let received = telnet.receive(&[b'a', IAC, 241, IAC, 249, IAC, 242, IAC, 246, b'b']);
        assert_eq!(received.data, b"ab");
        assert!(received.reply.is_empty());
    }

    #[test]
    fn a_command_split_across_reads_is_still_one_command() {
        let mut telnet = negotiation();
        assert!(telnet.receive(&[IAC]).reply.is_empty());
        assert!(telnet.receive(&[WILL]).reply.is_empty());
        assert_eq!(telnet.receive(&[ECHO]).reply, [IAC, DO, ECHO]);
    }

    #[test]
    fn a_bare_cr_from_the_device_loses_its_nul_even_across_reads() {
        let mut telnet = negotiation();
        assert_eq!(telnet.receive(b"a\r\0b\r\n").data, b"a\rb\r\n");
        assert_eq!(telnet.receive(b"c\r").data, b"c\r");
        assert_eq!(telnet.receive(b"\0d").data, b"d");
        // A NUL anywhere else is data.
        assert_eq!(telnet.receive(b"\0").data, b"\0");
    }

    #[test]
    fn what_is_typed_doubles_an_iac_and_sends_a_bare_cr_as_cr_nul() {
        let telnet = negotiation();
        assert_eq!(telnet.send(b"ls\r"), b"ls\r\0");
        assert_eq!(telnet.send(b"ls\r\n"), b"ls\r\n");
        assert_eq!(telnet.send(&[b'a', IAC, b'b']), [b'a', IAC, IAC, b'b']);
    }
}
