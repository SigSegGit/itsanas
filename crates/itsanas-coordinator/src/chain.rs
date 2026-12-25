//! Being one of several coordinators: founding the chain they share, adding
//! one to it, and what the operator decides of it.
//!
//! Each of these is done with the service stopped, as `--suspend` is: the
//! directory is opened by one process. What the others must agree on is filed,
//! and put to them when this one starts.
//!
//! ```text
//! first$  itsanas-coordinator --found-chain one.example.org:9898
//! second$ itsanas-coordinator --identity
//! first$  itsanas-coordinator --add-coordinator <second's id>@two.example.org:9898
//! first$  itsanas-coordinator ...                              (started again)
//! second$ itsanas-coordinator --join <first's id>@one.example.org:9898
//! ```
//!
//! A joined coordinator follows, and votes once there is an odd number of
//! them that can: with two, one that is down would stop both.

use std::path::Path;

use crate::till::TillArgs;

use itsanas_coord::Directory;
use itsanas_coord::directory::{Chain, Founding};
use itsanas_coord::many::{self, fact::What};
use itsanas_crypto::{DeviceId, DeviceKeys, UserId};
use itsanas_ledger::{Seat, Seats, Terms, Trust};

#[derive(clap::Args, Debug)]
pub(crate) struct ChainArgs {
    /// Begin a ledger several coordinators can share, then exit.
    ///
    /// ADDRESS is where members and the other coordinators reach this one.
    /// The accounts it already has come along. The ledger is a rehearsal: no
    /// money in it is real, and it can never become one where it is.
    #[arg(long, value_name = "ADDRESS")]
    found_chain: Option<String>,

    /// What is kept of each rent, in thousandths, for good.
    #[arg(long, value_name = "N", requires = "found_chain", default_value_t = 100,
          value_parser = clap::value_parser!(u16).range(0..=500))]
    commission_per_mille: u16,

    /// What of each rent its host waits for until the lease ends, in
    /// thousandths, for good.
    #[arg(long, value_name = "N", requires = "found_chain", default_value_t = 100,
          value_parser = clap::value_parser!(u16).range(0..=500))]
    caution_per_mille: u16,

    /// What of a price is for the room itself, owed for the time its machine
    /// was there whatever is kept in it, in thousandths, for good.
    #[arg(long, value_name = "N", requires = "found_chain", default_value_t = 500,
          value_parser = clap::value_parser!(u16).range(0..=1000))]
    reserved_per_mille: u16,

    /// The coordinators will be run by different people: more than two thirds
    /// of them must agree, instead of more than half, and none of them keeps
    /// recovery blobs or email addresses.
    #[arg(long, requires = "found_chain")]
    several_operators: bool,

    /// Let one more coordinator in, then exit.
    #[arg(long, value_name = "DEVICE@ADDRESS")]
    add_coordinator: Option<String>,

    /// Stop counting on this coordinator, then exit.
    #[arg(long, value_name = "DEVICE")]
    remove_coordinator: Option<String>,

    /// Join the coordinators the one at DEVICE@ADDRESS is among, then exit.
    /// It must have been told of this one (`--add-coordinator`) and be
    /// running. This one's own directory must be empty.
    #[arg(long, value_name = "DEVICE@ADDRESS")]
    join: Option<String>,

    #[command(flatten)]
    till: TillArgs,

    /// Say where this coordinator is on the ledger, then exit.
    #[arg(long)]
    chain: bool,
}

