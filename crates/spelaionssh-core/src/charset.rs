//! A server's character encoding (`terminal.encoding`, ADR-012 for Telnet, SSH too): what it
//! sends becomes UTF-8 for the terminal, and what the person types becomes the server's
//! encoding. UTF-8, the default, passes through untouched. The names are the WHATWG's labels (`iso-8859-1`,
//! `windows-1252`, `shift_jis`, `ibm866`…), as `encoding_rs` reads them.

use encoding_rs::{CoderResult, Decoder, Encoder, EncoderResult, Encoding, UTF_8};

/// What a character the device's encoding cannot hold is sent as.
const UNMAPPABLE: u8 = b'?';

/// A label `encoding_rs` does not know.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown character encoding \"{0}\" in terminal.encoding")]
pub(crate) struct UnknownEncoding(pub(crate) String);

/// The translation both ways for one session. It keeps what is left of a character split
/// across two reads, so a multibyte character is never cut.
pub(crate) enum Charset {
    Utf8,
    Other {
        decoder: Box<Decoder>,
        encoder: Box<Encoder>,
    },
}

impl Charset {
    pub(crate) fn for_label(label: &str) -> Result<Self, UnknownEncoding> {
        let encoding = Encoding::for_label(label.trim().as_bytes())
            .ok_or_else(|| UnknownEncoding(label.to_string()))?;
        if encoding == UTF_8 {
            return Ok(Charset::Utf8);
        }
        Ok(Charset::Other {
            decoder: Box::new(encoding.new_decoder_without_bom_handling()),
            encoder: Box::new(encoding.new_encoder()),
        })
    }

    /// What the device sent, as UTF-8 for the terminal. A byte the encoding does not define is
    /// U+FFFD.
    pub(crate) fn decode(&mut self, bytes: &[u8]) -> Vec<u8> {
        match self {
            Charset::Utf8 => bytes.to_vec(),
            Charset::Other { decoder, .. } => {
                let mut out = String::with_capacity(
                    decoder
                        .max_utf8_buffer_length(bytes.len())
                        .unwrap_or(bytes.len() * 3),
                );
                let mut rest = bytes;
                loop {
                    let (result, read, _) = decoder.decode_to_string(rest, &mut out, false);
                    rest = &rest[read..];
                    match result {
                        CoderResult::InputEmpty => break,
                        CoderResult::OutputFull => out.reserve(rest.len() * 3 + 16),
                    }
                }
                out.into_bytes()
            }
        }
    }

    /// What the person typed (UTF-8 from the terminal), in the device's encoding. A character
    /// the encoding cannot hold is sent as `?`.
    pub(crate) fn encode(&mut self, bytes: &[u8]) -> Vec<u8> {
        match self {
            Charset::Utf8 => bytes.to_vec(),
            Charset::Other { encoder, .. } => {
                let text = String::from_utf8_lossy(bytes);
                let mut out = Vec::with_capacity(bytes.len() + 8);
                let mut rest: &str = &text;
                loop {
                    let mut buffer = [0u8; 256];
                    let (result, read, written) =
                        encoder.encode_from_utf8_without_replacement(rest, &mut buffer, false);
                    out.extend_from_slice(&buffer[..written]);
                    rest = &rest[read..];
                    match result {
                        EncoderResult::InputEmpty => break,
                        EncoderResult::OutputFull => {}
                        EncoderResult::Unmappable(_) => out.push(UNMAPPABLE),
                    }
                }
                out
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_passes_through_untouched_even_when_it_is_not_valid() {
        let mut charset = Charset::for_label("UTF-8").expect("known");
        assert!(matches!(charset, Charset::Utf8));
        assert_eq!(charset.decode(b"a\xffb"), b"a\xffb");
        assert_eq!(charset.encode("ñ".as_bytes()), "ñ".as_bytes());
    }

    #[test]
    fn latin1_becomes_utf8_and_back() {
        let mut charset = Charset::for_label("iso-8859-1").expect("known");
        assert_eq!(
            charset.decode(b"Contrase\xf1a: "),
            "Contraseña: ".as_bytes()
        );
        assert_eq!(charset.encode("año".as_bytes()), b"a\xf1o");
    }

    #[test]
    fn a_character_split_across_two_reads_is_not_cut() {
        let mut charset = Charset::for_label("shift_jis").expect("known");
        // 日 is 0x93 0xFA in Shift_JIS.
        let mut out = charset.decode(&[b'a', 0x93]);
        out.extend(charset.decode(&[0xFA, b'b']));
        assert_eq!(String::from_utf8(out).expect("UTF-8"), "a日b");
    }

    #[test]
    fn what_the_encoding_cannot_hold_is_sent_as_a_question_mark() {
        let mut charset = Charset::for_label("iso-8859-1").expect("known");
        assert_eq!(charset.encode("a日b".as_bytes()), b"a?b");
    }

    #[test]
    fn an_unknown_name_is_refused_naming_it() {
        let Err(error) = Charset::for_label("klingon-8") else {
            panic!("not an encoding");
        };
        assert_eq!(
            error.to_string(),
            "unknown character encoding \"klingon-8\" in terminal.encoding"
        );
    }
}
