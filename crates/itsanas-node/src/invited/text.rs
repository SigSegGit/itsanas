//! An invitation as a text: what a link and a QR code carry, and what is
//! found again in a message copied whole.
//!
//! `itsanas://join#` and letters of Crockford's base 32: capitals and digits
//! alone, so no messaging program reads formatting in them, a capital made of
//! a small letter changes nothing, and a QR code holds them in few squares.
//! Behind them: a version, a length, the fields and a checksum. The length
//! says where the code ends in what follows it, the checksum that nothing is
//! missing before.
//!
//! What it says is the word of whoever wrote it, and is told as such: the one
//! thing to check is that the coordinator gives that name to that account
//! ([`super::inviter_is_known`]).

use itsanas_crypto::{DeviceId, UserId};
use serde::{Deserialize, Serialize};

/// What a link begins with. Behind the `#`: what follows is sent to no server.
pub const LINK: &str = "itsanas://join#";

const VERSION: u8 = 1;
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const HEAD: usize = 3;
const SUM: usize = 4;
/// Most bytes of fields: an address of 255, two names' worth, five keys.
const MAX_BODY: usize = 640;
/// Most of a pasted text that is looked at.
const MAX_TEXT: usize = 64 * 1024;
/// Most links tried in one text.
const MAX_LINKS: usize = 8;

/// Room promised with an invitation.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Promised {
    /// Shown once to a machine of the inviter.
    pub secret: [u8; 32],
    pub bytes: u64,
}

impl std::fmt::Debug for Promised {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Promised")
            .field("bytes", &self.bytes)
            .finish_non_exhaustive()
    }
}

/// What an invitation says.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invitation {
    /// Where the coordinator is, and the device that must answer there.
    pub coordinator: String,
    pub device: DeviceId,
    /// What a coordinator that admits by invitation asks for.
    pub code: Option<[u8; 32]>,
    pub inviter: UserId,
    pub name: String,
    pub room: Option<Promised>,
    /// Until when it can be used (unix seconds).
    pub until: u64,
}

impl std::fmt::Debug for Invitation {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Invitation")
            .field("coordinator", &self.coordinator)
            .field("inviter", &self.inviter)
            .field("until", &self.until)
            .finish_non_exhaustive()
    }
}

/// Why a text is no invitation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Unread {
    #[error("There is no invitation in this text: paste the whole message you were sent")]
    None,
    #[error("Part of this invitation is missing or was changed: copy the whole message again")]
    Damaged,
    #[error("This invitation was made by a newer ITSaNAS: update this one first")]
    Newer,
}

fn sum(framed: &[u8]) -> [u8; SUM] {
    let hash = blake3::derive_key("itsanas v1 invitation text", framed);
    [hash[0], hash[1], hash[2], hash[3]]
}

fn letters(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 8 / 5 + 1);
    let (mut held, mut bits) = (0u32, 0u32);
    for byte in bytes {
        held = (held << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(ALPHABET[(held >> bits) as usize & 31]));
        }
        held &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(char::from(ALPHABET[(held << (5 - bits)) as usize & 31]));
    }
    out
}

fn value(letter: u8) -> Option<u32> {
    let letter = match letter.to_ascii_uppercase() {
        b'O' => b'0',
        b'I' | b'L' => b'1',
        other => other,
    };
    let at = ALPHABET.iter().position(|known| *known == letter)?;
    u32::try_from(at).ok()
}

