//! Where a machine says it is.
//!
//! The device signs its country, or that it says none. It is its word: the
//! coordinator keeps it, holds a change back for [`HELD_FOR`] so that it
//! cannot follow whoever asks, and hands it out with the signature.

use itsanas_crypto::{DeviceId, DeviceKeys, Signature, verify};
use itsanas_ledger::Country;
use serde::{Deserialize, Serialize};

use crate::claim::MAX_CLOCK_SKEW;
use crate::error::{CoordError, Result};

const PLACE_DOMAIN: &str = "itsanas v1 node place";

/// The least time between two countries of one device.
pub const HELD_FOR: u64 = 36 * 3600;

/// A device's word on its country.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub device: DeviceId,
    /// `None`: it does not say.
    pub country: Option<Country>,
    pub at_unix: u64,
}

/// A [`Place`] signed by the device it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedPlace {
    pub place: Place,
    pub signature: Signature,
}

impl Place {
    fn payload(&self) -> Vec<u8> {
        let mut out = self.device.as_bytes().to_vec();
        out.extend_from_slice(&self.country.map_or([0; 2], <[u8; 2]>::from));
        out.extend_from_slice(&self.at_unix.to_le_bytes());
        out
    }

    #[must_use]
    pub fn sign(self, device: &DeviceKeys) -> SignedPlace {
        SignedPlace {
            place: self,
            signature: device.sign(PLACE_DOMAIN, &self.payload()),
        }
    }
}

impl SignedPlace {
    /// Whether the device it names signed it.
    pub fn verify_origin(&self) -> Result<()> {
        verify(
            self.place.device.as_bytes(),
            PLACE_DOMAIN,
            &self.place.payload(),
            self.signature,
        )
        .map_err(|_| CoordError::BadSignature("place"))
    }

    /// [`Self::verify_origin`], and that it is not dated in the future.
    pub fn verify(&self, now: u64) -> Result<()> {
        if self.place.at_unix > now.saturating_add(MAX_CLOCK_SKEW) {
            return Err(CoordError::FromTheFuture {
                issued: self.place.at_unix,
                now,
            });
        }
        self.verify_origin()
    }
}