impl ChainArgs {
    /// Do what was asked. `false` when nothing was, and the service is to run.
    pub(crate) fn run(
        &self,
        directory: &Directory,
        device: &DeviceKeys,
        invite_only: bool,
    ) -> Result<bool, String> {
        if let Some(address) = &self.found_chain {
            self.found(directory, device, address, invite_only)?;
        } else if let Some(seat) = &self.add_coordinator {
            let seat = seat_of(seat)?;
            file(directory, What::Await(seat.clone()))?;
            println!("{} at {} is let in", seat.device, seat.address);
            println!("  once this coordinator runs again; then, on the other machine, --join");
        } else if let Some(gone) = &self.remove_coordinator {
            remove(directory, gone)?;
        } else if let Some(seat) = &self.join {
            let seat = seat_of(seat)?;
            let chain = many::join(directory, device, &seat.address, seat.device)
                .map_err(|error| format!("could not join {}: {error}", seat.address))?;
            println!("joined, at block {}", chain.height);
            show(&chain);
        } else if self.till.run(directory)? {
            println!("  once the coordinator that keeps the till runs again");
        } else if self.chain {
            match chain_of(directory)? {
                Some(chain) => show(&chain),
                None => println!("alone: no ledger is shared with other coordinators"),
            }
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    fn found(
        &self,
        directory: &Directory,
        device: &DeviceKeys,
        address: &str,
        invite_only: bool,
    ) -> Result<(), String> {
        let me = device.device_id();
        let trust = if self.several_operators {
            Trust::SeveralOperators
        } else {
            Trust::OneOperator
        };
        let seat = Seat {
            device: me,
            address: address_of(address)?,
        };
        let salt = DeviceKeys::generate()
            .map_err(|error| format!("could not draw a name for the ledger: {error}"))?
            .device_id();
        let founding = Founding {
            seats: Seats::new(vec![seat], trust).map_err(|error| error.to_string())?,
            terms: Terms {
                commission_per_mille: self.commission_per_mille,
                caution_per_mille: self.caution_per_mille,
                reserved_per_mille: self.reserved_per_mille,
                ..Terms::rehearsed(me)
            },
            at_unix: itsanas_coord::server::now_unix(),
            salt: std::array::from_fn(|i| salt.as_bytes()[i]),
        };
        let chain = directory
            .found(founding, invite_only, me)
            .map_err(|error| format!("could not begin the ledger: {error}"))?;
        println!("a ledger is begun, a rehearsal: no money in it is real");
        show(&chain);
        Ok(())
    }
}

/// `DEVICE@ADDRESS`.
fn seat_of(text: &str) -> Result<Seat, String> {
    let wrong = || format!("{text:?} is not DEVICE@ADDRESS");
    let (device, address) = text.split_once('@').ok_or_else(wrong)?;
    Ok(Seat {
        device: device.parse().map_err(|_| wrong())?,
        address: address_of(address)?,
    })
}

/// A host and a port: every member will dial it as it is.
fn address_of(text: &str) -> Result<String, String> {
    let sound = text.rsplit_once(':').is_some_and(|(host, port)| {
        !host.is_empty()
            && !text.contains(char::is_whitespace)
            && port.parse::<u16>().is_ok_and(|port| port != 0)
    });
    if sound {
        Ok(text.to_owned())
    } else {
        Err(format!("{text:?} is not HOST:PORT"))
    }
}

fn chain_of(directory: &Directory) -> Result<Option<Chain>, String> {
    directory
        .chain()
        .map_err(|error| format!("could not read the ledger: {error}"))
}

pub(crate) fn file(directory: &Directory, what: What) -> Result<(), String> {
    directory
        .file_order(what)
        .map_err(|error| format!("could not file that: {error}"))
}

fn remove(directory: &Directory, gone: &str) -> Result<(), String> {
    let gone: DeviceId = gone
        .parse()
        .map_err(|_| format!("{gone:?} is not a device id"))?;
    let chain = chain_of(directory)?.ok_or("this coordinator is alone")?;
    let mut left = chain.seats.all().to_vec();
    left.retain(|seat| seat.device != gone);
    if left.len() == chain.seats.all().len() {
        return Err(format!("{gone} is not one of the coordinators that vote"));
    }
    if chain.terms.cashier == gone {
        return Err("that one keeps the till: move it first, with --cashier".to_owned());
    }
    Seats::new(left.clone(), chain.seats.trust()).map_err(|error| error.to_string())?;
    file(directory, What::Seats(left))?;
    println!("{gone} is no longer counted on, once this coordinator runs again");
    println!("  and the others agree");
    Ok(())
}

/// Suspend or not, where several must agree. `false` when this one is alone.
pub(crate) fn suspend(directory: &Directory, user: UserId, lift: bool) -> Result<bool, String> {
    if chain_of(directory)?.is_none() {
        return Ok(false);
    }
    let what = if lift {
        What::Unsuspend(user)
    } else {
        What::Suspend(user)
    };
    file(directory, what)?;
    Ok(true)
}

/// Whether what needs a directory of its own may be done.
pub(crate) fn alone(directory: &Directory, what: &str) -> Result<(), String> {
    match chain_of(directory)? {
        None => Ok(()),
        Some(_) => Err(format!(
            "{what} is for a coordinator alone; the others would not follow"
        )),
    }
}

/// Who may register is one answer for all of them: ask the others for the
/// invitations this one was started with.
pub(crate) fn invite_only(directory: &Directory, wanted: bool) -> Result<bool, String> {
    let Some(chain) = chain_of(directory)? else {
        return Ok(wanted);
    };
    if wanted && !chain.invite_only {
        file(directory, What::InviteOnly(true))?;
    }
    Ok(wanted || chain.invite_only)
}

/// The lines of the start-up message about the others, if any.
pub(crate) fn print(directory: &Directory, state: &Path) {
    match chain_of(directory) {
        Ok(Some(chain)) => show(&chain),
        Ok(None) => println!("  ledger    none: this coordinator is alone"),
        Err(error) => println!("  ledger    {} cannot be read: {error}", state.display()),
    }
}

fn show(chain: &Chain) {
    let name = DeviceId::from_bytes(chain.id).short();
    let terms = &chain.terms;
    println!(
        "  ledger    {name}, block {}{}",
        chain.height,
        if terms.rehearsal { ", a rehearsal" } else { "" }
    );
    for seat in chain.seats.all() {
        let till = if seat.device == terms.cashier {
            ", keeps the till"
        } else {
            ""
        };
        println!("  votes     {} at {}{till}", seat.device, seat.address);
    }
    for seat in &chain.awaited {
        println!("  follows   {} at {}", seat.device, seat.address);
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;
    use itsanas_crypto::SecretBytes;

    use super::*;

    fn keys(seed: u8) -> DeviceKeys {
        DeviceKeys::from_seed(&SecretBytes::new([seed; 32]))
    }

    fn asked(flags: &[&str]) -> ChainArgs {
        let all = std::iter::once("itsanas-coordinator").chain(flags.iter().copied());
        crate::Cli::try_parse_from(all).expect("flags").chain
    }

    fn directory() -> (tempfile::TempDir, Directory) {
        let dir = tempfile::tempdir().unwrap();
        let directory = Directory::open(dir.path().join("directory.redb")).unwrap();
        (dir, directory)
    }

    #[test]
    fn a_chain_is_founded_once_as_a_rehearsal_and_only_then_shared() {
        let (_dir, directory) = directory();
        let me = keys(1);
        let second = format!("{}@two.example.org:9898", keys(2).device_id());
        let add = asked(&["--add-coordinator", &second]);
        assert!(
            add.run(&directory, &me, false).is_err(),
            "let in where there is no ledger"
        );
        assert!(!asked(&[]).run(&directory, &me, false).unwrap());

        let found = asked(&["--found-chain", "one.example.org:9898"]);
        assert!(found.run(&directory, &me, true).unwrap());
        let chain = directory.chain().unwrap().unwrap();
        assert!(chain.terms.rehearsal);
        assert!(chain.invite_only);
        assert_eq!(chain.terms.cashier, me.device_id());
        assert!(found.run(&directory, &me, true).is_err(), "begun twice");
        assert_eq!(directory.chain().unwrap().unwrap().id, chain.id);

        assert!(add.run(&directory, &me, false).unwrap());
        let me_id = me.device_id().to_string();
        let gone = asked(&["--remove-coordinator", &me_id]);
        assert!(gone.run(&directory, &me, false).is_err(), "the till went");
        assert!(alone(&directory, "--forget-account").is_err());
    }

    #[test]
    fn red_team_a_seat_is_a_device_and_an_address_everybody_can_dial() {
        let device = keys(3).device_id();
        for wrong in [
            String::new(),
            "one.example.org:9898".to_owned(),
            format!("{device}@"),
            format!("{device}@one.example.org"),
            format!("{device}@:9898"),
            format!("{device}@one.example.org:0"),
            format!("{device}@one.example.org:99999"),
            format!("{device}@one.exa mple.org:9898"),
            format!("{}@one.example.org:9898", &device.to_string()[1..]),
        ] {
            assert!(seat_of(&wrong).is_err(), "{wrong:?}");
        }
        let seat = seat_of(&format!("{device}@[2001:db8::1]:9898")).unwrap();
        assert_eq!(seat.address, "[2001:db8::1]:9898");
    }
}