/// The next `count` bytes of `from`, whatever a messaging program put between
/// the letters.
fn bytes_of(from: &mut impl Iterator<Item = u8>, count: usize) -> Result<Vec<u8>, Unread> {
    let mut out = Vec::with_capacity(count);
    let (mut held, mut bits) = (0u32, 0u32);
    while out.len() < count {
        let letter = from
            .by_ref()
            .find(u8::is_ascii_alphanumeric)
            .ok_or(Unread::Damaged)?;
        held = (held << 5) | value(letter).ok_or(Unread::Damaged)?;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from(held >> bits & 0xff).unwrap_or(0));
            held &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

/// The code at the start of `text`.
fn decode(text: &str) -> Result<Invitation, Unread> {
    let head = bytes_of(&mut text.bytes(), HEAD)?;
    if head[0] != VERSION {
        return Err(if head[0] > VERSION {
            Unread::Newer
        } else {
            Unread::Damaged
        });
    }
    let length = usize::from(u16::from_be_bytes([head[1], head[2]]));
    if length > MAX_BODY {
        return Err(Unread::Damaged);
    }
    let all = bytes_of(&mut text.bytes(), HEAD + length + SUM)?;
    let (framed, said) = all.split_at(HEAD + length);
    if sum(framed) != *said {
        return Err(Unread::Damaged);
    }
    let read: Invitation = postcard::from_bytes(&framed[HEAD..]).map_err(|_| Unread::Damaged)?;
    let plain = |text: &str| !text.is_empty() && !text.chars().any(char::is_control);
    let fits = read.coordinator.len() <= 255
        && plain(&read.coordinator)
        && !read.coordinator.contains(char::is_whitespace)
        && crate::coordinator::validate_username(&read.name).is_ok();
    fits.then_some(read).ok_or(Unread::Damaged)
}

impl Invitation {
    /// The link that says it.
    #[must_use]
    pub fn link(&self) -> String {
        let body = postcard::to_stdvec(self).unwrap_or_default();
        let length = u16::try_from(body.len()).unwrap_or(0);
        let mut framed = vec![VERSION];
        framed.extend_from_slice(&length.to_be_bytes());
        framed.extend_from_slice(&body);
        let sum = sum(&framed);
        framed.extend_from_slice(&sum);
        format!("{LINK}{}", letters(&framed))
    }

    /// The invitation in `text`: a link, a whole message around one, or the
    /// code alone, with spaces and line breaks anywhere.
    ///
    /// # Errors
    ///
    /// When there is none that is whole.
    pub fn read(text: &str) -> Result<Self, Unread> {
        let kept: String = text
            .chars()
            .take(MAX_TEXT)
            .filter(|c| !c.is_whitespace() && !is_invisible(*c))
            .collect();
        let lower = kept.to_ascii_lowercase();
        let mut why = Unread::None;
        for (at, link) in lower.match_indices(LINK).take(MAX_LINKS) {
            match decode(&kept[at + link.len()..]) {
                Ok(read) => return Ok(read),
                Err(error) => why = error,
            }
        }
        if why == Unread::None {
            return decode(&kept).map_err(|_| Unread::None);
        }
        Err(why)
    }
}

/// Characters of no width that a program puts in a long word to break it.
const fn is_invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{feff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn sample() -> Invitation {
        Invitation {
            coordinator: "coordinator.example:9898".to_owned(),
            device: DeviceId::from_bytes([3; 32]),
            code: Some([4; 32]),
            inviter: UserId::from_bytes([5; 32]),
            name: "alice".to_owned(),
            room: Some(Promised {
                secret: [6; 32],
                bytes: 200_000_000_000,
            }),
            until: 1_800_000_000,
        }
    }

    /// The link is short enough for a camera, and its first letters are what
    /// every later version must still read.
    #[test]
    fn an_invitation_is_read_back_from_its_link() {
        let link = sample().link();
        assert!(link.len() < 420, "{}: {link}", link.len());
        assert!(link.starts_with("itsanas://join#0"), "{link}");
        assert_eq!(Invitation::read(&link), Ok(sample()));
        assert_eq!(Invitation::read(&link[LINK.len()..]), Ok(sample()));
        let small = Invitation {
            code: None,
            room: None,
            ..sample()
        };
        assert_eq!(Invitation::read(&small.link()), Ok(small));
    }

    /// Copied whole, broken in lines, quoted, in capitals, with words after
    /// it: still the same invitation. Sabotage: read up to the first
    /// character that is no letter.
    #[test]
    fn red_team_an_invitation_survives_what_messaging_programs_do_to_it() {
        let link = sample().link();
        let mut broken = String::new();
        for (at, c) in link.chars().enumerate() {
            broken.push(c);
            match at % 30 {
                7 => broken.push('\n'),
                19 => broken.push_str("\r\n> "),
                25 => broken.push('\u{200b}'),
                _ => {}
            }
        }
        let quoted = link.replace(LINK, "ITSANAS://JOIN#").to_ascii_lowercase();
        for text in [
            format!("You are invited.\n\n{link}\n\nSee you soon, Alice"),
            format!("{broken}\nOn Monday somebody wrote:"),
            format!("  {quoted}."),
            format!("{LINK} {link}"),
        ] {
            assert_eq!(Invitation::read(&text), Ok(sample()), "{text}");
        }
    }

    /// Hostile text: cut anywhere, one letter changed anywhere, a length that
    /// lies, no end. Refused, and nothing is read as another invitation.
    /// Sabotage: do not check the sum.
    #[test]
    fn red_team_a_damaged_or_hostile_link_is_refused_and_never_read_as_another() {
        let link = sample().link();
        for end in 0..link.len() {
            assert!(Invitation::read(&link[..end]).is_err(), "cut at {end}");
        }
        for at in LINK.len()..link.len() - 1 {
            let mut changed = link.clone().into_bytes();
            changed[at] = if changed[at] == b'7' { b'8' } else { b'7' };
            let changed = String::from_utf8(changed).expect("ASCII");
            assert!(Invitation::read(&changed).is_err(), "letter {at}");
        }
        let newer = format!("{LINK}{}", letters(&[9, 0, 0, 1, 2, 3, 4]));
        assert_eq!(Invitation::read(&newer), Err(Unread::Newer));
        let endless = format!("{LINK}{}", "Z".repeat(4 * MAX_TEXT));
        assert!(Invitation::read(&endless).is_err());
        assert_eq!(Invitation::read(""), Err(Unread::None));
        assert_eq!(Invitation::read("héllo 你好"), Err(Unread::None));
        for (field, bad) in [("name", "a\nb"), ("address", "host name:1")] {
            let mut said = sample();
            if field == "name" {
                bad.clone_into(&mut said.name);
            } else {
                bad.clone_into(&mut said.coordinator);
            }
            assert_eq!(Invitation::read(&said.link()), Err(Unread::Damaged));
        }
    }
}
