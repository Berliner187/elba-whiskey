//! Typed helpers for the content of vault items.
use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

#[derive(Clone, Default, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct Credential {
    pub service: String,
    pub login: String,
    pub password: String,
    pub url: String,
    pub notes: String,
}

impl Credential {
    pub fn encode(&self) -> Result<Zeroizing<Vec<u8>>> {
        postcard::to_stdvec(self)
            .map(Zeroizing::new)
            .map_err(|e| Error::Encode(e.to_string()))
    }
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        postcard::from_bytes(bytes).map_err(|_| Error::Corrupt("credential"))
    }
}
